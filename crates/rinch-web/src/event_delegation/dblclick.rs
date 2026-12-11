//! `ondblclick` (issue #3341): the browser's own `dblclick`, delegated to the
//! nearest live `data-ondblclick`.
//!
//! The browser counts the clicks (with the platform's double-click time and
//! distance) and fires `dblclick` after the second `click`, at that click's
//! target: the nearest element holding both the pressed and the released
//! element. So nothing here counts or times anything. The handler runs with
//! the click context of the event, like `data-onmousedown`'s.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

use super::{deep_target, dispatch_mouse_attr};

/// Listen for `dblclick` on `browser_doc`, for the whole page.
pub(super) fn install(browser_doc: &web_sys::Document) {
    let closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // This root's code (#2811): see `crate::mark_event_root`.
        let _root = crate::mark_event_root(&event);
        // Registered by hand, so the parameter is a plain `Event` (issue
        // #811): a page script's `Event("dblclick")` has no position to read.
        let Some(mouse) = event.dyn_ref::<web_sys::MouseEvent>() else {
            return;
        };
        if let Some(el) = deep_target(&event) {
            dispatch_mouse_attr(&el, "data-ondblclick", mouse);
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback("dblclick", closure.as_ref().unchecked_ref())
        .unwrap();
    closure.forget();
}
