//! The two clocks the loop drives between motion events: the long-press
//! deadline and the momentum fling.

use super::*;

impl TouchGesture {
    /// Fire the context event for a press that has been held still past
    /// [`LONG_PRESS_TIMEOUT`].
    ///
    /// Called once per event-loop iteration alongside [`Self::tick_momentum`].
    /// The loop turns at least once per displayed frame while a finger is down,
    /// so the menu opens within a frame of the deadline whether or not the
    /// finger is producing events. (It used to say "the loop polls on a 16ms
    /// timeout"; card K37 took that timeout away, and card K39 is the one that
    /// found out what else had been quietly resting on it.)
    ///
    /// The right-button press is the whole synthesis: `RinchApp` routes it
    /// through `dispatch_oncontextmenu`, the one path a desktop right-click
    /// takes. Nothing here knows whether a handler was found — when there is
    /// none, the press falls through to the ordinary click dispatch exactly as a
    /// desktop right-click does, and the release below still ends the gesture.
    pub(crate) fn tick_long_press(&mut self, now: Instant, events: &mut Vec<PlatformEvent>) {
        let TouchState::Pending { x, y, down_at } = self.state else {
            return;
        };
        if now.duration_since(down_at) < LONG_PRESS_TIMEOUT {
            return;
        }
        events.push(PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Right,
        });
        self.state = TouchState::LongPressed;
    }

    /// How long until a still press becomes a long press — `None` when no
    /// press is pending, `Some(0)` once the deadline has passed and the next
    /// [`Self::tick_long_press`] will fire it.
    ///
    /// The frame loop feeds this into its poll timeout (issue #813). Since
    /// card K37 that loop sleeps on the looper with no timeout while nothing
    /// is happening, and a finger held still is, to the looper, nothing
    /// happening: no motion event arrives, so no turn of the loop runs the
    /// tick, and the deadline passes unobserved. The lift then arrives with
    /// the press still `Pending` and is read as a tap — a long press was a tap
    /// in any app whose loop had nothing else to wake it. (It worked in the
    /// hello-android demo only because its sensor stream wakes the loop
    /// fifteen times a second.) Asking the loop to come back when the press
    /// falls due is the same shape as `next_poll_due`, and for the same
    /// reason: a clock nobody rings.
    pub(crate) fn long_press_due(&self, now: Instant) -> Option<Duration> {
        let TouchState::Pending { down_at, .. } = self.state else {
            return None;
        };
        Some(LONG_PRESS_TIMEOUT.saturating_sub(now.duration_since(down_at)))
    }

    /// Whether momentum scrolling still owes the window a frame.
    pub(crate) fn has_momentum(&self) -> bool {
        self.velocity_x.abs() > MOMENTUM_MIN_VELOCITY
            || self.velocity_y.abs() > MOMENTUM_MIN_VELOCITY
    }

    /// Generate momentum scroll events. Returns true if still animating.
    ///
    /// **`now` is what card K39 added and why.** This used to advance the fling
    /// by exactly one step per call, which was correct for as long as the caller
    /// was a loop turning at a fixed 60Hz — and card K37 stopped it being one.
    /// The fling then ran at whatever rate the panel happened to offer: the same
    /// flick coasted for 1.4 seconds on a 60Hz screen and 0.7 on a 120Hz one,
    /// same distance, same number of frames, half the time. See
    /// [`MOMENTUM_TICK`] for the measurement.
    ///
    /// So the step is now `elapsed / MOMENTUM_TICK` rather than 1, the friction
    /// is raised to that power, and the wheel delta is multiplied by it. At
    /// exactly the reference tick that is exactly the arithmetic this replaced
    /// — one step, one multiplication by 0.95 — so the curve the constants
    /// describe is unchanged and only its independence from the frame rate is
    /// new. At 120Hz it is two half-steps per 60Hz frame, which take the same
    /// time and travel within about 1% of the same distance, but do it with
    /// twice as many pictures.
    ///
    /// **About 1%, not exactly.** The scheme emits `v * steps` and decays
    /// *after*, which is a left Riemann sum, so a finer sampling of the same
    /// curve integrates slightly under it: measured on the host, one flick
    /// coasts 656.7px at 60Hz, 648.4px at 120Hz and 642.2px at 480Hz — a 1.3%
    /// shortfall at 120Hz converging on 2.2%. (The last two read 648.8 and
    /// 643.0 until issue #558. Charging the first tick the time that elapsed
    /// rather than a flat step takes a fraction of a pixel off every rate
    /// except the reference one, where a frame *is* a tick and nothing moves.)
    /// The *duration* is unaffected,
    /// because the stopping condition counts decay steps and `steps` sums to
    /// the same total either way. Both are far inside the factor of two this
    /// replaces, and pinned at a 5% tolerance in
    /// `the_same_fling_lasts_the_same_time_at_any_refresh_rate`; the reason to
    /// write the number down rather than say "the same" is that a later reader
    /// measuring 648.8 against 656.7 should find it already accounted for.
    ///
    /// # What a gap costs, and which of the two bounds pays for it
    ///
    /// The gap since the previous tick is charged three different ways
    /// depending on how big it is, and the three are easy to confuse because
    /// two of them are called a clamp:
    ///
    /// | gap since the last tick | moves the list by | decays the curve by | ends the fling |
    /// |---|---|---|---|
    /// | up to [`MOMENTUM_MAX_STEPS`] ticks | the whole gap | the whole gap | no |
    /// | up to [`MOMENTUM_MAX_STALL`] | four ticks | **the whole gap** | no |
    /// | past [`MOMENTUM_MAX_STALL`] | nothing | — | **yes** |
    ///
    /// The bold cell is issue #557: the decay used to be clamped alongside the
    /// distance, so a five-second absence cost the fling 67ms of curve and the
    /// list resumed at 82% of its speed in front of a user who had looked away.
    /// The row under it is the other half of the same issue — decaying honestly
    /// still leaves 0.65s of coast after a one-second gap, so a gap that long
    /// is not a fling being interrupted at all. [`MOMENTUM_MAX_STALL`] argues
    /// both numbers.
    ///
    /// The first tick of a fling is an ordinary row of that table and not a
    /// case of its own, because the lift seeds `last_momentum` — see there, and
    /// issue #558.
    pub(crate) fn tick_momentum(&mut self, now: Instant, events: &mut Vec<PlatformEvent>) -> bool {
        if matches!(self.state, TouchState::Scrolling) {
            // Still touching — don't apply momentum
            self.last_momentum = None;
            return false;
        }
        if self.velocity_x.abs() < MOMENTUM_MIN_VELOCITY
            && self.velocity_y.abs() < MOMENTUM_MIN_VELOCITY
        {
            self.velocity_x = 0.0;
            self.velocity_y = 0.0;
            self.last_momentum = None;
            return false;
        }

        // A fling always has a launch instant, because the lift in `process`
        // that sets the velocity is the same statement that seeds this.
        // Reaching the `else` would mean a velocity that no lift produced: two
        // guards make
        // that unreachable today — the check above returns before it for any
        // velocity below the stop threshold, and `TouchAction::Down` is the
        // only route back into `Scrolling` and zeroes the velocity on the way
        // — but it is an argument about the state machine rather than a type,
        // so the arm degrades gently instead of guessing a step: start the
        // clock and let the next tick measure a real interval.
        let Some(last) = self.last_momentum else {
            self.last_momentum = Some(now);
            return true;
        };

        let gap = now.saturating_duration_since(last);
        if gap > MOMENTUM_MAX_STALL {
            // Not a hitch — the loop was away. Nobody watched this fling, so
            // there is nothing to resume. See `MOMENTUM_MAX_STALL`.
            self.velocity_x = 0.0;
            self.velocity_y = 0.0;
            self.last_momentum = None;
            return false;
        }

        // How much of the fling this call is responsible for — and the two
        // jobs want different answers, which is the whole of issue #557. The
        // distance is clamped so that a stalled frame nudges the list rather
        // than teleporting it; the decay is charged the time that really
        // passed, because the curve is a function of the clock and not of how
        // often anyone looked at it.
        let elapsed_steps = gap.as_secs_f32() / MOMENTUM_TICK.as_secs_f32();
        let move_steps = elapsed_steps.clamp(0.0, MOMENTUM_MAX_STEPS);
        self.last_momentum = Some(now);

        let (ox, oy) = self.scroll_origin;
        events.push(PlatformEvent::MouseWheel {
            x: ox,
            y: oy,
            delta_x: (self.velocity_x * move_steps) as f64,
            delta_y: (self.velocity_y * move_steps) as f64,
        });

        // `powf`, not a repeated multiply, because `elapsed_steps` is
        // fractional at any refresh rate that is not the reference one — at
        // 120Hz every tick is half a step. Geometric decay is what makes that
        // meaningful: 0.95^0.5 twice is 0.95 once, so the curve does not depend
        // on how finely it is sampled — and, since #557, does not depend on
        // whether it was sampled at all.
        let decay = MOMENTUM_FRICTION.powf(elapsed_steps);
        self.velocity_x *= decay;
        self.velocity_y *= decay;
        true
    }
}
