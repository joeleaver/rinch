//! Light dismiss in the browser (#2168): every pointer press tells the
//! overlays registered with `rinch_core::events::push_outside_press_handler`
//! whether it landed outside them, before the page sees it.
//!
//! A `window` capture listener, so it runs ahead of every `document`
//! listener (`editor_input`'s, which stops an in-editor press from going
//! further, and the press delegation's), and a press an app's own handler
//! stops or prevents still dismisses, as Chrome's light dismiss does. It
//! neither stops nor prevents anything: the press, its focus change and its
//! click reach the target as they would with no overlay open.
//!
//! While the editor's menu over a misspelled word is open (#3067) the press is
//! that menu's, wherever the menu's nodes are, and no overlay hears of it, as on
//! the desktop; a right press outside the menu goes on to what is beneath it, and
//! is judged by that.
//!
//! Installed once per page however many documents share it: node ids are
//! unique across a page's documents, and each overlay's containment check
//! is in its own document (a node of another document is outside it).

use std::cell::Cell;

use wasm_bindgen::JsCast;

use crate::editor_input::add_capture_on;

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Install the listener, once per page.
pub(super) fn install() {
    if INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    add_capture_on(
        window.as_ref(),
        "pointerdown",
        |event: web_sys::PointerEvent| {
            if rinch_core::events::outside_press_handler_count() == 0 {
                return;
            }
            let target = if crate::editor_input::spell_menu_is_open() {
                match crate::editor_input::spell_menu_press_beneath(&event) {
                    Some(beneath) => Some(beneath.into()),
                    None => return,
                }
            } else {
                event.target()
            };
            rinch_core::events::dispatch_outside_press(0, press_target(target));
        },
    );
}

/// The nearest node rinch created at or above the press's target: `None` for
/// a press on the page around rinch's documents, which is outside all of them.
fn press_target(target: Option<web_sys::EventTarget>) -> Option<rinch_core::dom::NodeId> {
    let mut cur = target.and_then(|t| t.dyn_into::<web_sys::Node>().ok());
    while let Some(node) = cur {
        if let Some(id) = crate::web_document::get_nid(&node) {
            return Some(id);
        }
        cur = node.parent_node();
    }
    None
}
