//! A rich-text editor's place in the Tab order on the web (#3474), the
//! browser half of desktop's `app/editor_tab_stop.rs` (#3470).
//!
//! Chrome puts an editable `contenteditable` element in the sequential focus
//! order with no `tabindex`, at `0`, and leaves a non-editable one out; an
//! explicit `tabindex` wins either way. rinch's editor container is
//! deliberately **not** `contenteditable` (`EditorHandle::mount`), and the
//! hidden capture textarea that holds the keyboard is `tabindex="-1"` at the
//! end of `<body>`, so Tab skipped every editor the app had not given a
//! `tabindex`.
//!
//! The browser walks the Tab order itself, so the container has to carry a
//! real `tabindex` for it to be a stop. This module writes one, `0`, while the
//! container is an editable editor's (`data-pm-editor`, no `data-pm-readonly`:
//! the view keeps that attribute in step with `EditorHandle::set_read_only`
//! from the first frame) and the app has written none. That written value is
//! **implied**, and marked so on the element itself
//! ([`IMPLIED`], an expando property, so it goes with the element and shows in
//! no attribute list):
//!
//! - an app's own `tabindex` write replaces it and is explicit from then on
//!   (`tabindex="-1"` takes the editor out of the order, a positive one orders
//!   it), and removing that explicit one brings the implied one back;
//! - `get_attribute("tabindex")` answers `None` for it, as desktop does, whose
//!   implied stop is computed in the Tab walk and never written;
//! - read-only removes it again.
//!
//! A focus that lands on the container (the browser's Tab, rinch's trapped
//! Tab, an overlay's `focus_into`) hands the keyboard to the editor, through
//! [`hand_container_focus_to_editor`], from the document's `focusin`.

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;

/// The expando property marking a `tabindex` this module wrote.
const IMPLIED: &str = "__rinchImpliedTabindex";

fn is_implied(el: &web_sys::Element) -> bool {
    js_sys::Reflect::get(el, &JsValue::from_str(IMPLIED))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn set_implied(el: &web_sys::Element, on: bool) {
    let _ = js_sys::Reflect::set(el, &JsValue::from_str(IMPLIED), &JsValue::from_bool(on));
}

/// Whether the attribute `name` (ASCII-lowercased) decides `el`'s implied
/// `tabindex`, so a write of it must be followed by [`sync_implied_tabindex`].
pub(crate) fn decides_implied_tabindex(name: &str) -> bool {
    matches!(name, "data-pm-editor" | "data-pm-readonly")
}

/// An app is about to write or remove `el`'s `tabindex`: whatever this module
/// wrote is replaced by the app's own, explicit from now on.
pub(crate) fn before_explicit_tabindex_write(el: &web_sys::Element) {
    set_implied(el, false);
}

/// Whether `el`'s `tabindex` attribute is the implied one: then it reads as
/// absent to the app (`get_attribute`).
pub(crate) fn tabindex_is_implied(el: &web_sys::Element) -> bool {
    is_implied(el) && el.has_attribute("tabindex")
}

/// Write or take away `el`'s implied `tabindex` from what it is now: `0` for an
/// editable editor's container with no explicit `tabindex`, none otherwise.
pub(crate) fn sync_implied_tabindex(el: &web_sys::Element) {
    let implied = is_implied(el);
    let explicit = el.has_attribute("tabindex") && !implied;
    let editable_editor = el.get_attribute("data-pm-editor").as_deref() == Some("true")
        && !el.has_attribute("data-pm-readonly");
    if editable_editor && !explicit {
        if !implied {
            el.set_attribute("tabindex", "0").ok();
            set_implied(el, true);
        }
    } else if implied {
        el.remove_attribute("tabindex").ok();
        set_implied(el, false);
    }
}

/// A `focusin` on `target`: when it is a registered editor's container, give
/// that editor the keyboard, as a press in it does. The container itself is no
/// place for the focus: keys, the clipboard and an IME reach the editor only
/// through the capture textarea. Desktop takes the same Tab as the editor
/// (`focus_element`'s editor branch, #3455).
pub(super) fn hand_container_focus_to_editor(target: &web_sys::Element) {
    if !target.has_attribute("data-pm-editor") {
        return;
    }
    let Some(nid) = crate::web_document::get_nid(target.unchecked_ref()) else {
        return;
    };
    if rinch_editor_view::registry::editor_for(nid.0).is_none() {
        return;
    }
    let Some(doc) = target.owner_document() else {
        return;
    };
    super::capture::give_editor_keyboard(&doc, nid.0);
}
