//! The CSS animation clock's two answers to the shell (#3318): did this
//! turn's tick draw anything, and when is the next one due.
//!
//! A tick writes an animation's sample only when it would be drawn
//! differently from the frame on screen (`rinch_dom::animation::visible`).
//! So an animation that moves a fraction of a device pixel a second no longer
//! keeps the frame clock turning at the display's rate: the `AboutToWait` arm
//! asks for a redraw only when the tick drew ([`RinchApp::animation_tick_drew`]),
//! and the shell sleeps until [`RinchApp::animation_deadline`] — the desktop
//! shell's `WaitUntil`, `RinchContext::next_wake`, the Android loop's poll
//! timeout — and ticks again then.

use super::*;

impl RinchApp {
    /// Whether the last animation tick wrote a sample, or ended an
    /// animation: a frame of it is owed. `false` when every running
    /// animation was judged to draw the frame on screen unchanged.
    pub(crate) fn animation_tick_drew(&self) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|doc| !doc.borrow().tree.animations.ticked.is_empty())
    }

    /// When the running CSS animations next need a tick, as an instant on
    /// rinch's clock (`rinch_core::timer::now`, the virtual clock under the
    /// test harness); `None` when none is running, and `None` while the last
    /// tick drew: the redraw it asked for is presented, and the loop turn
    /// after that presentation ticks again, at the display's pace. A timed
    /// wake a few milliseconds out would only tick again between vsyncs.
    ///
    /// A shell wakes at this time even when nothing else happens: the tick
    /// then draws the animation's next visible change, or writes the fill and
    /// hands back the cascaded values at its end, on time.
    pub fn animation_deadline(&self) -> Option<rinch_core::timer::Instant> {
        if self.animation_tick_drew() {
            return None;
        }
        let doc = self.doc.as_ref()?.borrow();
        let due_ms = doc.animation_next_tick_due_ms()?;
        let wait_ms = (due_ms - doc.animation_now_ms()).max(0.0);
        Some(rinch_core::timer::now() + std::time::Duration::from_secs_f64(wait_ms / 1000.0))
    }
}
