//! The presenter thread's loop (#3894): what it does with each message, and
//! when it presents.
//!
//! It waits for three things only: its mailbox, the compositor (inside the
//! present, or for a frame callback), and, to configure the surface, the
//! gate of `gpu_submit`. It never calls the window.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use super::UiFrame;
use super::mailbox::{End, Mailbox, Reports};
use super::pacing::Pacing;
use super::picture::Picture;
use crate::render_surface::TextureSlot;

/// How long a new size waits for a frame to go with it. A window resized
/// with nothing busy in it then shows no bare strip while the interface
/// paints, and one whose interface is stuck still fills.
pub(super) const RESIZE_WAIT: Duration = Duration::from_millis(100);

/// How often a texture replaced in a window that cannot be seen comes free.
pub(super) const PARKED_FREE: Duration = Duration::from_secs(1);

/// What the thread presents to: a window's surface, or a test's.
pub(super) trait Target {
    /// The window's surface is this many pixels, from the next present on.
    fn resize(&mut self, width: u32, height: u32);
    fn set_vsync(&mut self, on: bool);
    /// Whether a present may go out now: `false` while the compositor has
    /// not asked for the next frame.
    fn ready(&mut self) -> bool;
    fn present(&mut self, frame: &UiFrame) -> Presented;
    /// Commit the state staged on the surface, with no new picture.
    fn commit(&mut self);
    fn capture(&mut self, frame: &UiFrame) -> Picture;
    /// The device is known to be lost.
    fn lost(&self) -> bool;
    /// Wait for mail (a frame only `with_frame`), for [`Self::ready`] to turn
    /// true when it is not, or `until`. It may return early.
    fn wait(&mut self, mailbox: &Mailbox, with_frame: bool, until: Option<Instant>);
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// What became of a present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Presented {
    Yes,
    /// The surface gave no texture: try again this much later.
    Later(Duration),
}

/// Run a presenter until it is told to stop. `make` builds the target on
/// this thread, which drops it before the end is reported: the surface is
/// gone by then, and the window may go.
pub(super) fn run<T: Target>(
    make: impl FnOnce() -> T,
    mailbox: &Arc<Mailbox>,
    reports: &Arc<Reports>,
) {
    let end = catch_unwind(AssertUnwindSafe(|| {
        Presenter {
            target: make(),
            mailbox: mailbox.clone(),
            reports: reports.clone(),
            frame: None,
            visible: true,
            due: None,
            free_at: None,
            lost: false,
            pacing: Pacing::default(),
        }
        .run();
    }));
    mailbox.note_done();
    // A frame that came too late holds the app's textures.
    mailbox.withdraw_frame();
    reports.note_ended(match end {
        Ok(()) => End::Stopped,
        Err(payload) => End::Panicked(payload),
    });
}

struct Presenter<T> {
    target: T,
    mailbox: Arc<Mailbox>,
    reports: Arc<Reports>,
    /// What the window shows.
    frame: Option<UiFrame>,
    visible: bool,
    /// When to present next: at once for a new frame or texture, later for a
    /// new size alone or a surface that gave no texture.
    due: Option<Instant>,
    /// When the next waiting texture comes free, while not visible.
    free_at: Option<Instant>,
    lost: bool,
    pacing: Pacing,
}

impl<T: Target> Presenter<T> {
    fn run(&mut self) {
        loop {
            let ready = self.target.ready();
            let mut mail = self.mailbox.take(self.lost);
            if mail.stop {
                return;
            }
            let now = self.target.now();
            if let Some((width, height)) = mail.size {
                self.target.resize(width, height);
                self.due_by(now + RESIZE_WAIT);
            }
            if let Some(on) = mail.vsync {
                self.target.set_vsync(on);
                self.due_by(now);
            }
            if let Some(visible) = mail.visible {
                self.set_visible(visible, now);
            }
            if !mail.surfaces.is_empty() {
                let pacer = self.mailbox.pacer();
                self.pacing.hear(pacer, &mail.surfaces, now);
                self.due_by(now);
            }
            // The newest frame is left in its place until it can be shown:
            // the interface paints no other meanwhile.
            if mail.frame.is_none() && self.takes_frame(ready, now) {
                mail.frame = self.mailbox.take_frame();
            }
            if let Some(frame) = mail.frame {
                self.take_frame(frame, now);
            }
            self.check_lost();
            for to in mail.captures {
                self.capture(&to);
            }
            let presents = self.visible
                && ready
                && !self.lost
                && self.frame.is_some()
                && self.held_until(now).is_none()
                && self.due.is_some_and(|due| due <= now);
            // A present commits what is staged too.
            let committed = presents && self.present();
            if mail.commit && !committed && !self.lost {
                self.target.commit();
            }
            self.free_waiting(now);
            self.wait();
        }
    }

