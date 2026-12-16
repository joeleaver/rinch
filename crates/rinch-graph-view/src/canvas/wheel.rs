//! The canvas's wheel: panning, zooming, and leaving a wheel to a scroller or
//! an opted-out element inside a node body.

use std::cell::Cell;

use rinch_core::dom::{NodeHandle, data_attr_is_on};
use rinch_core::{WheelEvent, untracked};
use web_time::{Duration, Instant};

use super::canvas_point;
use crate::geometry::Viewport;
use crate::view::GraphView;

/// The attribute that takes an element of a node body, and everything inside
/// it, out of the canvas's wheel: a wheel or pinch over it neither pans nor
/// zooms the canvas and goes on as if the canvas were not there (the element
/// or a scroller around it scrolls; with nothing to scroll, the page may).
/// Present means on, unless its value is `false` (rinch's rule for its own
/// `data-` flags, [`rinch_core::dom::data_attr_is_on`]). React Flow's
/// `nowheel` class is the same idea.
pub const NO_WHEEL_ATTR: &str = "data-graph-nowheel";

/// How long after a wheel that went to a scroller inside a node the next one
/// still belongs to the same gesture. Measured from the last wheel of the
/// gesture, so a trackpad's momentum tail stays in it however long it runs.
/// Chrome's latching window for a wheel without phase information is the
/// same 500 ms.
const WHEEL_GESTURE_GAP: Duration = Duration::from_millis(500);

thread_local! {
    /// The test clock: `(epoch, ms since it)` while a test has set one.
    static WHEEL_CLOCK: Cell<Option<(Instant, u64)>> = const { Cell::new(None) };
}

/// The canvas wheel's clock: rinch's clock ([`rinch_core::timer::now`],
/// virtual under the test harness; #2842), or the test clock.
pub(super) fn wheel_now() -> Instant {
    match WHEEL_CLOCK.with(Cell::get) {
        Some((epoch, ms)) => epoch + Duration::from_millis(ms),
        None => rinch_core::timer::now(),
    }
}

/// Test-only: stop the canvas wheel's gesture clock at `ms` milliseconds
/// past a fixed epoch (the first call's instant), so a test says exactly how
/// far apart two wheels are; `None` goes back to rinch's clock. Per thread.
#[doc(hidden)]
pub fn __set_wheel_clock(ms: Option<u64>) {
    WHEEL_CLOCK.with(|c| {
        let epoch = c.get().map_or_else(Instant::now, |(e, _)| e);
        c.set(ms.map(|ms| (epoch, ms)));
    });
}

/// Who the current wheel gesture belongs to.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Latch {
    /// A scroller inside a node took it.
    Content,
    /// The canvas panned with it.
    Pan,
}

/// The canvas's wheel, with what it remembers between wheels: who the
/// current gesture belongs to, and when its last wheel came.
pub(super) struct WheelGesture {
    /// The canvas element, the end of the walk up from the wheel's target.
    /// `None` (the unit tests' unmounted view) asks nothing of the content.
    root: Option<NodeHandle>,
    latched: Cell<Option<(Latch, Instant)>>,
}

impl WheelGesture {
    pub(super) fn new(root: Option<NodeHandle>) -> Self {
        Self {
            root,
            latched: Cell::new(None),
        }
    }

