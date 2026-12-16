//! The scroll snap events (css-scroll-snap-2 §3, #3694): `scrollsnapchanging`
//! when the areas a scroll is headed for change, `scrollsnapchange` when a
//! scroll comes to rest on areas other than the ones it last reported.
//! The rules are Chrome's, measured (`docs/design/scroll-snap.md` §5):
//!
//! - A snap that rests (a programmatic write, a gesture's end, a re-snap
//!   after layout) names its areas: `scrollsnapchanging` first if they are not
//!   what the container was headed for, then `scrollsnapchange` if they are
//!   not what it reported last. A scroll that ends where it started fires
//!   neither.
//! - A container's first snap fires `scrollsnapchange` alone, from no
//!   targets; `scroll-snap-type: none` on a scroll container fires one naming
//!   none. A container that stops being one by losing its box or its
//!   overflow fires nothing, and starts afresh when it comes back.
//! - A scroll's heading is noted as it starts, where its target is chosen up
//!   front ([`RinchDocument::snap_heading_to`]), and as a pixel gesture moves,
//!   from where it is ([`RinchDocument::snap_track`]). Both look only for a
//!   container with an `onscrollsnapchanging` handler: they walk its areas,
//!   which the rest of snapping does once per gesture.
//!
//! The events wait in `ScrollState::snap_events` until the app drains them
//! ([`RinchDocument::drain_snap_events`]), in the order they happened.

use super::SnapStrategy;
use crate::RinchDocument;
use crate::computed_style::DisplayValue;
use crate::node::{NodeTree, RawNodeId, SnapEventKind, SnapEventRecord, SnapRecord};

/// The attribute an `onscrollsnapchanging` handler is written to.
const CHANGING_ATTRIBUTE: &str = "data-onscrollsnapchanging";
/// The attribute an `onscrollsnapchange` handler is written to.
const CHANGE_ATTRIBUTE: &str = "data-onscrollsnapchange";

/// Which of the two events a container has handlers for, `(changing,
/// change)`: an event is queued only for a handler, so a document with snap
/// containers and no handlers queues nothing and owes no work for it.
#[derive(Clone, Copy)]
pub(crate) struct Hears {
    changing: bool,
    change: bool,
}

impl NodeTree {
    fn queue_snap_event(
        &mut self,
        node: RawNodeId,
        kind: SnapEventKind,
        areas: [Option<RawNodeId>; 2],
    ) {
        self.scroll
            .snap_events
            .push(SnapEventRecord { node, kind, areas });
    }

    /// `node`'s scroll is now headed for `areas` on the axes in `axes`
    /// (`(x, y)`; the others keep their heading): `scrollsnapchanging` if
    /// that changed what it was headed for.
    pub(crate) fn note_snap_heading(
        &mut self,
        node: RawNodeId,
        areas: [Option<RawNodeId>; 2],
        axes: (bool, bool),
    ) {
        let Some(r) = self.snap_record(node) else {
            return;
        };
        if r.fresh {
            return;
        }
        let mut heading = r.heading;
        if axes.0 {
            heading[0] = areas[0];
        }
        if axes.1 {
            heading[1] = areas[1];
        }
        if heading == r.heading {
            return;
        }
        r.heading = heading;
        self.queue_snap_event(node, SnapEventKind::Changing, heading);
    }

    /// `node` came to rest on `areas`: [`rest`] on its record.
    pub(crate) fn note_snap_rest(&mut self, node: RawNodeId, areas: [Option<RawNodeId>; 2]) {
        let hears = self.snap_hears(node);
        let scroll = &mut self.scroll;
        if let Some(r) = scroll.snap.iter_mut().find(|r| r.node == node) {
            rest(r, areas, hears, &mut scroll.snap_events);
        }
    }

    /// `node` stopped being a snap container. Only `scroll-snap-type: none`
    /// on a box that still scrolls tells it: it reports no targets, if it had
    /// reported any. Losing the box or the overflow reports nothing (Chrome).
    pub(crate) fn note_snap_stopped(&mut self, node: RawNodeId, reported: [Option<RawNodeId>; 2]) {
        let Some(n) = self.get(node) else { return };
        let still_scrolls =
            n.computed_style.display != DisplayValue::None && (n.scrolls_x() || n.scrolls_y());
        if still_scrolls
            && n.computed_style.scroll_snap_type.is_none()
            && reported != [None, None]
            && self.snap_hears(node).change
        {
            self.queue_snap_event(node, SnapEventKind::Change, [None, None]);
        }
    }