    /// Until when anything new waits for the next frame of the surface that
    /// sets the pace. The window's first frame waits for nothing.
    fn held_until(&self, now: Instant) -> Option<Instant> {
        self.frame.as_ref()?;
        self.pacing.holds_until(self.mailbox.pacer(), now)
    }

    /// Whether the newest interface frame is taken now.
    fn takes_frame(&self, ready: bool, now: Instant) -> bool {
        self.lost || (self.visible && ready && self.held_until(now).is_none())
    }

    fn due_by(&mut self, at: Instant) {
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    fn take_frame(&mut self, frame: UiFrame, now: Instant) {
        if self.lost {
            return;
        }
        let serial = frame.serial;
        // The old one goes first: its picture is then free to be painted.
        drop(self.frame.take());
        self.frame = Some(frame);
        self.reports.note_taken(serial);
        self.due_by(now);
    }

    fn set_visible(&mut self, visible: bool, now: Instant) {
        if visible && !self.visible {
            for slot in self.placed_slots() {
                slot.free_all_waiting();
            }
            self.free_at = None;
            self.pacing.restart();
            self.due_by(now);
        }
        self.visible = visible;
    }

    /// Whether the frame went out.
    fn present(&mut self) -> bool {
        let Some(frame) = &self.frame else {
            return false;
        };
        let presented = self.target.present(frame);
        self.due = match presented {
            Presented::Yes => None,
            Presented::Later(after) => Some(self.target.now() + after),
        };
        if presented == Presented::Yes {
            self.pacing.note_presented();
        }
        self.check_lost();
        presented == Presented::Yes
    }

    fn capture(&mut self, to: &Sender<Picture>) {
        if let Some(frame) = self.frame.as_ref().filter(|_| !self.lost) {
            // Nobody waits any more: fine.
            let _ = to.send(self.target.capture(frame));
        }
    }

    /// On a lost device nothing more is drawn: the frame goes, and any that
    /// comes ([`Self::take_frame`]), with the app's textures, and the interface
    /// is told, which replaces this presenter.
    fn check_lost(&mut self) {
        if !self.lost && self.target.lost() {
            self.lost = true;
            self.frame = None;
            self.due = None;
            self.mailbox.note_done();
            self.reports.note_lost();
        }
    }

    /// The surfaces whose waiting textures this thread frees.
    fn placed_slots(&self) -> Vec<Arc<TextureSlot>> {
        let mut slots = self.mailbox.placed_slots();
        let shown = self.frame.iter().flat_map(|f| &f.surfaces);
        for slot in shown.filter_map(|place| place.source.slot()) {
            if !slots.iter().any(|s| Arc::ptr_eq(s, slot)) {
                slots.push(slot.clone());
            }
        }
        slots
    }

    /// While the window cannot be seen, one replaced texture of each surface
    /// comes free a second.
    fn free_waiting(&mut self, now: Instant) {
        if self.visible {
            return;
        }
        let waiting: Vec<_> = self
            .placed_slots()
            .into_iter()
            .filter(|slot| slot.has_waiting())
            .collect();
        match self.free_at {
            Some(at) if at <= now => {
                for slot in &waiting {
                    slot.free_one_placed();
                }
                let more = waiting.iter().any(|slot| slot.has_waiting());
                self.free_at = more.then(|| now + PARKED_FREE);
            }
            Some(_) => {}
            None => self.free_at = (!waiting.is_empty()).then(|| now + PARKED_FREE),
        }
    }

    fn wait(&mut self) {
        let ready = self.target.ready();
        let now = self.target.now();
        let held = self.held_until(now).filter(|_| ready && !self.lost);
        let with_frame = self.takes_frame(ready, now);
        if self.mailbox.has_mail(with_frame) {
            return;
        }
        let until = if self.visible {
            // While not ready, the wait ends when it is.
            held.or(self
                .due
                .filter(|_| ready && self.frame.is_some() && !self.lost))
        } else {
            self.free_at
        };
        self.target.wait(&self.mailbox, with_frame, until);
    }
}
