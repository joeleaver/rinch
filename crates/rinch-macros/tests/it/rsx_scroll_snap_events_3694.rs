//! `onscrollsnapchange` / `onscrollsnapchanging` in rsx (#3694): each takes
//! an `Fn(SnapEvent)`, written to its own `data-` attribute, and the
//! dispatch hands the handler the event's targets.

use crate::support::task_owner::mount;
use rinch::prelude::*;
use rinch_core::dom::NodeId;
use rinch_core::events::{EventHandlerId, SnapEvent, dispatch_snap_event};
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn both_snap_handlers_get_the_event_they_are_dispatched() {
    let heard: Rc<RefCell<Vec<(&str, SnapEvent)>>> = Rc::default();
    let (a, b) = (heard.clone(), heard.clone());
    let mounted = mount(move |__scope| {
        rsx! {
            div {
                onscrollsnapchange: move |e: SnapEvent| a.borrow_mut().push(("change", e)),
                onscrollsnapchanging: move |e: SnapEvent| b.borrow_mut().push(("changing", e)),
            }
        }
    });
    let event = SnapEvent::new(Some(NodeId(7)), None);
    for (attribute, kind) in [
        ("data-onscrollsnapchange", "change"),
        ("data-onscrollsnapchanging", "changing"),
    ] {
        let id = mounted
            .root
            .get_attribute(attribute)
            .unwrap_or_else(|| panic!("no {attribute}"));
        dispatch_snap_event(EventHandlerId(id.parse().unwrap()), event);
        assert_eq!(heard.borrow_mut().pop(), Some((kind, event)), "{attribute}");
    }
}
