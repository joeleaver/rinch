//! The Android touch recogniser: one finger's motion stream translated into the
//! pointer events [`RinchApp`](crate::app::RinchApp) already speaks.
//!
//! It lives here rather than in `android_runtime` because that module only
//! compiles for `target_os = "android"`, and this translation is the part worth
//! testing. Once [`TouchAction`] stands in for `android_activity`'s
//! `MotionAction` — an Android-target-only dependency — the recogniser is a
//! small state machine over a point and a clock with no Android left in it, and
//! a synthetic sequence on the host is the only way to keep it honest.
//!
//! A gesture ends as exactly one of three things, and the state machine is what
//! guarantees the "exactly":
//!
//! | the finger | becomes | emitted |
//! |---|---|---|
//! | moves past [`SCROLL_THRESHOLD`] | a scroll | `PointerCancel`, then a `MouseWheel` per move, then momentum |
//! | lifts while still | a tap | `MouseDown`/`MouseUp` (left) at the down point |
//! | stays still past [`LONG_PRESS_TIMEOUT`] | a context menu | `MouseDown`/`MouseUp` (right) |
//!
//! Only the first of those three abandons something. A tap and a long press
//! each *complete* the press they started, so they end with a release; a scroll
//! takes the gesture away from whatever was under the finger, and
//! [`PlatformEvent::PointerCancel`] is how the document is told. Nothing else
//! ends a gesture here — see the note on `PointerCancel` in
//! [`TouchGesture::process`] for why there is no scroll-end event beside it.

use std::time::{Duration, Instant};

use rinch_platform::{MouseButton, PlatformEvent};

mod event_clock;
mod process;
mod samples;
mod timers;
mod tuning;

#[cfg(test)]
mod tests;

pub(crate) use event_clock::EventClock;
use tuning::*;

/// The motion actions the recogniser distinguishes.
///
/// `android_runtime` maps `android_activity::input::MotionAction` onto this;
/// everything it does not name arrives as [`TouchAction::Other`] and is ignored,
/// which is what the original `_ => {}` arm did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TouchAction {
    Down,
    Move,
    Up,
    Cancel,
    HoverMove,
    Other,
}

enum TouchState {
    Idle,
    /// Finger down, still within [`SCROLL_THRESHOLD`] of where it landed and not
    /// yet held long enough to be a long press. `down_at` is what the long-press
    /// deadline is measured from, so the timer lives and dies with this state:
    /// leaving `Pending` — by scrolling, by lifting, by cancelling — cancels it
    /// without any separate bookkeeping.
    Pending {
        x: f32,
        y: f32,
        down_at: Instant,
    },
    /// Finger is dragging — every move it makes emits the distance it covered.
    ///
    /// It used to carry `last_x` / `last_y` for the wheel event to subtract
    /// from. That position is now the newest entry in
    /// [`TouchGesture::samples`], which the launch speed needs kept anyway: two
    /// records of where the finger last was are one more than can be held in
    /// agreement, and of the two the sample ring is the one that has to exist.
    Scrolling,
    /// The long press already fired its context event. The rest of this gesture
    /// belongs to the menu that just opened: further movement must not scroll
    /// the list underneath it, and the lift must not click through it.
    LongPressed,
}

pub(crate) struct TouchGesture {
    state: TouchState,
    /// Velocity for momentum scrolling, in pixels per [`MOMENTUM_TICK`].
    ///
    /// Still per-tick, because that is the unit [`MOMENTUM_FRICTION`] was tuned
    /// in and K39's curve is written in — but it is now *derived* from a
    /// pixels-per-second estimate rather than being a per-sample distance
    /// wearing the same name. See [`VELOCITY_WINDOW`].
    velocity_x: f32,
    velocity_y: f32,
    /// Where to send scroll events (the initial touch point).
    scroll_origin: (f32, f32),
    /// When the fling was last advanced, so the next advance knows how much
    /// time it owes. `None` between flings.
    ///
    /// **Seeded at the lift, not at the first tick** (issue #558). The instant
    /// the finger left the glass is the instant the fling started; it is the
    /// same `now` [`Self::process`] is already handed on the `Up`, and it was
    /// simply not kept. Without it the first tick had nothing to measure
    /// against and was charged a flat 60Hz step however soon it landed — twice
    /// the travel the elapsed time earns on a 120Hz panel and four times on a
    /// 240Hz one, a kick at the moment the finger leaves the glass on exactly
    /// the hardware the rest of this file was corrected for.
    ///
    /// It also puts the lift under [`MOMENTUM_MAX_STALL`] like every other
    /// tick, so an app backgrounded in the instant after a flick does not start
    /// coasting when it comes back.
    last_momentum: Option<Instant>,
    /// The recent finger positions, oldest first, and how many of the slots are
    /// filled. Two jobs, and it is worth being clear that the second is the one
    /// that justifies the array: the newest entry is what a `Move` subtracts
    /// from to get its wheel delta, and the whole window is what the launch
    /// speed is measured across at the lift. See [`VELOCITY_WINDOW`].
    ///
    /// Each is stamped with the instant the digitiser sampled the finger, not
    /// the instant the loop woke up and read it — [`EventClock`] is what
    /// recovers the difference, and why it is worth recovering.
    samples: [Option<(Instant, f32, f32)>; SAMPLE_WINDOW],
    sample_count: usize,
}
