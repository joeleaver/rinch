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
/// How long a finger gesture or a momentum coast may go without an event
/// before its lost end is assumed (#3658): Chromium's
/// `kDefaultMouseWheelLatchingTransaction`, the longest it waits for any
/// wheel gesture's end. Fingers resting longer than this mid-gesture are
/// snapped under; their next movement stops the settle and goes on.
pub(crate) const LOST_END_MS: f64 = 500.0;

/// What a busy container waits for before it rests.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Wait {
    /// The glide running on it. `settle`: then make an End choice from where
    /// the glide left it (a settle's own glide, a fling's, a smooth
    /// programmatic scroll); otherwise the glide went to its gesture's own
    /// choice (a notch, a key), the offsets in `to` (`[x, y]`, `None` on an
    /// axis it does not move), and it settles only if it was stopped short
    /// of them (#3658).
    Glide { settle: bool, to: [Option<f64>; 2] },
    /// The gesture is over at this document-clock time: settle then.
    At(f64),
    /// Fingers are on the touchpad; their end is assumed lost at this time.
    Finger(f64),
    /// A momentum coast runs; its end is assumed lost at this time.
    Momentum(f64),
    /// The scrollbar is held.
    Scrollbar,
    /// A drag's auto-scroll is moving it.
    AutoScroll,
}

impl Wait {
    /// A glide that settles once it ends.
    pub(crate) const SETTLE: Wait = Wait::Glide {
        settle: true,
        to: [None, None],
    };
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
    /// When the fingers last moved, while they are on the touchpad: a finger
    /// `Moved` with none (or a stale one) begins a gesture as a `Started`
    /// does.
    fingers_at: Option<f64>,
    /// The momentum coasts being read for a fling (`scroll_snap_fling`).
    pub(super) flings: Vec<super::scroll_snap_fling::Fling>,
}

impl SnapGestures {
    /// Whether nothing is waiting: the per-frame cost when nothing snaps.
    pub(crate) fn is_idle(&self) -> bool {
        self.busy.is_empty()
    }

    /// The source the next pixel wheel has, taken: it is the next wheel's
    /// only, whatever that wheel does.
    pub(crate) fn take_next_wheel(&mut self) -> Option<ScrollGestureSource> {
        self.next_wheel.take()
    }

    pub(super) fn set(&mut self, node: u64, wait: Wait) {
        match self.busy.iter_mut().find(|b| b.node == node) {
            Some(b) => b.wait = wait,
            None => self.busy.push(Busy { node, wait }),
        }
    }

    pub(super) fn wait_of(&self, node: u64) -> Option<Wait> {
        self.busy.iter().find(|b| b.node == node).map(|b| b.wait)
    }

    pub(super) fn forget_lines(&mut self, node: u64) {
        self.lines.retain(|(n, _)| *n != node);
    }

    /// When the earliest wait is over, on the document clock, for a timed
    /// wake: `now_ms` for one that is over already. A glide keeps the clock
    /// turning itself.
    /// Every finger wait settles at `at` instead.
    fn end_finger_waits(&mut self, at: f64) {
        for b in &mut self.busy {
            if let Wait::Finger(_) = b.wait {
                b.wait = Wait::At(at);
            }
        }
    }

