//! Smooth wheel scrolling (#2287): a wheel notch glides to where it scrolls
//! to, over a fraction of a second, the way Chrome's does, instead of jumping
//! there in one frame.
//!
//! A *line* wheel (winit's `MouseScrollDelta::LineDelta`, a mouse wheel's
//! notch, reported as `PlatformEvent::MouseWheelLines`) animates; a *pixel*
//! wheel (`PixelDelta`: a trackpad, a high-resolution wheel, Android's fling)
//! stays direct, as it is in Chrome, because the device already reports a
//! stream of small moves.
//!
//! # The curve is Chromium's
//!
//! [`ScrollCurve`] is a port of `cc::ScrollOffsetAnimationCurve`
//! (`cc/animation/scroll_offset_animation_curve.cc`), the curve Chromium runs
//! for an animated wheel scroll (`ScrollType::kMouseWheel` →
//! `DurationBehavior::kInverseDelta`, eased by `EaseInOutWithInitialSlope`):
//!
//! - **The ease** is `cubic-bezier(0.42, y1, 0.58, 1)`, CSS's `ease-in-out`
//!   with its first control point's `y` scaled to start at the curve's current
//!   velocity: `y1 = 0.42 × slope`. From rest, `slope = 0` and it is plain
//!   `ease-in-out`.
//! - **The duration** falls as the distance grows: 12 frames (of 60 Hz, so
//!   200 ms) up to 120 px, 6 frames (100 ms) from 480 px, linear between
//!   (`kInverseDeltaRampStartPx` / `kInverseDeltaRampEndPx`,
//!   `kInverseDeltaMinDuration` / `kInverseDeltaMaxDuration`,
//!   `kDurationDivisor = 60`).
//! - **A new notch retargets** the running curve (`UpdateTarget`): it starts a
//!   new segment from where the scroll is now, to the new target, with an
//!   initial slope that keeps the velocity it has, and a duration that is the
//!   smaller of the distance's own and `2.5 ×` the time the remaining distance
//!   would take at the present velocity (`VelocityBasedDurationBound`).
//!
//! Measured in Chromium 153 on Linux (Playwright's build, a non-precise wheel
//! synthesised with `chrome.gpuBenchmarking.smoothScrollByXY` and
//! `MOUSE_INPUT`; `scrollTop` sampled every rAF): a 40 px notch fits
//! `ease-in-out` over 172 ms, 200 px over 154 ms and 600 px over 78 ms, each
//! about 25 ms under the source's 200 / 178 / 100 ms because Chromium takes
//! the time from the input event to the first animation frame off the curve
//! (`SegmentDuration`'s `delayed_by`). rinch starts the curve when it handles
//! the notch, which is that event, so it uses the source's durations as they
//! are. Chrome's samples for the 40 px notch, one per 16.7 ms frame:
//! 1, 3, 7, 13, 19, 26, 31, 36, 39, 40.
//!
//! # Through the existing scroll path
//!
//! Each frame of the animation is one call of
//! [`RinchApp::scroll_vertically_by`] (or its horizontal twin): the scroll
//! write a wheel notch made before, with its device-pixel snapping, its
//! `mark_scrolled` damage and its `onscroll`. No layout and no restyle.
//!
//! # Programmatic scrolls (#2291)
//!
//! A scroll write to a box whose computed `scroll-behavior` is `smooth` (a
//! `scroll_top` / `scroll_left` write, `NodeHandle::scroll_to` with
//! `ScrollBehavior::Smooth`, a scroll-into-view — the editor's caret reveal
//! included, as Chrome's is) does not move the offset: `rinch-dom` queues it
//! (`ScrollState::smooth_scroll_requests`) and [`RinchApp::tick_wheel_scroll`]
//! starts an animation toward it, on the same frames as a wheel glide, with
//! [`CurveKind::Programmatic`]'s duration and ease. Measured in Chrome 158
//! (headless, `scrollTop` sampled every rAF after a smooth `scrollTop`
//! write): the duration is `sqrt(|delta|)` frames of 60 Hz — 40 px in about
//! 100 ms, 400 px in 330 ms, 2500 px in 820 ms — capped at 1.5 s (10 000 px
//! and 25 000 px both took 1.48 s), and the ease is
//! `cubic-bezier(0.42, 0, 0, 1)`, which fits all three runs to 1.1% RMS of
//! the distance, starting at the write. (Chromium's source names the
//! duration `kDeltaBased`; the ease is not the wheel's `ease-in-out`.) A
//! second smooth write retargets the running animation as a notch does.
//! Smooth programmatic scrolling is on whatever the wheel switch says: the
//! page asked for it. [`RinchApp::set_smooth_programmatic_scroll`] turns it
//! off (the hook for the OS reduced-motion setting, #2209): requests then
//! land on the next frame.
//!
//! # What ends one early
//!
//! The scroll offset is compared, every frame, with what the animation last
//! wrote; anything else that moved it — a `scroll_top` write, a scrollbar
//! drag, the editor revealing its caret, a keyboard scroll, a trackpad —
//! wins, and the animation stops where that put it. A scrollbar press on the
//! animating scroller stops it too, before the thumb moves.

