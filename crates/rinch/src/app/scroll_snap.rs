//! Scroll snapping's gestures (#3630; design: `docs/design/scroll-snap.md`
//! §3, "Gestures"). `rinch-dom` measures the snap areas, chooses positions,
//! snaps programmatic writes and re-snaps after layout
//! (`rinch_dom::scroll_snap`); this module decides *when* a gesture snaps.
//!
//! - A **line wheel** notch and a **key** choose their target up front
//!   ([`RinchApp::snap_line_wheel`], [`RinchApp::snap_key_target`]) and glide
//!   there; the container rests once the glide ends.
//! - A **pixel wheel**, a **scrollbar drag**, a **drag's auto-scroll**, the
//!   editor's **paging** and a **smooth programmatic scroll** move the offset
//!   as they always have, and the container is owed a **settle**: an End
//!   choice from where the gesture left it, once the gesture has ended, on
//!   the wheel's curve.
//!
//! Every container a gesture is moving is marked busy in `rinch-dom`
//! (`RinchDocument::snap_gesture_began`), so the re-snap after a layout leaves
//! it to the gesture, until `snap_gesture_ended` records where it rests.
//!
//! Nothing here runs for a container that does not snap: each hook first asks
//! `RinchDocument::snaps_on`, a field read, and the list of waits is empty.

use super::RinchApp;
use super::scroll_curve::CurveKind;
use super::smooth_wheel::{SmoothWheelState, WheelAxis};
use rinch_dom::RinchDocument;
use rinch_dom::scroll_snap::SnapStrategy;
use rinch_platform::{ScrollGesturePhase, ScrollGestureSource, WHEEL_LINE_PX};

/// How long after a pixel wheel's last event, from a device that reports no
/// gesture end (a mouse, X11, Windows), its gesture is taken to have ended.
pub(crate) const WHEEL_SETTLE_MS: f64 = 150.0;
/// How long after the fingers lift a settle waits for the momentum coast
/// macOS may start (Chromium's gap between the two).
pub(crate) const MOMENTUM_GRACE_MS: f64 = 100.0;
/// How long a momentum coast may go without an event before its lost end is
/// assumed.
pub(crate) const LOST_END_MS: f64 = 1000.0;

/// What a busy container waits for before it rests.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Wait {
    /// The glide running on it. `settle`: then make an End choice from where
    /// the glide left it (a settle's own glide, a smooth programmatic scroll);
    /// otherwise the glide went to its own choice (a notch, a key).
    Glide { settle: bool },
    /// The gesture is over at this document-clock time: settle then.
    At(f64),
    /// Fingers are on the touchpad.
    Finger,
    /// A momentum coast runs; its end is assumed lost at this time.
    Momentum(f64),
    /// The scrollbar is held.
    Scrollbar,
    /// A drag's auto-scroll is moving it.
    AutoScroll,
}

/// One busy container.
#[derive(Debug, Clone, Copy)]
struct Busy {
    node: u64,
    wait: Wait,
}

/// The snapping state of one [`RinchApp`].
#[derive(Debug, Default)]
pub(crate) struct SnapGestures {
    busy: Vec<Busy>,
    /// The line-wheel lines each container has been sent and not yet
    /// scrolled, `[x, y]`, in the DOM's sign.
    lines: Vec<(u64, [f64; 2])>,
    /// The source a `ScrollGesture` just said the next pixel wheel has.
    next_wheel: Option<ScrollGestureSource>,
}

impl SnapGestures {
    /// Whether nothing is waiting: the per-frame cost when nothing snaps.
    pub(crate) fn is_idle(&self) -> bool {
        self.busy.is_empty()
    }

    fn set(&mut self, node: u64, wait: Wait) {
        match self.busy.iter_mut().find(|b| b.node == node) {
            Some(b) => b.wait = wait,
            None => self.busy.push(Busy { node, wait }),
        }
    }

    fn forget_lines(&mut self, node: u64) {
        self.lines.retain(|(n, _)| *n != node);
    }

    /// When the earliest wait is over, on the document clock, for a timed
    /// wake: `now_ms` for one that is over already. A glide keeps the clock
    /// turning itself, and fingers resting on the pad end nothing.
    fn due_ms(&self, now_ms: f64, held: impl Fn(u64, Wait) -> bool) -> Option<f64> {
        self.busy
            .iter()
            .filter_map(|b| match b.wait {
                Wait::At(t) | Wait::Momentum(t) => Some(t),
                Wait::Finger => None,
                w @ (Wait::Glide { .. } | Wait::Scrollbar | Wait::AutoScroll) => {
                    (!held(b.node, w)).then_some(now_ms)
                }
            })
            .reduce(f64::min)
    }
}