    fn due_ms(&self, now_ms: f64, held: impl Fn(u64, Wait) -> bool) -> Option<f64> {
        self.busy
            .iter()
            .filter_map(|b| match b.wait {
                Wait::At(t) | Wait::Momentum(t) | Wait::Finger(t) => Some(t),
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
pub(super) fn precise(d: &RinchDocument, node: u64, axis: WheelAxis) -> f64 {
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
            // A diagonal's other axis may be gliding to its own choice.
            let mut to = match self.snap_gestures.wait_of(node) {
                Some(Wait::Glide { settle: false, to }) => to,
                _ => [None, None],
            };
            to[usize::from(vertical(axis))] = Some(target);
            self.snap_gestures
                .set(node, Wait::Glide { settle: false, to });
            Self::snap_note_heading(d, node, to);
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
    /// `source`, the one the `ScrollGesture` before it named, if any. A wheel
    /// with no gesture also makes up for a finger whose end was lost.
    pub(super) fn snap_pixel_wheel(
        &mut self,
        d: &mut RinchDocument,
        source: Option<ScrollGestureSource>,
        node: Option<u64>,
    ) {
        if source.is_none() {
            self.snap_gestures.fingers_at = None;
        }
        if self.snap_gestures.is_idle() && node.is_none() {
            return;
        }
        let now = d.animation_now_ms();
        if source.is_none() {
            self.snap_gestures.end_finger_waits(now + WHEEL_SETTLE_MS);
        }
        let Some(node) = node else { return };
        // Headed for the snap its end would make from here (#3694).
        d.snap_track(node);
        let wait = match source {
            Some(ScrollGestureSource::Finger) => Wait::Finger(now + LOST_END_MS),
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
        use ScrollGesturePhase::{Ended, Moved, Started};
        use ScrollGestureSource::{Finger, Momentum};
        self.snap_gestures.next_wheel = Some(source);
        let Some(doc) = self.doc.clone() else { return };
        let now = doc.borrow().animation_now_ms();
        let snap = &mut self.snap_gestures;
        // The fingers touching: a `Started`, or a `Moved` with no live
        // gesture before it (Wayland's finger scroll after a mouse wheel's
        // events, or fingers moving again after their lost end was assumed).
        let touch = source == Finger
            && match phase {
                Started => true,
                Moved => snap.fingers_at.is_none_or(|t| now - t >= LOST_END_MS),
                Ended => false,
            };
        if source == Finger {
            snap.fingers_at = (phase != Ended).then_some(now);
        }
        // A new gesture, or a coast's end, closes the coasts read for a fling.
        if touch || (source == Momentum && phase != Moved) {
            snap.flings.clear();
        }
        if snap.is_idle() {
            return;
        }
        let smooth = &mut self.smooth_wheel;
        for b in &mut snap.busy {
            b.wait = match (source, phase, b.wait) {
                // Fingers touching stop a settle (or a fling's glide),
                // gliding or due.
                (Finger, _, Wait::At(_) | Wait::Momentum(_) | Wait::Glide { settle: true, .. })
                    if touch =>
                {
                    smooth.running.retain(|a| a.node != b.node);
                    Wait::Finger(now + LOST_END_MS)
                }
                (Finger, Started | Moved, Wait::Finger(_)) => Wait::Finger(now + LOST_END_MS),
                (Finger, Ended, Wait::Finger(_)) => Wait::At(now + MOMENTUM_GRACE_MS),
                // A coast after the lift: wait for its end instead.
                (Momentum, Started, Wait::At(_)) => Wait::Momentum(now + LOST_END_MS),
                (Momentum, Moved, Wait::Momentum(_)) => Wait::Momentum(now + LOST_END_MS),
                (Momentum, Ended, Wait::Momentum(_)) => Wait::At(now),
                (_, _, wait) => wait,
            };
        }
    }

    /// A press: a finger gesture whose end was lost is over.
    pub(super) fn snap_on_press(&mut self) {
        self.snap_fingers_gone(0.0);
    }

    /// The pointer left the window, or the window lost the focus: a finger
    /// gesture's end may never come (Wayland sends a leaving pointer's axis
    /// events to no one), so it is taken to end now, with the grace a coast
    /// still has to start (#3658).
    pub(super) fn snap_on_pointer_gone(&mut self) {
        self.snap_fingers_gone(MOMENTUM_GRACE_MS);
    }

    /// Fingers are taken off the touchpad: their waits settle `after_ms` from
    /// now.
    fn snap_fingers_gone(&mut self, after_ms: f64) {
        self.snap_gestures.fingers_at = None;
        if self.snap_gestures.is_idle() {
            return;
        }
        let Some(doc) = self.doc.clone() else { return };
        let now = doc.borrow().animation_now_ms();
        self.snap_gestures.end_finger_waits(now + after_ms);
    }

    /// The shell had a wheel event with no `PlatformEvent` to send for it
    /// (a delta kind rinch does not read), or dropped the wheel it sent (a
    /// file dialog of the window's is open): the source its `ScrollGesture`
    /// named belongs to no wheel, and must not be read as a later one's.
    /// Desktop only: the shell's wheel conversion and its dialogs ask it.
    #[cfg(feature = "windowing")]
    pub(crate) fn scroll_gesture_had_no_wheel(&mut self) {
        self.snap_gestures.next_wheel = None;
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
            Wait::At(_) | Wait::Momentum(_) | Wait::Finger(_) => false,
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
                Wait::At(t) | Wait::Momentum(t) | Wait::Finger(t) if now < t => None,
                Wait::Glide { settle, to } => (!self.snap_held(&d, b.node, b.wait))
                    .then(|| settle || !snap_reached(&d, b.node, to)),
                w if self.snap_held(&d, b.node, w) => None,
                Wait::Finger(_) => {
                    // The fingers' end is taken as lost: their next movement
                    // begins a new gesture.
                    self.snap_gestures.fingers_at = None;
                    Some(true)
                }
                _ => Some(true),
            };
            let Some(settle) = settle else {
                kept.push(b);
                continue;
            };
            if settle && self.snap_settle_glide(&mut d, b.node, now) {
                kept.push(Busy {
                    node: b.node,
                    wait: Wait::SETTLE,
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
    fn snap_settle_glide(&mut self, d: &mut RinchDocument, node: u64, now: f64) -> bool {
        let Some(n) = d.tree.get(node) else {
            return false;
        };
        let current = n.scroll_offset;
        let Some(target) = d.snap_choose(node, current, current, SnapStrategy::End, (true, true))
        else {
            return false;
        };
        let near = near_px(d);
        let mut started = false;
        for (axis, from, to) in [
            (WheelAxis::Horizontal, current.0, target.0),
            (WheelAxis::Vertical, current.1, target.1),
        ] {
            if (to - from).abs() >= near {
                // On the wheel's curve and switch. It is the container's own
                // snapping, so a `lock_scroll` that keeps gestures off `node`
                // does not stop it (`WheelAnimation::settle`); a wheel glide
                // would be dropped on its first frame there, and started
                // again every frame.
                self.smooth_wheel
                    .animate_to(d, node, axis, to, CurveKind::Wheel, now);
                self.smooth_wheel.mark_settle(node, axis);
                started |= self.smooth_wheel.heading_to(d, node, axis).is_some();
            }
        }
        if started {
            Self::snap_note_heading(d, node, [Some(target.0), Some(target.1)]);
        }
        started
    }
}

/// How close to a position is at it: under a device pixel, as
/// `mark_scrolled` keeps the offset on the device grid and a glide could come
/// no closer.
pub(super) fn near_px(d: &RinchDocument) -> f64 {
    let scale = d.tree.device_scale;
    if scale.is_finite() && scale > 0.0 {
        (1.0 / scale).max(0.5)
    } else {
        0.5
    }
}

/// Whether `node` is at the offsets `to` (`[x, y]`) a notch's or key's glide
/// went for: one stopped short of them (another scroller's write, a lock)
/// still owes a settle (#3658).
fn snap_reached(d: &RinchDocument, node: u64, to: [Option<f64>; 2]) -> bool {
    let near = near_px(d);
    [WheelAxis::Horizontal, WheelAxis::Vertical]
        .into_iter()
        .zip(to)
        .all(|(axis, to)| to.is_none_or(|t| (precise(d, node, axis) - t).abs() < near))
}
