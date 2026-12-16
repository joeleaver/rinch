//! The CSS animation clock's answers to the shell: may this turn tick it, did
//! the tick draw anything, and when is the next one due.
//!
//! A tick writes an animation's sample only when it would be drawn
//! differently from the frame on screen (`rinch_dom::animation::visible`,
//! #3318). So an animation that moves a fraction of a device pixel a second
//! no longer keeps the frame clock turning at the display's rate: the
//! `AboutToWait` arm asks for a redraw only when the tick drew
//! ([`RinchApp::animation_tick_drew`]), and the shell sleeps until
//! [`RinchApp::animation_deadline`] — the desktop shell's `WaitUntil`,
//! `RinchContext::next_wake`, the Android loop's poll timeout — and ticks
//! again then.
//!
//! Two things hold a turn's tick back ([`RinchApp::begin_animation_turn`]):
//!
//! - **A window that cannot be seen** (#3328) ticks nothing and asks for no
//!   wake. The clock is the document's timeline, which keeps running, as a
//!   hidden tab's does in Chrome: the first tick after it is shown samples
//!   the time then, so an animation is where it would have been, and one
//!   that ended meanwhile is ended (its fill written, or its cascaded values
//!   handed back) in that frame. `rinch::set_animate_while_hidden` turns
//!   this off.
//! - **The app's rate cap** (`rinch::set_max_animation_rate`, #3329): a turn
//!   sooner than `1 / rate` after the last one whose tick drew ticks
//!   nothing, unless an animation's run or a transition ends by then: the
//!   tick at an end writes the fill or the end value, and is never late.

use super::*;

/// One window's animation-clock state across turns.
#[derive(Debug, Default)]
pub(crate) struct AnimationClockState {
    /// The system says the window cannot be seen (`Occluded`, a background
    /// Android activity, an embedder's `set_occluded`).
    occluded: bool,
    /// The app hid the window (`WindowHandle::hide`, a hidden start).
    withdrawn: bool,
    /// When, on the animation clock (ms), a tick last drew: the start of the
    /// cap's interval.
    last_frame_ms: Option<f64>,
    /// The last turn was held back by the cap and did not tick, so the
    /// document's look-ahead (`animation_next_tick_due_ms`) was not renewed:
    /// it may predate an animation started or resumed since.
    held_by_cap: bool,
}

impl RinchApp {
    /// Tell the document whether the system lets its window be seen: `true`
    /// when it is occluded (minimized, fully covered, on another workspace,
    /// its app in the background). While it cannot be seen, its CSS
    /// animations and transitions do not tick and do not wake the loop, and
    /// the first turn after it can be seen again catches them up
    /// (`rinch::set_animate_while_hidden`, #3328). The desktop and Android
    /// shells call this; an embedder calls `RinchContext::set_occluded`.
    pub fn set_occluded(&mut self, occluded: bool) {
        self.animation_clock.occluded = occluded;
    }

    /// The app hid the window (`true`) or showed it (`false`). Showing it
    /// also forgets an occlusion reported for the surface it had before: the
    /// desktop shell destroys a hidden window's surface, and the new one has
    /// reported nothing yet.
    /// Only the desktop shell hides and shows windows.
    #[cfg(feature = "windowing")]
    pub(crate) fn set_withdrawn(&mut self, withdrawn: bool) {
        self.animation_clock.withdrawn = withdrawn;
        if !withdrawn {
            self.animation_clock.occluded = false;
        }
    }

    /// Whether the window cannot be seen: occluded, or hidden by the app.
    pub fn is_hidden(&self) -> bool {
        self.animation_clock.occluded || self.animation_clock.withdrawn
    }

    /// Whether the animation clock stands still for this window: it cannot
    /// be seen, and the app did not ask for animations to run all the same.
    fn animations_held_hidden(&self) -> bool {
        self.is_hidden() && !crate::animation_policy::animate_while_hidden()
    }

