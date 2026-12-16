//! Snapping a fling where it would end (#3658; design:
//! `docs/design/scroll-snap.md` §3, "Flings"). Chromium's
//! `cc::SnapFlingController`, on the momentum coast a platform runs after the
//! fingers flick and lift (macOS's `ScrollSource::Momentum` cycle, Windows'
//! DirectManipulation inertia):
//!
//! - Each momentum wheel over a snap container is compared with the one
//!   before it. Once the coast is seen to decay (a delta under
//!   [`MAX_DECAY`] of the last, or under the last at all for
//!   [`FRAMES_TO_WAIT_FOR_DECAY`] frames running), where it would come to
//!   rest is predicted as the geometric series' sum, `delta / (1 - decay)`
//!   (`SnapFlingCurve::EstimateDisplacement`, decay at most
//!   [`MAX_SLOW_DECAY`]).
//! - A position is chosen from there with the Page key strategy, Chrome's
//!   `CreateForDisplacement`: the one nearest the predicted end among those
//!   ahead, held at the first `scroll-snap-stop: always` area it passes. The
//!   container glides straight to it on the fling curve
//!   ([`CurveKind::Fling`]), and the rest of the coast's events are dropped
//!   for it, as Chrome consumes them. So a flick lands on the position its
//!   coast was headed for, not past it with a glide back.
//! - With nothing in reach (a `proximity` container) the coast runs on and
//!   settles where it ends, as before.
//!
//! The fingers touching again stop the glide (`on_scroll_gesture`), as
//! Chrome's next `GestureScrollBegin` clears its snap fling.

use super::RinchApp;
use super::scroll_curve::CurveKind;
use super::scroll_snap::near_px;
use super::scroll_snap::{Wait, precise};
use super::smooth_wheel::{WheelAxis, offset_bounds};
use rinch_dom::RinchDocument;
use rinch_dom::scroll_snap::SnapStrategy;

/// A coast decaying by less than this a frame is decaying
/// (`kMaxDecayFactor`).
const MAX_DECAY: f64 = 0.96;
/// The decay the prediction uses at most, for a coast that decays slowly
/// (`kMaxSlowDecayFactor`).
const MAX_SLOW_DECAY: f64 = 0.99;
/// After this many decaying frames in a row, any decay under 1 predicts
/// (`kMaxFramesToWaitForDecay`).
const FRAMES_TO_WAIT_FOR_DECAY: u32 = 3;

/// One momentum coast over a snap container, as read so far.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fling {
    node: u64,
    /// The coast's last delta, `[x, y]` in the DOM's sign.
    last: [f64; 2],
    /// Frames in a row whose delta was shorter than the one before.
    decaying: u32,
    /// The container is gliding to its snap position: the coast's events are
    /// dropped for it.
    snapped: bool,
}

/// Where a coast whose last two deltas were `prev` and `delta` comes to rest,
/// from where it is: `None` until it is seen to decay.
pub(crate) fn predict_displacement(
    prev: [f64; 2],
    delta: [f64; 2],
    decaying: u32,
) -> Option<[f64; 2]> {
    let len = |v: [f64; 2]| v[0].hypot(v[1]);
    let (now, before) = (len(delta), len(prev));
    if before <= 0.0 {
        return None;
    }
    let decay = now / before;
    let slow = decaying >= FRAMES_TO_WAIT_FOR_DECAY;
    if !(decay < MAX_DECAY || (slow && decay < 1.0)) {
        return None;
    }
    let sum = 1.0 / (1.0 - decay.min(MAX_SLOW_DECAY));
    Some([delta[0] * sum, delta[1] * sum])
}

impl RinchApp {
    /// A momentum wheel of `delta` (`[x, y]`, the DOM's sign) over snap
    /// container `node`. Answers whether the coast is now the fling's, and
    /// the wheel scrolls nothing.
    pub(super) fn snap_momentum_wheel(
        &mut self,
        d: &mut RinchDocument,
        node: u64,
        delta: [f64; 2],
    ) -> bool {
        let flings = &mut self.snap_gestures.flings;
        let Some(i) = flings.iter().position(|f| f.node == node) else {
            flings.push(Fling {
                node,
                last: delta,
                decaying: 0,
                snapped: false,
            });
            return false;
        };
        let fling = &mut flings[i];
        if fling.snapped {
            return true;
        }
        let len = |v: [f64; 2]| v[0].hypot(v[1]);
        fling.decaying = if len(delta) < len(fling.last) {
            fling.decaying + 1
        } else {
            0
        };
        let prev = std::mem::replace(&mut fling.last, delta);
        let Some(disp) = predict_displacement(prev, delta, fling.decaying) else {
            return false;
        };
        let current = (
            precise(d, node, WheelAxis::Horizontal),
            precise(d, node, WheelAxis::Vertical),
        );
        let intended = (current.0 + disp[0], current.1 + disp[1]);
        let axes = (
            disp[0] != 0.0 && d.snaps_on(node, false),
            disp[1] != 0.0 && d.snaps_on(node, true),
        );
        let Some(target) = d.snap_choose(node, current, intended, SnapStrategy::PageKey, axes)
        else {
            return false;
        };
        // A `proximity` container with nothing in reach (the choice is the
        // predicted end itself, clamped into the scroll range as the choice
        // clamps it) coasts on, and settles where the coast stops.
        let near = near_px(d);
        let stays = |on: bool, to: f64, end: f64, axis: WheelAxis| {
            let (min, max) = offset_bounds(d, node, axis);
            !on || (to - end.clamp(min, max)).abs() < near
        };
        if stays(axes.0, target.0, intended.0, WheelAxis::Horizontal)
            && stays(axes.1, target.1, intended.1, WheelAxis::Vertical)
        {
            return false;
        }
        self.snap_gestures.flings[i].snapped = true;
        let now = d.animation_now_ms();
        // With smooth scrolling off the glide lands on its first frame, as
        // every gesture's snap does.
        for (axis, on, to) in [
            (WheelAxis::Horizontal, axes.0, target.0),
            (WheelAxis::Vertical, axes.1, target.1),
        ] {
            if on {
                self.smooth_wheel
                    .animate_to(d, node, axis, to, CurveKind::Fling, now);
            }
        }
        d.snap_gesture_began(node);
        Self::snap_note_heading(
            d,
            node,
            [axes.0.then_some(target.0), axes.1.then_some(target.1)],
        );
        // It settles from where the glide ends: there, unless something
        // stopped it short.
        self.snap_gestures.set(node, Wait::SETTLE);
        true
    }
}
