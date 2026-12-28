//! Software presents paced to the display (#3317).
//!
//! A GPU window's present waits for the display: a `Fifo` swapchain blocks
//! in the driver until a refresh frees an image (and on Wayland the shell
//! also paces it by frame callbacks, #2669). A softbuffer present does not:
//! it copies the frame into a buffer and hands it over at once, so a running
//! CSS animation, whose every `AboutToWait` asks for another frame, used to
//! paint as fast as the main loop could go — about 194 fps and a whole core
//! on a 144 Hz display, where the GPU renderer drew 142 fps at 14% CPU.
//!
//! The software path is paced in two ways:
//!
//! - **Wayland: frame callbacks.** `SoftSurface::present` asks winit for a
//!   frame callback ([`Window::pre_present_notify`](winit::window::Window::pre_present_notify)) just before it commits
//!   the frame. winit then holds the window's next `RedrawRequested` until the
//!   compositor answers that callback, which it does when it shows the frame,
//!   once a refresh. A redraw asked for meanwhile pings the loop only once
//!   (winit's `request_redraw` wakes it only when no redraw is pending), so
//!   the loop sleeps until the callback. A compositor answers no callbacks for
//!   a surface it does not show (a hidden workspace, a minimised window), so
//!   such a window stops drawing until it is shown again. softbuffer itself
//!   asks for no callback, which is why nothing paced it before.
//! - **X11, macOS and Windows: the monitor's refresh interval.** There
//!   `pre_present_notify` does nothing and no redraw waits for the display,
//!   so [`SoftPacing`] holds the window's frame requests to one per refresh
//!   interval, read from the monitor's current video mode (60 Hz when the
//!   system does not say). A frame asked for before the next is due is
//!   deferred: nothing asks winit for a redraw, and the event loop sleeps
//!   (`WaitUntil`) until it is due, then asks for it. Holding the *request*
//!   rather than skipping the paint is what stops the spin: a redraw that
//!   painted nothing would let the next `AboutToWait` tick the animations and
//!   ask again at once. Successive frames are due on a grid one interval
//!   apart, so a frame that is painted a little late does not push every
//!   later one back.
//!
//! With the interface on a thread of its own (#3893) the interval paces a
//! Wayland window too: the callback, asked for from that thread, could miss the
//! commit it belongs to. A window the compositor does not show then goes on
//! drawing, as nothing says so there.
//!
//! **An occluded window draws nothing** where the system says it is
//! (`WindowEvent::Occluded`: X11's visibility, macOS's occlusion state). Its
//! frame requests are dropped, remembered as one, and the frame is asked for
//! when it is shown again. On Wayland the frame callbacks do this already.
//!
//! What it paces is the app's frame requests (`AppAction::RequestRedraw`:
//! animations, transitions, smooth scrolls, video, input); a one-off redraw
//! the shell asks for itself (a resize, a configure, a wake that changed the
//! document) is not held, nor is a `RenderSurface`'s own redraw, which comes
//! at its producer's rate.

use std::time::{Duration, Instant};

/// The refresh interval when the monitor's is unknown: 60 Hz.
pub(crate) const FALLBACK_INTERVAL: Duration = Duration::from_nanos(16_666_667);

/// How often the monitor's refresh rate is read again: a window moved to
/// another monitor, or a mode change, is followed within this.
pub(crate) const RATE_RECHECK: Duration = Duration::from_secs(1);

/// What a frame request does now, from [`SoftPacing::request`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameRequest {
    /// Ask for the redraw now.
    Now,
    /// The next frame is due at this time: the redraw is asked for then.
    Later(Instant),
    /// The window is occluded: no frame until it is shown.
    Dropped,
}

/// One software window's frame pacing: when its next frame is due, a frame
/// deferred to then, and whether it is occluded.
#[derive(Debug, Default, Clone)]
pub(crate) struct SoftPacing {
    /// Frames are held to the refresh interval (not Wayland, where frame
    /// callbacks pace them).
    by_interval: bool,
    /// The monitor's refresh interval, as last read; `None` read as
    /// [`FALLBACK_INTERVAL`].
    interval: Option<Duration>,
    /// When the refresh rate was last read.
    rate_read: Option<Instant>,
    /// The earliest the next frame may be presented.
    next_due: Option<Instant>,
    /// A frame request deferred to this time.
    deferred: Option<Instant>,
    /// The system says the window is occluded.
    occluded: bool,
    /// A frame request was dropped while occluded.
    missed: bool,
}

impl SoftPacing {
    /// Pacing for a window whose frames are held to the refresh interval
    /// (`by_interval`), or paced by frame callbacks.
    pub(crate) fn new(by_interval: bool) -> Self {
        Self {
            by_interval,
            ..Self::default()
        }
    }