    /// Which snap event handlers `node` has.
    pub(crate) fn snap_hears(&self, node: RawNodeId) -> Hears {
        let attributes = self.get(node).map(|n| n.attributes());
        let has = |a| attributes.is_some_and(|m| m.get(a).is_some());
        Hears {
            changing: has(CHANGING_ATTRIBUTE),
            change: has(CHANGE_ATTRIBUTE),
        }
    }

    /// Whether `node` has an `onscrollsnapchanging` handler: the heading is
    /// worked out only for one that does. Nothing but a look at the (empty)
    /// snap list for a document with no snap container.
    fn hears_snap_changing(&self, node: RawNodeId) -> bool {
        self.scroll.snap.iter().any(|r| r.node == node)
            && self
                .get(node)
                .is_some_and(|n| n.attributes().get(CHANGING_ATTRIBUTE).is_some())
    }
}

/// `record`'s container came to rest on `areas`: its heading becomes them
/// (`scrollsnapchanging` first if it was headed elsewhere), and
/// `scrollsnapchange` is queued in `events` if they are not what it last
/// reported. A fresh container's first rest queues `scrollsnapchange` alone.
/// The record follows either way; an event is queued only if `hears` it.
pub(crate) fn rest(
    record: &mut SnapRecord,
    areas: [Option<RawNodeId>; 2],
    hears: Hears,
    events: &mut Vec<SnapEventRecord>,
) {
    let node = record.node;
    if record.fresh {
        record.fresh = false;
    } else if record.heading != areas && hears.changing {
        events.push(SnapEventRecord {
            node,
            kind: SnapEventKind::Changing,
            areas,
        });
    }
    record.heading = areas;
    if record.reported != areas {
        record.reported = areas;
        if !hears.change {
            return;
        }
        events.push(SnapEventRecord {
            node,
            kind: SnapEventKind::Change,
            areas,
        });
    }
}

impl RinchDocument {
    /// A scroll of snap container `node` whose target was chosen up front (a
    /// wheel notch, a key, a fling, a settle, a smooth scroll) is headed for
    /// `target` (`(x, y)`) on the axes in `axes`: note the areas it will rest
    /// on there (the End snap from `target`, which is the target's own area
    /// when it is a snap position), for `onscrollsnapchanging`. The other
    /// axis keeps its heading.
    pub fn snap_heading_to(&mut self, node: RawNodeId, target: (f64, f64), axes: (bool, bool)) {
        if !self.tree.hears_snap_changing(node) {
            return;
        }
        let Some(geometry) = self.snap_geometry(node) else {
            return;
        };
        let c = geometry.choose(target, target, SnapStrategy::End, (true, true));
        self.tree.note_snap_heading(node, c.areas, axes);
    }

    /// A gesture that moves the offset itself (a pixel wheel, the scrollbar,
    /// a drag's auto-scroll, paging) moved snap container `node`: it is headed
    /// for the snap its end would make from here, which Chrome names in
    /// `scrollsnapchanging` as the gesture goes.
    pub fn snap_track(&mut self, node: RawNodeId) {
        if !self.tree.hears_snap_changing(node) {
            return;
        }
        let Some(current) = self.tree.get(node).map(|n| n.scroll_offset) else {
            return;
        };
        let Some(geometry) = self.snap_geometry(node) else {
            return;
        };
        let c = geometry.choose(current, current, SnapStrategy::End, (true, true));
        self.tree.note_snap_heading(node, c.areas, (true, true));
    }

    /// The scroll snap events owed since the last call, in the order they
    /// happened. Empty, and free, in a document with no snap container.
    pub fn drain_snap_events(&mut self) -> Vec<SnapEventRecord> {
        if self.tree.scroll.snap_events.is_empty() {
            return Vec::new();
        }
        std::mem::take(&mut self.tree.scroll.snap_events)
    }
}
