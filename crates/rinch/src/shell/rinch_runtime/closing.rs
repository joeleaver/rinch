//! OS windows that go once their presenter thread has let go of the surface
//! (#3894): a surface must never outlive its window.
//!
//! And in the order Wayland asks for: a popup after the ones closed before it
//! (they close topmost first), a window after its popups. One that breaks it
//! ends the app's connection.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use super::WinitWindow;
use super::presenting::deliver_last_copies;
use crate::device_life::DeviceLife;
use crate::shell::presenter::{PRESENTER_LIMIT, StoppingPresenter};

/// An OS window whose presenter thread was told to stop.
pub(super) struct Closing<W = WinitWindow> {
    /// The rinch window it was the OS window of.
    pub(super) handle: u64,
    pub(super) window: W,
    /// The window it is a popup of.
    pub(super) popup_of: Option<u64>,
    /// `None`: it had no such thread, and waits for its popups alone.
    pub(super) presenter: Option<StoppingPresenter>,
    pub(super) since: Instant,
    /// A popup that has waited too long. Unlike another window it is not
    /// leaked while the app runs: no popup can be opened before it is gone.
    pub(super) given_up: bool,
    /// What its last composited frames are handed over with.
    pub(super) device: Option<(wgpu::Device, wgpu::Queue, DeviceLife)>,
}

thread_local! {
    static CLOSING: RefCell<Vec<Closing>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn add(closing: Closing) {
    CLOSING.with(|c| c.borrow_mut().push(closing));
}

/// Whether an OS window of the rinch window `handle` still waits.
pub(super) fn has_window_of(handle: u64) -> bool {
    CLOSING.with(|c| c.borrow().iter().any(|c| c.handle == handle))
}

/// When the first of them is given up on.
pub(super) fn deadline() -> Option<Instant> {
    CLOSING.with(|c| {
        let c = c.borrow();
        let waiting = c.iter().filter(|c| !c.given_up);
        waiting.map(|c| c.since + PRESENTER_LIMIT).min()
    })
}

/// What the closed popups' windows still here mean for a new popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OldPopups {
    Gone,
    /// It waits for them.
    Going,
    /// One has waited too long: the new one cannot open.
    Stuck,
}

/// Of every window: a menu's grab is the seat's, not its window's.
pub(super) fn old_popups() -> OldPopups {
    CLOSING.with(|c| old_popups_in(&c.borrow()))
}

fn old_popups_in<W>(closing: &[Closing<W>]) -> OldPopups {
    let mut popups = closing.iter().filter(|c| c.popup_of.is_some()).peekable();
    if popups.peek().is_none() {
        OldPopups::Gone
    } else if popups.any(|c| c.given_up) {
        OldPopups::Stuck
    } else {
        OldPopups::Going
    }
}

/// Whether window `handle`, a popup or not, has to wait for a popup closed
/// before it.
pub(super) fn popups_go_before(handle: u64, is_popup: bool) -> bool {
    CLOSING.with(|c| any_goes_before(&c.borrow(), handle, is_popup))
}

fn any_goes_before<W>(earlier: &[Closing<W>], handle: u64, is_popup: bool) -> bool {
    let mut parents = earlier.iter().filter_map(|c| c.popup_of);
    parents.any(|parent| is_popup || parent == handle)
}

/// Let the windows go whose thread has ended, and give up on the ones that
/// have waited too long. Answers whether a popup went.
pub(super) fn settle(now: Instant) -> bool {
    // Taken out first: the app's handlers run below.
    let due = CLOSING.with(|c| take_due(&mut c.borrow_mut(), now));
    let popup_went = due.iter().any(|(c, _)| c.popup_of.is_some());
    go_on_with_panics(let_go(due));
    popup_went
}

/// The event loop is over: wait for every thread, [`PRESENTER_LIMIT`] in all.
/// The answer is for [`go_on_with_panics`], once the rest is shut down.
pub(super) fn finish() -> Vec<StoppingPresenter> {
    let mut all = CLOSING.with(RefCell::take);
    let until = Instant::now() + PRESENTER_LIMIT;
    for presenter in all.iter().filter_map(|c| c.presenter.as_ref()) {
        let left: Duration = until.saturating_duration_since(Instant::now());
        presenter.wait_ended(left);
    }
    let_go(take_all(&mut all))
}

/// Go on with the panic of a thread that ended with one, unless this thread
/// is panicking already.
pub(super) fn go_on_with_panics(ended: Vec<StoppingPresenter>) {
    if !std::thread::panicking() {
        for presenter in ended {
            presenter.resume_panic();
        }
    }
}

/// What becomes of a closed window that waits no longer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Goes,
    Leaked,
}

fn take_due<W>(closing: &mut Vec<Closing<W>>, now: Instant) -> Vec<(Closing<W>, Fate)> {
    let mut due = Vec::new();
    let mut at = 0;
    // Popups are ahead of their window, so that one pass will do.
    while at < closing.len() {
        let (earlier, rest) = closing.split_at_mut(at);
        let c = &mut rest[0];
        let is_popup = c.popup_of.is_some();
        let fate = if c.has_ended() && !any_goes_before(earlier, c.handle, is_popup) {
            Fate::Goes
        } else if now < c.since + PRESENTER_LIMIT {
            at += 1;
            continue;
        } else if is_popup {
            if !std::mem::replace(&mut c.given_up, true) {
                tracing::error!(
                    "rinch: a popup's presenter thread did not end in {PRESENTER_LIMIT:?} (the \
                     GPU driver holds it): no popup opens until it has"
                );
            }
            at += 1;
            continue;
        } else {
            Fate::Leaked
        };
        due.push((closing.remove(at), fate));
    }
    due
}

/// [`take_due`] when nothing is waited for any more.
fn take_all<W>(closing: &mut Vec<Closing<W>>) -> Vec<(Closing<W>, Fate)> {
    let mut due = take_due(closing, Instant::now());
    due.extend(closing.drain(..).map(|c| (c, Fate::Leaked)));
    due
}

impl<W> Closing<W> {
    fn has_ended(&self) -> bool {
        self.presenter
            .as_ref()
            .is_none_or(StoppingPresenter::has_ended)
    }
}

/// Drop the windows that go, in their order. Answers the threads that ended.
fn let_go<W>(due: Vec<(Closing<W>, Fate)>) -> Vec<StoppingPresenter> {
    let mut ended = Vec::new();
    for (closing, fate) in due {
        if fate == Fate::Goes {
            drop(closing.window);
        } else {
            tracing::error!(
                "rinch: a window's presenter thread, or a popup's of it, did not end in \
                 {PRESENTER_LIMIT:?} (the GPU driver holds it): the window, off the screen where \
                 that is possible, is leaked"
            );
            // Its surface, or a popup on it, is still in use.
            std::mem::forget(closing.window);
        }
        // A leaked window's may have ended too, when a popup was the stuck
        // one: with a panic, perhaps.
        let presenter = closing.presenter.filter(StoppingPresenter::has_ended);
        ended.extend(presenter.map(|p| (p, closing.device)));
    }
    for (presenter, device) in &ended {
        deliver_last_copies(presenter, device);
    }
    ended.into_iter().map(|(presenter, _)| presenter).collect()
}

#[cfg(test)]
#[path = "closing_tests.rs"]
mod tests;