use super::RinchApp;
use super::scroll_curve::{CurveKind, EPSILON, ScrollCurve};
use rinch_core::dom::DomLayout;
use rinch_dom::RinchDocument;

/// Whether a `RinchApp` created from now on, on this thread, animates wheel
/// notches ([`App::smooth_wheel_scroll`](crate::App::smooth_wheel_scroll)
/// calls this before the window's app is created).
pub fn set_smooth_wheel_scroll_default(enabled: bool) {
    SMOOTH_OFF_BY_DEFAULT.set(!enabled);
}

thread_local! {
    static SMOOTH_OFF_BY_DEFAULT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Which offset an animation moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WheelAxis {
    Vertical,
    Horizontal,
}

/// One scroller's animation on one axis.
#[derive(Debug, Clone)]
pub(crate) struct WheelAnimation {
    pub(crate) node: u64,
    pub(crate) axis: WheelAxis,
    pub(crate) curve: ScrollCurve,
    /// The offset this animation last wrote (or found, when it started). A
    /// different one at the next frame means something else scrolled it.
    pub(crate) written: f64,
    /// A scroll snap settle's glide (#3658): the container's own snapping,
    /// which a `lock_scroll` taken since does not stop (as it does not stop
    /// the app's own smooth scroll), while it still follows the wheel's
    /// switch and curve. Cleared by any retarget, which is a gesture's.
    pub(crate) settle: bool,
}

/// The smooth-scroll state of one [`RinchApp`].
#[derive(Debug)]
pub(crate) struct SmoothWheelState {
    pub(crate) enabled: bool,
    /// Whether a `scroll-behavior: smooth` programmatic scroll animates
    /// (#2291); off, it lands on the next frame.
    pub(crate) programmatic: bool,
    pub(crate) running: Vec<WheelAnimation>,
    /// Set while a [`PlatformEvent::MouseWheelLines`](rinch_platform::PlatformEvent::MouseWheelLines)
    /// is being handled as the `MouseWheel` it stands for, so that arm knows
    /// its default scroll animates.
    pub(crate) line_wheel: bool,
    /// The glides' own time, in ms: it moves by the document clock's forward
    /// steps only (`glide_now`), so a wall clock set back mid-glide neither
    /// replays the curve backwards nor stalls it until the clock catches up.
    glide_ms: f64,
    /// The document clock's reading at the last `glide_now`.
    clock_seen: Option<f64>,
}

impl Default for SmoothWheelState {
    fn default() -> Self {
        Self {
            enabled: !SMOOTH_OFF_BY_DEFAULT.get(),
            programmatic: true,
            running: Vec::new(),
            line_wheel: false,
            glide_ms: 0.0,
            clock_seen: None,
        }
    }
}

/// The scroll range of `id` on `axis`, `(min, max)`: `0..=range`, or
/// `-range..=0` horizontally for a container that scrolls from its right
/// edge (`scrollbar::scroll_bounds`, #2546).
pub(crate) fn offset_bounds(doc: &RinchDocument, id: u64, axis: WheelAxis) -> (f64, f64) {
    use rinch_dom::paint::scrollbar::{ScrollbarAxis, scroll_bounds};
    let axis = match axis {
        WheelAxis::Vertical => ScrollbarAxis::Vertical,
        WheelAxis::Horizontal => ScrollbarAxis::Horizontal,
    };
    scroll_bounds(&doc.tree, id, axis)
}

/// `id`'s offset on `axis`, and the sub-device-pixel remainder kept with it.
fn precise_offset(doc: &RinchDocument, id: u64, axis: WheelAxis) -> Option<(f64, f64)> {
    let node = doc.tree.get(id)?;
    Some(match axis {
        WheelAxis::Vertical => (node.scroll_offset.1, node.scroll_remainder.1),
        WheelAxis::Horizontal => (node.scroll_offset.0, node.scroll_remainder.0),
    })
}

impl RinchApp {
    /// Turn smooth wheel scrolling on (the default) or off. Off, a wheel
    /// notch scrolls its whole distance in the frame it arrives, as before
    /// #2287; an animation running when it is turned off ends at its target
    /// on the next frame.
    pub fn set_smooth_wheel_scroll(&mut self, enabled: bool) {
        self.smooth_wheel.enabled = enabled;
    }

    /// Whether wheel notches animate.
    pub fn smooth_wheel_scroll_enabled(&self) -> bool {
        self.smooth_wheel.enabled
    }

    /// Whether a wheel or smooth programmatic scroll animation is running, or
    /// a smooth scroll is waiting to start (the frame clock must keep
    /// turning).
    pub fn wheel_scroll_animating(&self) -> bool {
        !self.smooth_wheel.running.is_empty()
            || self
                .doc
                .as_ref()
                .is_some_and(|d| !d.borrow().tree.scroll.smooth_scroll_requests.is_empty())
    }

    /// Turn `scroll-behavior: smooth` for programmatic scrolls on (the
    /// default) or off (#2291). Off, a smooth scroll write lands on the next frame with no
    /// glide (an `auto` write lands in the write itself), and one running ends at its target
    /// on the next frame:
    /// the switch for the OS's reduced-motion setting (#2209).
    pub fn set_smooth_programmatic_scroll(&mut self, enabled: bool) {
        self.smooth_wheel.programmatic = enabled;
    }

    /// Whether `scroll-behavior: smooth` programmatic scrolls animate.
    pub fn smooth_programmatic_scroll_enabled(&self) -> bool {
        self.smooth_wheel.programmatic
    }
}

impl SmoothWheelState {
    /// The glides' time for a document clock reading of `clock` ms: the last
    /// one plus however far the clock moved *forward* since. A step back (the
    /// wall clock corrected) counts as no time, and the next frame carries on
    /// from there.
    pub(crate) fn glide_now(&mut self, clock: f64) -> f64 {
        if let Some(seen) = self.clock_seen {
            self.glide_ms += (clock - seen).max(0.0);
        }
        self.clock_seen = Some(clock);
        self.glide_ms
    }

    /// A line wheel's `delta` content px on `axis` of `id`: start an
    /// animation toward it, or move the running one's target on by it.
    /// Answers whether the target moved (a notch into a scroller whose
    /// animation is already headed for its end moves nothing).
    pub(crate) fn animate(
        &mut self,
        doc: &RinchDocument,
        id: u64,
        axis: WheelAxis,
        delta: f64,
    ) -> bool {
        self.animate_by(doc, id, axis, delta, CurveKind::Wheel)
    }

    /// Where the animation running on `id`'s `axis` is headed, if one runs
    /// and nothing else has moved the offset since it last wrote.
    pub(crate) fn heading_to(&self, doc: &RinchDocument, id: u64, axis: WheelAxis) -> Option<f64> {
        let (offset, _) = precise_offset(doc, id, axis)?;
        self.running
            .iter()
            .find(|a| a.node == id && a.axis == axis && a.written == offset)
            .map(|a| a.curve.target())
    }

    /// `delta` px on `axis` of `id` on a `kind` curve: start an animation, or
    /// move the running one's target on by it (and make its next segment a
    /// `kind` one). Answers whether the target moved.
    pub(crate) fn animate_by(
        &mut self,
        doc: &RinchDocument,
        id: u64,
        axis: WheelAxis,
        delta: f64,
        kind: CurveKind,
    ) -> bool {
        let Some((offset, remainder)) = precise_offset(doc, id, axis) else {
            return false;
        };
        let now = self.glide_now(doc.animation_now_ms());
        let (min, max) = offset_bounds(doc, id, axis);
        let running = self
            .running
            .iter_mut()
            .find(|a| a.node == id && a.axis == axis && a.written == offset);
        if let Some(anim) = running {
            let target = (anim.curve.target() + delta).clamp(min, max);
            if target == anim.curve.target() {
                return false;
            }
            anim.curve.set_kind(kind);
            anim.curve.update_target(now, target);
            anim.settle = false;
            return true;
        }
        // Nothing runs there, or something else has moved it since (stale).
        self.running.retain(|a| !(a.node == id && a.axis == axis));
        let initial = offset + remainder;
        let target = (initial + delta).clamp(min, max);
        if (target - initial).abs() < EPSILON {
            return false;
        }
        self.running.push(WheelAnimation {
            node: id,
            axis,
            curve: ScrollCurve::of_kind(kind, initial, target, now),
            written: offset,
            settle: false,
        });
        true
    }
}

impl SmoothWheelState {
    /// Mark the glide running on `id`'s `axis` as a snap settle's
    /// ([`WheelAnimation::settle`]).
    pub(crate) fn mark_settle(&mut self, id: u64, axis: WheelAxis) {
        if let Some(a) = self
            .running
            .iter_mut()
            .find(|a| a.node == id && a.axis == axis)
        {
            a.settle = true;
        }
    }

    /// A smooth programmatic scroll of `id` on `axis` to `target` (#2291):
    /// retarget the animation running there (whatever started it), or start
    /// one from where the offset is.
    /// The animation starts at `at_ms` on the document clock (when the write
    /// was made, which may be before this frame); a retarget, now.
    pub(crate) fn animate_to(
        &mut self,
        doc: &RinchDocument,
        id: u64,
        axis: WheelAxis,
        target: f64,
        kind: CurveKind,
        at_ms: f64,
    ) {
        let Some((offset, remainder)) = precise_offset(doc, id, axis) else {
            return;
        };
        let clock = doc.animation_now_ms();
        let now = self.glide_now(clock);
        let start = now - (clock - at_ms).max(0.0);
        let (min, max) = offset_bounds(doc, id, axis);
        let target = target.clamp(min, max);
        let running = self
            .running
            .iter_mut()
            .find(|a| a.node == id && a.axis == axis && a.written == offset);
        if let Some(anim) = running {
            // Already headed there: nothing to retarget, as `animate_by` answers.
            if anim.curve.target() == target {
                return;
            }
            anim.curve.set_kind(kind);
            anim.curve.update_target(now, target);
            anim.settle = false;
            return;
        }
        self.running.retain(|a| !(a.node == id && a.axis == axis));
        let initial = offset + remainder;
        if (target - initial).abs() < EPSILON {
            return;
        }
        self.running.push(WheelAnimation {
            node: id,
            axis,
            curve: ScrollCurve::of_kind(kind, initial, target, start),
            written: offset,
            settle: false,
        });
    }
}

impl RinchApp {
    /// Turn the smooth scroll requests `rinch-dom` queued since the last frame
    /// (#2291) into animations, or, with the switch off, land them.
    pub(crate) fn start_smooth_scroll_requests(
        &mut self,
        doc: &std::rc::Rc<std::cell::RefCell<RinchDocument>>,
    ) {
        // The range a request glides to is the one the frame's layout finds:
        // a batch that adds a row and then scrolls to the end means the new
        // end (#3928). `after_layout` starts them there: waiting for a turn
        // that finds nothing owed would wait for as long as an animation of a
        // laid-out property dirties every one.
        if doc.borrow().layout_pending() {
            return;
        }
        let requests = doc.borrow_mut().tree.take_smooth_scroll_requests();
        if requests.is_empty() {
            return;
        }
        let mut d = doc.borrow_mut();
        // Where each snap container is headed, both axes at once (#3694).
        let mut headings: Vec<(u64, [Option<f64>; 2])> = Vec::new();
        for r in requests {
            let axis = if r.vertical {
                WheelAxis::Vertical
            } else {
                WheelAxis::Horizontal
            };
            self.smooth_wheel.animate_to(
                &d,
                r.node,
                axis,
                r.target,
                CurveKind::Programmatic,
                r.at_ms,
            );
            // A snap container glides to the position its write chose, and
            // settles from where the glide ends (`scroll_snap`): the choice
            // waits for it when the write came with a layout owed.
            self.snap_owe_settle(&mut d, r.node, super::scroll_snap::Wait::SETTLE);
            let i = headings
                .iter()
                .position(|(n, _)| *n == r.node)
                .unwrap_or_else(|| {
                    headings.push((r.node, [None, None]));
                    headings.len() - 1
                });
            headings[i].1[usize::from(r.vertical)] = Some(r.target);
        }
        for (node, to) in headings {
            Self::snap_note_heading(&mut d, node, to);
        }
    }

    /// One frame of every running wheel animation, from the `AboutToWait`
    /// frame clock: each scroller moves to where its curve is now and fires
    /// its `onscroll`. Answers whether any is still running — whether the
    /// clock must keep turning.
    pub(crate) fn tick_wheel_scroll(&mut self) -> bool {
        let Some(doc) = self.doc.clone() else {
            self.smooth_wheel.running.clear();
            return false;
        };
        self.start_smooth_scroll_requests(&doc);
        // Snap containers whose gesture is over start their settle glides
        // (`scroll_snap`), which this frame then moves.
        self.tick_snap_settles(&doc);
        if self.smooth_wheel.running.is_empty() {
            return false;
        }
        let dragged = self.scrollbar_drag.as_ref().map(|d| d.node_id);
        let (wheel_on, programmatic_on) =
            (self.smooth_wheel.enabled, self.smooth_wheel.programmatic);
        let mut fired: Vec<(u64, usize)> = Vec::new();
        let mut moved_any = false;
        {
            let mut d = doc.borrow_mut();
            let now = self.smooth_wheel.glide_now(d.animation_now_ms());
            self.smooth_wheel.running.retain_mut(|anim| {
                let Some((offset, remainder)) = precise_offset(&d, anim.node, anim.axis) else {
                    return false;
                };
                // Something else scrolled it, the scrollbar has it, or a
                // `lock_scroll` (#474) now keeps the user's gestures off it (a
                // wheel glide; the app's own smooth scroll goes on, as its
                // instant writes do, and so does a snap settle, #3658).
                if offset != anim.written
                    || dragged == Some(anim.node)
                    || (anim.curve.kind() != CurveKind::Programmatic
                        && !anim.settle
                        && d.tree.scroll_locked_out(anim.node))
                {
                    return false;
                }
                let enabled = match anim.curve.kind() {
                    CurveKind::Wheel | CurveKind::Keyboard | CurveKind::Fling => wheel_on,
                    CurveKind::Programmatic => programmatic_on,
                };
                let finished = !enabled || anim.curve.is_finished(now);
                let to = if enabled {
                    anim.curve.value(now)
                } else {
                    anim.curve.target()
                };
                let (min, max) = offset_bounds(&d, anim.node, anim.axis);
                let to = to.clamp(min, max);
                let delta = to - (offset + remainder);
                let (moved, handler) = match anim.axis {
                    WheelAxis::Vertical => Self::scroll_vertically_by(&mut d, anim.node, delta),
                    WheelAxis::Horizontal => Self::scroll_horizontally_by(&mut d, anim.node, delta),
                };
                if moved {
                    moved_any = true;
                    if let Some(h) = handler
                        && !fired.iter().any(|(n, _)| *n == anim.node)
                    {
                        fired.push((anim.node, h));
                    }
                }
                anim.written = precise_offset(&d, anim.node, anim.axis).map_or(offset, |p| p.0);
                !finished
            });
        }
        if moved_any {
            self.scene_dirty = true;
        }
        let events: Vec<(usize, rinch_core::events::ScrollEvent)> = {
            let d = doc.borrow();
            fired
                .iter()
                .map(|&(node, h)| (h, Self::scroll_event_for(&d.tree, node)))
                .collect()
        };
        for (h, event) in events {
            use rinch_core::events::{EventHandlerId, dispatch_scroll_event};
            dispatch_scroll_event(EventHandlerId(h), event);
        }
        // A frame that moved something must be drawn even when it was the
        // last one.
        if self.smooth_wheel.running.is_empty() {
            self.smooth_wheel.clock_seen = None;
        }
        moved_any || !self.smooth_wheel.running.is_empty()
    }
}
