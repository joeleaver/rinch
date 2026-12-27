//! OS windows that go once their presenter thread has let go of the surface
//! (#3894): a surface must never outlive its window.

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
    pub(super) presenter: StoppingPresenter,
    pub(super) since: Instant,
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
    CLOSING.with(|c| c.borrow().iter().map(|c| c.since + PRESENTER_LIMIT).min())
}

/// Let the windows go whose thread has ended, and give up on the ones that
/// have waited too long.
pub(super) fn settle(now: Instant) {
    // Taken out first: the app's handlers run below.
    let due = CLOSING.with(|c| take_due(&mut c.borrow_mut(), now));
    let_go(due);
}

/// The event loop is over: wait for every thread, [`PRESENTER_LIMIT`] in all.
pub(super) fn finish() {
    let all = CLOSING.with(RefCell::take);
    let until = Instant::now() + PRESENTER_LIMIT;
    for closing in &all {
        let left: Duration = until.saturating_duration_since(Instant::now());
        closing.presenter.wait_ended(left);
    }
    let_go(all);
}

fn take_due<W>(closing: &mut Vec<Closing<W>>, now: Instant) -> Vec<Closing<W>> {
    closing
        .extract_if(.., |c| {
            c.presenter.has_ended() || now >= c.since + PRESENTER_LIMIT
        })
        .collect()
}

fn let_go<W>(due: Vec<Closing<W>>) {
    let mut ended = Vec::new();
    for closing in due {
        if closing.presenter.has_ended() {
            drop(closing.window);
            ended.push((closing.presenter, closing.device));
        } else {
            tracing::error!(
                "rinch: a window's presenter thread did not end in {PRESENTER_LIMIT:?} (the GPU \
                 driver holds it): its window, off the screen where that is possible, is leaked"
            );
            // Its surface is still in use.
            std::mem::forget(closing.window);
        }
    }
    for (presenter, device) in &ended {
        deliver_last_copies(presenter, device);
    }
    for (presenter, _) in ended {
        presenter.resume_panic();
    }
}

#[cfg(test)]
#[path = "closing_tests.rs"]
mod tests;
