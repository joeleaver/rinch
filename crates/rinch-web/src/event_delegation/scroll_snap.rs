//! `onscrollsnapchange` / `onscrollsnapchanging` (#3694): the browser snaps
//! and fires `scrollsnapchange` / `scrollsnapchanging` itself
//! (css-scroll-snap-2), so this only hands each to the handler on the snap
//! container, with the `SnapEvent`'s targets as rinch node ids.
//!
//! Neither event bubbles at an element, so they are caught in the capture
//! phase, as `scroll` is. The viewport's fire at the `document` (and bubble
//! to `window`); rinch's page scroller is `<body>`, as on the desktop, so a
//! handler there hears them.

use rinch_core::dom::NodeId;
use rinch_core::events::{self, EventHandlerId, SnapEvent};
use wasm_bindgen::{JsCast, JsValue};

use crate::editor_input::add_capture;

/// Listen for both events on `doc`.
pub(super) fn install(doc: &web_sys::Document) {
    for (name, attribute) in [
        ("scrollsnapchange", "data-onscrollsnapchange"),
        ("scrollsnapchanging", "data-onscrollsnapchanging"),
    ] {
        add_capture(doc, name, move |event: web_sys::Event| {
            let _root = crate::mark_event_root(&event);
            let Some(container) = container(&event) else {
                return;
            };
            let Some(id) = container
                .get_attribute(attribute)
                .and_then(|s| s.parse::<usize>().ok())
            else {
                return;
            };
            let snap = SnapEvent::new(
                target(&event, "snapTargetBlock"),
                target(&event, "snapTargetInline"),
            );
            events::dispatch_snap_event(EventHandlerId(id), snap);
        });
    }
}

/// The snap container an event fired at: its target element, or `<body>`
/// for the viewport's (fired at the `document`).
fn container(event: &web_sys::Event) -> Option<web_sys::Element> {
    let target = event.target()?;
    if let Some(el) = target.dyn_ref::<web_sys::Element>() {
        return Some(el.clone());
    }
    target
        .dyn_into::<web_sys::Document>()
        .ok()
        .and_then(|d| d.body())
        .map(Into::into)
}

/// The rinch node of the event's `field` (`snapTargetBlock` or
/// `snapTargetInline`): the element it names, or the nearest one around it
/// that rinch created (an area written as raw HTML). `None` when it names
/// none. web-sys has no `SnapEvent`, so the field is read by name.
fn target(event: &web_sys::Event, field: &str) -> Option<NodeId> {
    let value = js_sys::Reflect::get(event, &JsValue::from_str(field)).ok()?;
    let mut node = value.dyn_into::<web_sys::Node>().ok();
    while let Some(n) = node {
        if let Some(id) = crate::web_document::get_nid(&n) {
            return Some(id);
        }
        node = n.parent_node();
    }
    None
}
