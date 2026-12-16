//! Firing the scroll snap events (#3694): `rinch-dom` queues them as snaps
//! rest and gestures head somewhere new (`rinch_dom::scroll_snap`, its
//! `events.rs`); this module hands each to its container's
//! `onscrollsnapchanging` / `onscrollsnapchange`, and notes where a gesture
//! is headed for the first.

use super::RinchApp;
use rinch_core::dom::NodeId;
use rinch_core::events::{EventHandlerId, SnapEvent, dispatch_snap_event};
use rinch_dom::{RinchDocument, SnapEventKind, SnapEventRecord};

/// A snap event resolved to its handler: fired once no borrow is held.
pub(super) type SnapFire = (usize, SnapEvent);

impl RinchApp {
    /// The handlers of `events`, split into the `onscrollsnapchanging`s and
    /// the `onscrollsnapchange`s, each in the order they happened. An event
    /// whose container has no handler for it is dropped here.
    pub(super) fn snap_event_handlers(
        d: &RinchDocument,
        events: Vec<SnapEventRecord>,
    ) -> (Vec<SnapFire>, Vec<SnapFire>) {
        let (mut changing, mut change) = (Vec::new(), Vec::new());
        for e in events {
            let (attribute, out) = match e.kind {
                SnapEventKind::Changing => ("data-onscrollsnapchanging", &mut changing),
                SnapEventKind::Change => ("data-onscrollsnapchange", &mut change),
            };
            let Some(handler) = d
                .tree
                .get(e.node)
                .and_then(|n| n.attributes().get(attribute))
                .and_then(|s| s.parse::<usize>().ok())
            else {
                continue;
            };
            // `[x, y]` is inline, block in rinch's only writing mode.
            let event = SnapEvent::new(e.areas[1].map(NodeId), e.areas[0].map(NodeId));
            out.push((handler, event));
        }
        (changing, change)
    }

    /// Run each handler in `fire`, in order.
    pub(super) fn fire_snap_events(fire: Vec<SnapFire>) {
        for (handler, event) in fire {
            dispatch_snap_event(EventHandlerId(handler), event);
        }
    }

    /// A gesture's own choice sends snap container `node` gliding to `to`
    /// (`[x, y]`, `None` on an axis it does not move, which stays where it
    /// is): note where it is headed, for `onscrollsnapchanging`.
    pub(super) fn snap_note_heading(d: &mut RinchDocument, node: u64, to: [Option<f64>; 2]) {
        let Some(offset) = d.tree.get(node).map(|n| n.scroll_offset) else {
            return;
        };
        let target = (to[0].unwrap_or(offset.0), to[1].unwrap_or(offset.1));
        d.snap_heading_to(node, target, (to[0].is_some(), to[1].is_some()));
    }
}