    /// The refresh interval frames are held to.
    pub(crate) fn interval(&self) -> Duration {
        self.interval.unwrap_or(FALLBACK_INTERVAL)
    }

    /// Whether the refresh rate should be read (again) at `now`.
    pub(crate) fn wants_rate(&self, now: Instant) -> bool {
        self.by_interval
            && self
                .rate_read
                .is_none_or(|at| now.saturating_duration_since(at) >= RATE_RECHECK)
    }

    /// The monitor's refresh interval, read at `now` (`None`: unknown).
    pub(crate) fn set_interval(&mut self, interval: Option<Duration>, now: Instant) {
        self.interval = interval.filter(|d| !d.is_zero());
        self.rate_read = Some(now);
    }

    /// The app asks for a frame at `now`: answered [`FrameRequest::Now`],
    /// the caller asks for the redraw; otherwise it asks for nothing.
    pub(crate) fn request(&mut self, now: Instant) -> FrameRequest {
        if self.occluded {
            self.missed = true;
            return FrameRequest::Dropped;
        }
        match self.next_due {
            Some(due) if self.by_interval && now < due => {
                self.deferred = Some(due);
                FrameRequest::Later(due)
            }
            _ => {
                self.deferred = None;
                FrameRequest::Now
            }
        }
    }

    /// A frame was presented at `now`: the next is due one interval after
    /// this one was, or one interval from now when this one is late by more
    /// than an interval (or is the first).
    pub(crate) fn presented(&mut self, now: Instant) {
        // The frame a deferred request asked for is the one just presented.
        self.deferred = None;
        let interval = self.interval();
        self.next_due = Some(match self.next_due {
            // Ahead of the grid (a present nothing held, such as a debug
            // screenshot): the frame already due stays due.
            Some(due) if now < due => due,
            Some(due) if now < due + interval => due + interval,
            _ => now + interval,
        });
    }

    /// Whether a deferred frame is due at `now`; it is then no longer
    /// deferred, and the caller asks for its redraw.
    pub(crate) fn take_due(&mut self, now: Instant) -> bool {
        match self.deferred {
            Some(at) if now >= at => {
                self.deferred = None;
                true
            }
            _ => false,
        }
    }

    /// When a deferred frame is due: the event loop's wake for it.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.deferred
    }

    /// The system says the window is (`true`) or is no longer occluded.
    /// Answers whether a frame should be asked for now: one was dropped while
    /// it was occluded.
    pub(crate) fn set_occluded(&mut self, occluded: bool) -> bool {
        self.occluded = occluded;
        if occluded {
            // A deferred frame is dropped with the rest, and remembered.
            if self.deferred.take().is_some() {
                self.missed = true;
            }
            false
        } else {
            std::mem::take(&mut self.missed)
        }
    }
}

/// A window's [`SoftPacing`], for the OS window it has now: a new OS window
/// (a hide and show makes one) starts with fresh pacing.
#[cfg(feature = "windowing")]
#[derive(Debug, Default)]
pub(crate) struct WindowPacing {
    window: Option<winit::window::WindowId>,
    pacing: SoftPacing,
}

#[cfg(feature = "windowing")]
impl WindowPacing {
    /// The pacing of the OS window `window`, started afresh if it is not the
    /// one the pacing was for. `by_interval` is the window's software
    /// renderer's way ([`SoftbufferRenderer::paced_by_interval`]): `false`
    /// before it has one, as its first frame has nothing to be paced from.
    ///
    /// [`SoftbufferRenderer::paced_by_interval`]:
    ///     crate::shell::softbuffer_renderer::SoftbufferRenderer::paced_by_interval
    pub(crate) fn of(
        &mut self,
        window: winit::window::WindowId,
        by_interval: bool,
    ) -> &mut SoftPacing {
        if self.window != Some(window) {
            self.window = Some(window);
            self.pacing = SoftPacing::new(by_interval);
        }
        // The renderer is made by the window's first frame, so the way can
        // change once, from `false`.
        self.pacing.by_interval = by_interval;
        &mut self.pacing
    }
}

/// The refresh interval of `window`'s monitor, from its current video mode:
/// `None` when the system does not say.
#[cfg(feature = "windowing")]
pub(crate) fn refresh_interval(window: &dyn winit::window::Window) -> Option<Duration> {
    let mhz = window
        .current_monitor()?
        .current_video_mode()?
        .refresh_rate_millihertz()?;
    Some(interval_of_millihertz(mhz.get()))
}

/// The interval of a `mhz` millihertz refresh rate.
pub(crate) fn interval_of_millihertz(mhz: u32) -> Duration {
    Duration::from_secs_f64(1000.0 / f64::from(mhz.max(1)))
}

#[cfg(test)]
#[path = "soft_pacing_tests.rs"]
mod tests;