    /// A wheel over the canvas at `now`; answers whether the canvas took it.
    ///
    /// A gesture is a run of wheels each within [`WHEEL_GESTURE_GAP`] of the
    /// last. It belongs to whoever took its first wheel, as a browser latches
    /// a scroll gesture to its scroller:
    ///
    /// - **Panning.** A gesture the canvas pans with keeps panning, over node
    ///   bodies, scrollers and `data-graph-nowheel` elements alike: panning
    ///   slides the nodes under a still pointer, and the first list to arrive
    ///   there must not take the trackpad over.
    /// - **Content.** A gesture a scroller inside a node took stays there:
    ///   while a scroller on the path can move, the canvas declines; once none
    ///   can (the list reached its end), the rest of the gesture is consumed
    ///   and moves nothing. A new wheel pans.
    ///
    /// A first wheel (no gesture):
    ///
    /// - over an element marked [`NO_WHEEL_ATTR`] (or inside one): declined,
    ///   whatever the modifiers;
    /// - Ctrl/Cmd+wheel and a trackpad pinch (which arrives as a Ctrl wheel):
    ///   zoom around the pointer, even over a scroller (a zoom starts no
    ///   gesture);
    /// - any other wheel, in the deltas the default scroll would use
    ///   ([`WheelEvent::scroll_deltas`], Shift turning it sideways off
    ///   macOS): declined when a scroll container between the target and the
    ///   canvas can still move that way, so it scrolls (scroll chaining, as a
    ///   browser does it); otherwise the canvas pans.
    ///
    /// Every wheel the canvas takes is consumed, so the page around it neither
    /// scrolls nor zooms.
    pub(super) fn wheel<N: Clone, P: Clone, E: Clone>(
        &self,
        view: &GraphView<N, P, E>,
        w: &WheelEvent,
        now: Instant,
    ) -> bool {
        let zoom = w.modifiers.ctrl || w.modifiers.meta;
        let (dx, dy) = w.scroll_deltas();
        let latch = self
            .latched
            .get()
            .filter(|&(_, last)| now.saturating_duration_since(last) < WHEEL_GESTURE_GAP)
            .map(|(latch, _)| latch);
        if latch == Some(Latch::Pan) && !zoom {
            self.latched.set(Some((Latch::Pan, now)));
            self.pan(view, dx, dy);
            return true;
        }
        let inside = self.content_under(w, (!zoom).then_some((dx, dy)));
        if inside.no_wheel {
            return false;
        }
        if zoom {
            view.zoom_around(w.zoom_factor(), canvas_point(view, w.x, w.y));
            return true;
        }
        if inside.scrolls {
            self.latched.set(Some((Latch::Content, now)));
            return false;
        }
        if latch == Some(Latch::Content) {
            // The rest of a gesture whose scroller reached its end.
            self.latched.set(Some((Latch::Content, now)));
            return true;
        }
        self.latched.set(Some((Latch::Pan, now)));
        self.pan(view, dx, dy);
        true
    }

    fn pan<N: Clone, P: Clone, E: Clone>(&self, view: &GraphView<N, P, E>, dx: f32, dy: f32) {
        let vp = untracked(|| view.viewport());
        // A positive delta scrolls down / right: the content moves up / left.
        view.set_viewport(Viewport {
            x: vp.x - dx,
            y: vp.y - dy,
            zoom: vp.zoom,
        });
    }

    /// What the elements from the wheel's target up to (not including) the
    /// canvas say: whether one opts out ([`NO_WHEEL_ATTR`]) and whether one is
    /// a scroller that can still move by `scroll` (not asked without one). A
    /// target that is not
    /// inside the canvas says nothing.
    fn content_under(&self, w: &WheelEvent, scroll: Option<(f32, f32)>) -> ContentUnder {
        let (Some(root), Some(target)) = (self.root.as_ref(), w.target) else {
            return ContentUnder::default();
        };
        let mut found = ContentUnder::default();
        let mut cur = Some(root.handle_for(target));
        while let Some(el) = cur {
            if el.node_id() == root.node_id() {
                return found;
            }
            if el
                .get_attribute(NO_WHEEL_ATTR)
                .is_some_and(|v| data_attr_is_on(&v))
            {
                found.no_wheel = true;
                return found;
            }
            if !found.scrolls
                && scroll.is_some_and(|(dx, dy)| el.can_scroll_toward(f64::from(dx), f64::from(dy)))
            {
                found.scrolls = true;
            }
            cur = el.parent_node();
        }
        ContentUnder::default()
    }
}

#[derive(Default)]
struct ContentUnder {
    no_wheel: bool,
    scrolls: bool,
}

#[cfg(test)]
#[path = "wheel_tests.rs"]
mod wheel_tests;
