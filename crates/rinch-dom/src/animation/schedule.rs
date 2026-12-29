//! When a node's animations next need a frame (#3318).
//!
//! After a tick, `next_change_ms` answers the time at which the node's
//! animated output will next be drawn differently from what it shows now, so
//! the shell can sleep until then instead of ticking every vsync. A
//! steadily moving animation answers the next sample; one moving a fraction
//! of a pixel a second answers a few times a second.
//!
//! It samples ahead rather than solving the easing function: a step of
//! [`SCAN_STEP_MS`], about one frame of a 240 Hz display, for up to
//! [`SCAN_HORIZON_MS`]. Sampling is exact, to within one
//! [`SCAN_STEP_MS`], for every easing (a cubic-bézier
//! that overshoots and comes back, `steps()`, `linear()` with any stops)
//! where an analytic answer would need each function solved for the time its
//! output crosses a threshold, and it is cheap: each step is an interpolation
//! of the node's keyframes, with no restyle and no paint. Nothing found
//! within the horizon answers the horizon, so the node is looked at again
//! then.
//!
//! The animation's own boundaries are answered as well, whatever the
//! sampling finds: the end of its delay, of each iteration, and of its
//! active duration. The tick at the end is the one that writes a fill or
//! hands the cascaded values back (#782, #783), and it must happen on time
//! even when the last frames moved nothing.

use crate::computed_style::ComputedStyle;
use crate::transition::{AnimatableValue, TransitionProperty};

use super::types::{ActiveAnimation, AnimationResult, IterationCount};
use super::visible::Judge;

/// How far apart the look-ahead samples are: about one frame at 240 Hz.
pub const SCAN_STEP_MS: f64 = 1000.0 / 240.0;

/// How far ahead the look-ahead goes before it gives up and answers the
/// horizon: the node is looked at again then.
pub const SCAN_HORIZON_MS: f64 = 250.0;

/// The values `animations` write at `time_ms`, last writer of a property
/// winning, as the tick applies them in order, without the ones the node's
/// own `!important` declarations hold.
pub(crate) fn merged_values_at(
    animations: &[ActiveAnimation],
    time_ms: f64,
) -> Vec<(TransitionProperty, AnimatableValue)> {
    let mut merged: Vec<(TransitionProperty, AnimatableValue)> = Vec::new();
    for anim in animations {
        if let AnimationResult::Values(values) = anim.applied_values_at(time_ms) {
            for (prop, value) in values {
                match merged.iter_mut().find(|(p, _)| *p == prop) {
                    Some(slot) => slot.1 = value,
                    None => merged.push((prop, value)),
                }
            }
        }
    }
    merged
}

/// The time, after `now_ms`, at which the node whose running animations
/// are `animations` and whose style is `style` next needs a tick: its drawn
/// output changes then, or one of its animations reaches a boundary.
/// `None` when nothing of it moves on its own (every animation paused or
/// settled).
pub(crate) fn next_change_ms(
    animations: &[ActiveAnimation],
    judge: &Judge,
    style: &ComputedStyle,
    now_ms: f64,
) -> Option<f64> {
    let moving: Vec<&ActiveAnimation> = animations
        .iter()
        .filter(|a| !a.is_paused() && !a.settled)
        .collect();
    if moving.is_empty() {
        return None;
    }
    // A pending animation starts on the frame that renders its element
    // (#768): it has no clock yet to look ahead on.
    if moving.iter().any(|a| a.pending) {
        return Some(now_ms + SCAN_STEP_MS);
    }
    let mut due = now_ms + SCAN_HORIZON_MS;
    for anim in &moving {
        if let Some(b) = next_boundary_ms(anim, now_ms) {
            due = due.min(b);
        }
    }
    Some(first_change_ms(now_ms, due, |t| {
        merged_values_at(animations, t)
            .iter()
            .any(|(prop, value)| judge.differs(style, *prop, value))
    }))
}

/// The first look-ahead sample after `now_ms`, [`SCAN_STEP_MS`] apart and
/// before `due_ms`, at which `differs_at` says the output is drawn
/// differently; `due_ms` when none is. Animations and transitions (#3344)
/// both look ahead with it.
pub(crate) fn first_change_ms(
    now_ms: f64,
    due_ms: f64,
    mut differs_at: impl FnMut(f64) -> bool,
) -> f64 {
    let mut t = now_ms + SCAN_STEP_MS;
    while t < due_ms {
        if differs_at(t) {
            return t;
        }
        t += SCAN_STEP_MS;
    }
    due_ms
}

/// The first of `anim`'s boundaries after `now_ms` on the shared clock: the
/// end of its delay, of its current iteration, or of its active duration.
fn next_boundary_ms(anim: &ActiveAnimation, now_ms: f64) -> Option<f64> {
    let begin = anim.start_time_ms + anim.delay_ms;
    if now_ms < begin {
        return Some(begin);
    }
    if anim.duration_ms <= 0.0 {
        return None;
    }
    let done = (now_ms - begin) / anim.duration_ms;
    let next_iteration = begin + (done.floor() + 1.0) * anim.duration_ms;
    let end = match anim.iteration_count {
        IterationCount::Finite(n) => Some(begin + n * anim.duration_ms),
        IterationCount::Infinite => None,
    };
    match end {
        Some(end) if end <= now_ms => None,
        Some(end) => Some(next_iteration.min(end)),
        None => Some(next_iteration),
    }
}