    /// Whether this turn may tick the animation clock. A turn that may not
    /// forgets what the last tick drew, so it asks for no frame.
    pub(crate) fn begin_animation_turn(&mut self) -> bool {
        let Some(doc) = self.doc.as_ref() else {
            return false;
        };
        let mut doc = doc.borrow_mut();
        let may_tick = if self.animations_held_hidden() {
            false
        } else {
            match (
                crate::animation_policy::min_frame_interval_ms(),
                self.animation_clock.last_frame_ms,
            ) {
                (Some(interval), Some(last)) => {
                    let now = doc.animation_now_ms();
                    // A clock moved back before the last frame (a pinned
                    // clock, `set_animation_clock_ms`) starts the interval
                    // afresh rather than holding every turn until it
                    // catches up.
                    now < last
                        || now >= last + interval
                        || doc.animation_next_end_ms(now).is_some_and(|end| now >= end)
                }
                _ => true,
            }
        };
        if !may_tick {
            doc.forget_animation_tick();
        }
        self.animation_clock.held_by_cap = !may_tick && !self.animations_held_hidden();
        may_tick
    }

    /// The turn's tick drew a frame (`drew`): the cap's interval starts now.
    pub(crate) fn end_animation_turn(&mut self, drew: bool) {
        if drew && let Some(doc) = self.doc.as_ref() {
            self.animation_clock.last_frame_ms = Some(doc.borrow().animation_now_ms());
        }
    }

    /// Whether the last tick of animations and transitions wrote a sample,
    /// or ended one: a frame of it is owed. `false` when every running
    /// animation and transition was judged to draw the frame on screen
    /// unchanged (#3318, #3344), and on a turn that did not tick.
    pub(crate) fn animation_tick_drew(&self) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|doc| doc.borrow().animation_tick_drew())
    }

    /// When the running CSS animations and transitions next need a tick, as
    /// an instant on rinch's clock (`rinch_core::timer::now`, the virtual
    /// clock under the test harness); `None` when none is running, or the
    /// window cannot be seen (#3328).
    ///
    /// Without a rate cap it is `None` while the last tick drew: the redraw
    /// that was asked for is presented, and the loop turn after that
    /// presentation ticks again, at the display's pace. A timed wake a few
    /// milliseconds out would only tick again between vsyncs. Otherwise it is
    /// the next visible change the look-ahead found, transitions' as well as
    /// animations' (#3344). With a cap (#3329), it is the later of the next
    /// change and the end of the cap's interval, or the next end of an
    /// animation's run or a transition if that comes first.
    ///
    /// A shell wakes at this time even when nothing else happens: the tick
    /// then draws the animation's next visible change, or writes the fill and
    /// hands back the cascaded values at its end, on time.
    ///
    /// A scroll-snap settle that is due (a pixel wheel's pause, a finger's
    /// lift, #3630) counts as well, hidden window or not: it is a scroll, not
    /// a CSS animation.
    pub fn animation_deadline(&self) -> Option<rinch_core::timer::Instant> {
        let css = self.css_animation_deadline();
        match (css, self.snap_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// [`Self::animation_deadline`] for the CSS animations and transitions.
    fn css_animation_deadline(&self) -> Option<rinch_core::timer::Instant> {
        if self.animations_held_hidden() {
            return None;
        }
        let drew = self.animation_tick_drew();
        let doc = self.doc.as_ref()?.borrow();
        let now_ms = doc.animation_now_ms();
        // A tick that drew the last end (a transition's end value, an
        // animation's fill) leaves nothing to wake for.
        if !doc.tree.has_running_animations() && doc.tree.animations.active_transitions.is_empty() {
            return None;
        }
        // A turn the cap held did not renew the look-ahead, which knows
        // nothing of an animation or transition started or resumed since: a
        // running one is taken to change now, so the next frame allowed
        // ticks it and the look-ahead is current again. Read in both
        // branches, for a cap lifted between the held turn and this question
        // (an embedder).
        let stale = self.animation_clock.held_by_cap
            && (doc.tree.has_running_animations()
                || !doc.tree.animations.active_transitions.is_empty());
        let due_ms = match crate::animation_policy::min_frame_interval_ms() {
            None if drew => return None,
            None if stale => now_ms,
            None => doc.animation_next_tick_due_ms()?,
            Some(interval) => {
                // A drawing animation or transition changes on the next
                // tick; anything else when the look-ahead said.
                let change = if drew || stale {
                    now_ms
                } else {
                    doc.animation_next_tick_due_ms()?
                };
                let allowed = self
                    .animation_clock
                    .last_frame_ms
                    .filter(|last| *last <= now_ms)
                    .map_or(change, |last| change.max(last + interval));
                doc.animation_next_end_ms(now_ms)
                    .map_or(allowed, |end| allowed.min(end))
            }
        };
        let wait_ms = (due_ms - now_ms).max(0.0);
        Some(rinch_core::timer::now() + std::time::Duration::from_secs_f64(wait_ms / 1000.0))
    }
}