fn vertical(axis: WheelAxis) -> bool {
    axis == WheelAxis::Vertical
}

/// `(current, intended)` for a choice on `axis` only: both axes at the
/// offset, `axis`'s at `from` and `to`.
fn on_axis(d: &RinchDocument, node: u64, axis: WheelAxis, from: f64, to: f64) -> [(f64, f64); 2] {
    let offset = d.tree.get(node).map_or((0.0, 0.0), |n| n.scroll_offset);
    if vertical(axis) {
        [(offset.0, from), (offset.0, to)]
    } else {
        [(from, offset.1), (to, offset.1)]
    }
}

/// `node`'s offset on `axis` with its sub-device-pixel remainder.
fn precise(d: &RinchDocument, node: u64, axis: WheelAxis) -> f64 {
    d.tree.get(node).map_or(0.0, |n| {
        if vertical(axis) {
            n.scroll_offset.1 + n.scroll_remainder.1
        } else {
            n.scroll_offset.0 + n.scroll_remainder.0
        }
    })
}

/// Where a scroll of `node` on `axis` starts from: where its glide is headed,
/// or its offset.
fn base(smooth: &SmoothWheelState, d: &RinchDocument, node: u64, axis: WheelAxis) -> f64 {
    smooth
        .heading_to(d, node, axis)
        .unwrap_or_else(|| precise(d, node, axis))
}

impl RinchApp {
    /// A line wheel's `delta` content px (the DOM's sign) on `axis` of snap
    /// container `node`: count it in lines, and once a whole line or more is
    /// counted, choose one target with the Wheel strategy and answer it.
    /// `None` while the count is under a line (nothing moves).
    pub(super) fn snap_line_wheel(
        &mut self,
        d: &RinchDocument,
        node: u64,
        axis: WheelAxis,
        delta: f64,
    ) -> Option<f64> {
        let i = usize::from(vertical(axis));
        let lines = delta / WHEEL_LINE_PX;
        let snap = &mut self.snap_gestures;
        let count = match snap.lines.iter_mut().find(|(n, _)| *n == node) {
            Some((_, c)) => &mut c[i],
            None => {
                snap.lines.push((node, [0.0; 2]));
                &mut snap.lines.last_mut()?.1[i]
            }
        };
        // A turn of direction starts the count again.
        if *count * lines < 0.0 {
            *count = 0.0;
        }
        *count += lines;
        let whole = count.trunc();
        if whole == 0.0 {
            return None;
        }
        *count -= whole;
        let from = base(&self.smooth_wheel, d, node, axis);
        let [current, intended] = on_axis(d, node, axis, from, from + whole * WHEEL_LINE_PX);
        let axes = (!vertical(axis), vertical(axis));
        let target = d.snap_choose(node, current, intended, SnapStrategy::Wheel, axes)?;
        Some(if vertical(axis) { target.1 } else { target.0 })
    }

    /// Where a key's scroll of snap container `node` on `axis` ends: `step`
    /// px from where it starts, or at `edge` for Home/End.
    pub(super) fn snap_key_target(
        &mut self,
        d: &RinchDocument,
        node: u64,
        axis: WheelAxis,
        step: super::keyboard_scroll::KeyStep,
        delta: f64,
        edge: f64,
    ) -> Option<f64> {
        use super::keyboard_scroll::KeyStep;
        let from = base(&self.smooth_wheel, d, node, axis);
        let (to, strategy) = match step {
            KeyStep::Line(_) => (from + delta, SnapStrategy::LineKey),
            KeyStep::Page(_) => (from + delta, SnapStrategy::PageKey),
            KeyStep::Edge(_) => (edge, SnapStrategy::End),
        };
        let [current, intended] = on_axis(d, node, axis, from, to);
        let axes = (!vertical(axis), vertical(axis));
        let target = d.snap_choose(node, current, intended, strategy, axes)?;
        // A key's snap starts the wheel's count again.
        self.snap_gestures.forget_lines(node);
        Some(if vertical(axis) { target.1 } else { target.0 })
    }

