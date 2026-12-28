//! A window's frame requests, paced to the display on the software renderer
//! (#3317): see [`crate::shell::soft_pacing`].

use super::*;
use crate::shell::soft_pacing::{self, FrameRequest};
use std::time::Instant;

impl ShellWindow {
    /// Whether the window presents with the software renderer: a GPU
    /// window's presents wait for the display themselves.
    fn presents_in_software(&self) -> bool {
        #[cfg(feature = "gpu-renderer")]
        {
            self.renderer.is_none()
        }
        #[cfg(not(feature = "gpu-renderer"))]
        {
            true
        }
    }

    /// The window's frame pacing, with its software renderer's way of
    /// pacing ([`soft_pacing::WindowPacing::of`]); `None` without a window.
    fn pacing(&mut self) -> Option<(&dyn winit::window::Window, &mut soft_pacing::SoftPacing)> {
        let window = self.window.as_ref()?;
        let by_interval = self
            .soft_renderer
            .as_ref()
            .is_some_and(|r| r.paced_by_interval());
        let pacing = self.soft_pacing.of(window.window.id(), by_interval);
        Some((&*window.window, pacing))
    }

    /// The app asked for a frame (`AppAction::RequestRedraw`, or a wake
    /// that wants one). A GPU window asks for its redraw now; a software one
    /// when its pacing lets it: now, when its next frame is due (the event
    /// loop wakes for it, [`Self::release_due_frame`]), or, occluded, when it
    /// is shown again.
    pub(super) fn request_frame(&mut self) {
        let software = self.presents_in_software();
        let Some((window, pacing)) = self.pacing() else {
            return;
        };
        if !software {
            // One presented by a thread paints after that has taken the last
            // frame, and is asked for then (#3894).
            #[cfg(feature = "gpu-renderer")]
            if self.defers_paint() {
                return;
            }
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            return;
        }
        let now = Instant::now();
        if pacing.wants_rate(now) {
            pacing.set_interval(soft_pacing::refresh_interval(window), now);
        }
        if pacing.request(now) == FrameRequest::Now {
            window.request_redraw();
        }
    }

    /// Ask for a deferred frame that is due at `now`. Answers when the next
    /// one is due, for the event loop's `WaitUntil`.
    pub(super) fn release_due_frame(&mut self, now: Instant) -> Option<Instant> {
        let (window, pacing) = self.pacing()?;
        if pacing.take_due(now) {
            window.request_redraw();
        }
        pacing.deadline()
    }

    /// The system says the window is (or is no longer) occluded: a software
    /// window draws nothing while it is, and draws the frame it missed when
    /// it is shown.
    pub(super) fn set_occluded(&mut self, occluded: bool) {
        if let Some((window, pacing)) = self.pacing()
            && pacing.set_occluded(occluded)
        {
            window.request_redraw();
        }
    }

    /// How many frames the software renderer has presented (0 with none).
    pub(super) fn soft_presents(&self) -> u64 {
        self.soft_renderer.as_ref().map_or(0, |r| r.presents())
    }

    /// A redraw that began at `started` is done: if it presented a software
    /// frame, the next is due one refresh after it.
    pub(super) fn note_redraw(&mut self, presents_before: u64, started: Instant) {
        if self.soft_presents() == presents_before {
            return;
        }
        if let Some((_, pacing)) = self.pacing() {
            pacing.presented(started);
        }
    }
}
