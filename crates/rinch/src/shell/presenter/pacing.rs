//! When a presenter thread presents, while one of the window's surfaces sets
//! the pace (#3894, `RenderSurfaceHandle::set_pace`): anything else that is
//! new waits for that surface's next frame, and goes out with it.

use std::time::{Duration, Instant};

/// How long after the last frame of the surface that sets the pace anything
/// else waits for its next one.
pub(super) const PACE_WAIT: Duration = Duration::from_millis(100);

/// What the presenter knows of the surface that sets the pace.
#[derive(Default)]
pub(super) struct Pacing {
    /// The surface that last had a frame while it set the pace, and when the
    /// presenter heard of that.
    last: Option<(usize, Instant)>,
    /// That frame has not been presented yet.
    fresh: bool,
}

impl Pacing {
    /// The surfaces `news` have new frames; `pacer` sets the pace now.
    pub(super) fn hear(&mut self, pacer: Option<usize>, news: &[usize], now: Instant) {
        if let Some(id) = pacer.filter(|id| news.contains(id)) {
            self.last = Some((id, now));
            self.fresh = true;
        }
    }

    /// Until when nothing is presented but a new frame of `pacer`. `None`:
    /// anything may go out now.
    pub(super) fn holds_until(&self, pacer: Option<usize>, now: Instant) -> Option<Instant> {
        let (id, at) = self.last?;
        let until = at + PACE_WAIT;
        (!self.fresh && pacer == Some(id) && now < until).then_some(until)
    }

    /// A present went out.
    pub(super) fn note_presented(&mut self) {
        self.fresh = false;
    }

    /// Hold nothing back until the surface has its next frame.
    pub(super) fn restart(&mut self) {
        self.last = None;
    }
}