    /// Move snap container `node` on `axis` to `target`, its gesture's own
    /// choice: a glide when `glide`, which it rests at once the glide ends;
    /// otherwise at once, resting there. Answers the `onscroll` to fire for an
    /// immediate move.
    pub(super) fn snap_move_to(
        &mut self,
        d: &mut RinchDocument,
        node: u64,
        axis: WheelAxis,
        target: f64,
        kind: CurveKind,
        glide: bool,
    ) -> Option<usize> {
        if glide {
            let now = d.animation_now_ms();
            self.smooth_wheel
                .animate_to(d, node, axis, target, kind, now);
            d.snap_gesture_began(node);
            self.snap_gestures.set(node, Wait::Glide { settle: false });
            return None;
        }
        let delta = target - precise(d, node, axis);
        let (moved, handler) = match axis {
            WheelAxis::Vertical => Self::scroll_vertically_by(d, node, delta),
            WheelAxis::Horizontal => Self::scroll_horizontally_by(d, node, delta),
        };
        if moved {
            self.scene_dirty = true;
        }
        d.snap_gesture_ended(node);
        moved.then_some(handler).flatten()
    }

    /// A gesture that moves the offset itself (a pixel wheel, the scrollbar,
    /// a drag's auto-scroll, the editor's paging) moved snap container
    /// `node`, and it settles once `wait` is over.
    pub(super) fn snap_owe_settle(&mut self, d: &mut RinchDocument, node: u64, wait: Wait) {
        if !(d.snaps_on(node, true) || d.snaps_on(node, false)) {
            return;
        }
        d.snap_gesture_began(node);
        self.snap_gestures.forget_lines(node);
        self.snap_gestures.set(node, wait);
    }

    /// A pixel wheel moved snap container `node`: what it waits for follows
    /// the source the `ScrollGesture` before it named, if any. A wheel with
    /// no gesture also makes up for a finger whose end was lost.
    pub(super) fn snap_pixel_wheel(&mut self, d: &mut RinchDocument, node: Option<u64>) {
        let source = self.snap_gestures.next_wheel.take();
        if self.snap_gestures.is_idle() && node.is_none() {
            return;
        }
        let now = d.animation_now_ms();
        if source.is_none() {
            for b in &mut self.snap_gestures.busy {
                if b.wait == Wait::Finger {
                    b.wait = Wait::At(now + WHEEL_SETTLE_MS);
                }
            }
        }
        let Some(node) = node else { return };
        let wait = match source {
            Some(ScrollGestureSource::Finger) => Wait::Finger,
            Some(ScrollGestureSource::Momentum) => Wait::Momentum(now + LOST_END_MS),
            _ => Wait::At(now + WHEEL_SETTLE_MS),
        };
        self.snap_owe_settle(d, node, wait);
    }

    /// A `PlatformEvent::ScrollGesture`: the source it names is the next
    /// pixel wheel's, and its phase moves the waits on.
    pub(super) fn on_scroll_gesture(
        &mut self,
        source: ScrollGestureSource,
        phase: ScrollGesturePhase,
    ) {
        self.snap_gestures.next_wheel = Some(source);
        if self.snap_gestures.is_idle() {
            return;
        }
        let Some(doc) = self.doc.clone() else { return };
        let now = doc.borrow().animation_now_ms();
        let smooth = &mut self.smooth_wheel;
        for b in &mut self.snap_gestures.busy {
            b.wait = match (source, phase, b.wait) {
                // Fingers touching stop a settle, gliding or due.
                (
                    ScrollGestureSource::Finger,
                    ScrollGesturePhase::Started,
                    Wait::At(_) | Wait::Momentum(_) | Wait::Glide { settle: true },
                ) => {
                    smooth.running.retain(|a| a.node != b.node);
                    Wait::Finger
                }
                (ScrollGestureSource::Finger, ScrollGesturePhase::Ended, Wait::Finger) => {
                    Wait::At(now + MOMENTUM_GRACE_MS)
                }
                // A coast after the lift: wait for its end instead.
                (ScrollGestureSource::Momentum, ScrollGesturePhase::Started, Wait::At(_)) => {
                    Wait::Momentum(now + LOST_END_MS)
                }
                (ScrollGestureSource::Momentum, ScrollGesturePhase::Ended, Wait::Momentum(_)) => {
                    Wait::At(now)
                }
                (_, _, wait) => wait,
            };
        }
    }

    /// A press: a finger gesture whose end was lost is over.
    pub(super) fn snap_on_press(&mut self) {
        if self.snap_gestures.is_idle() {
            return;
        }
        let Some(doc) = self.doc.clone() else { return };
        let now = doc.borrow().animation_now_ms();
        for b in &mut self.snap_gestures.busy {
            if b.wait == Wait::Finger {
                b.wait = Wait::At(now);
            }
        }
    }

    /// Whether `wait` on `node` still holds it: its glide runs, its scrollbar
    /// is held, its drag's auto-scroll goes on.
    fn snap_held(&self, d: &RinchDocument, node: u64, wait: Wait) -> bool {
        match wait {
            Wait::Glide { .. } => {
                self.smooth_wheel.running.iter().any(|a| a.node == node)
                    && [WheelAxis::Vertical, WheelAxis::Horizontal]
                        .iter()
                        .any(|&axis| self.smooth_wheel.heading_to(d, node, axis).is_some())
            }
            Wait::Scrollbar => self
                .scrollbar_drag
                .as_ref()
                .is_some_and(|s| s.node_id == node),
            Wait::AutoScroll => self.drag_auto_scroll_at.is_some(),
            Wait::Finger => true,
            Wait::At(_) | Wait::Momentum(_) => false,
        }
    }

    /// When a wait is next over, on rinch's clock, for the shell's timed wake
    /// (`animation_deadline`).
    pub(super) fn snap_deadline(&self) -> Option<rinch_core::timer::Instant> {
        if self.snap_gestures.is_idle() {
            return None;
        }
        let d = self.doc.as_ref()?.borrow();
        let now_ms = d.animation_now_ms();
        let due = self
            .snap_gestures
            .due_ms(now_ms, |node, wait| self.snap_held(&d, node, wait))?;
        let wait_ms = (due - now_ms).max(0.0);
        Some(rinch_core::timer::now() + std::time::Duration::from_secs_f64(wait_ms / 1000.0))
    }

    /// Settle every busy container whose wait is over, from the frame clock
    /// before the glides move: an End choice from where it is, glided to on
    /// the wheel's curve (in one frame with smooth scrolling off, as the
    /// glides then land), or, when it is where it should be, rest there.
    pub(super) fn tick_snap_settles(
        &mut self,
        doc: &std::rc::Rc<std::cell::RefCell<RinchDocument>>,
    ) {
        if self.snap_gestures.is_idle() {
            return;
        }
        let mut d = doc.borrow_mut();
        let now = d.animation_now_ms();
        let busy = std::mem::take(&mut self.snap_gestures.busy);
        let mut kept = Vec::with_capacity(busy.len());
        for b in busy {
            if d.tree.get(b.node).is_none() {
                continue;
            }
            let settle = match b.wait {
                Wait::At(t) | Wait::Momentum(t) if now < t => None,
                Wait::Glide { settle } => (!self.snap_held(&d, b.node, b.wait)).then_some(settle),
                w if self.snap_held(&d, b.node, w) => None,
                _ => Some(true),
            };
            let Some(settle) = settle else {
                kept.push(b);
                continue;
            };
            if settle && self.snap_settle_glide(&d, b.node, now) {
                kept.push(Busy {
                    node: b.node,
                    wait: Wait::Glide { settle: true },
                });
                continue;
            }
            d.snap_gesture_ended(b.node);
            self.snap_gestures.forget_lines(b.node);
        }
        kept.append(&mut self.snap_gestures.busy);
        self.snap_gestures.busy = kept;
    }

    /// Start the glide to `node`'s End choice from where it is; whether one
    /// started (`false`: it is there already, or nothing is in reach).
    fn snap_settle_glide(&mut self, d: &RinchDocument, node: u64, now: f64) -> bool {
        let Some(n) = d.tree.get(node) else {
            return false;
        };
        let current = n.scroll_offset;
        let Some(target) = d.snap_choose(node, current, current, SnapStrategy::End, (true, true))
        else {
            return false;
        };
        // Closer than a device pixel is there: `mark_scrolled` keeps the
        // offset on the device grid, so a glide could come no closer.
        let scale = d.tree.device_scale;
        let near = if scale.is_finite() && scale > 0.0 {
            (1.0 / scale).max(0.5)
        } else {
            0.5
        };
        let mut started = false;
        for (axis, from, to) in [
            (WheelAxis::Horizontal, current.0, target.0),
            (WheelAxis::Vertical, current.1, target.1),
        ] {
            if (to - from).abs() >= near {
                // Under a `lock_scroll` that keeps gestures off `node`, a
                // wheel glide is dropped on its first frame (and would be
                // started again every frame): the settle goes on as the
                // container's own scroll, as a programmatic one does.
                let kind = if d.tree.scroll_locked_out(node) {
                    CurveKind::Programmatic
                } else {
                    CurveKind::Wheel
                };
                self.smooth_wheel.animate_to(d, node, axis, to, kind, now);
                started |= self.smooth_wheel.heading_to(d, node, axis).is_some();
            }
        }
        started
    }
}
