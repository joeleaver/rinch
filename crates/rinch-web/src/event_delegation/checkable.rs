//! A checkbox or radio whose checked state rinch writes keeps that state
//! through a click that runs a rinch handler (issue #3169).
//!
//! A click on a checkable `<input>` toggles it *before* any listener runs (the
//! HTML "legacy-pre-activation behavior": a checkbox flips, a radio becomes
//! checked and unchecks its group). A control whose checked state the app
//! renders — `Checkbox`/`Switch`/`Radio` with `checked_fn`, a raw `input` with
//! `checked: {|| …}` — is decided by the app's handler instead, and that toggle
//! is a second, competing change:
//!
//! - **A mouse press** runs the `data-rid` handler on `pointerdown`; the effect
//!   writes the new state. The trailing click (on the input, or forwarded to it
//!   by a wrapping `<label>`) then flipped it back, so `.checked`, `:checked`
//!   and the accessibility tree were always one toggle behind the app.
//! - **Space, assistive technology, `input.click()`** toggle first and dispatch
//!   from that click; a handler that refuses the change (state unchanged, no
//!   effect run) left the native toggle standing.
//!
//! The fix restores the input to the state rinch last wrote, at the start of
//! the document's click listener, before the handler runs or the click is
//! suppressed as the press's duplicate. The handler's state, mirrored by its
//! effect, is then the only change. It is not done with `preventDefault`: the
//! browser's cancelled-activation step restores the pre-click value *after*
//! every listener, which would overwrite the state the handler's effect wrote
//! during a keyboard activation.
//!
//! **Which inputs.** Only an input rinch has written `checked` on (set or
//! removed, recorded by [`mark_checked_owned`]; a static `checked: false` is a
//! write too, and such a box stays put as it does on desktop) — a raw `input {
//! type: "checkbox", onclick }` with no `checked:` keeps toggling natively —
//! and only when the click runs (or is suppressed as the duplicate of) a
//! `data-rid` handler. An input reporting its own state through `oninput` /
//! `onchange` is left alone, even inside a clickable row: a value handler
//! nearer than (or on) the `data-rid` element reads `.checked` after
//! activation, and is the input's whole interface. Desktop has no native toggle
//! at all: there `:checked` is the attribute and nothing else.

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;

use super::{editor_owning, get_expando_string, nearest_live_rid, set_expando};

/// Expando set on an `<input>` once rinch has written its `checked` attribute.
const CHECKED_OWNED_PROP: &str = "__rinch_checked_owned";

/// Record that rinch writes `input`'s checked state (called by the backend's
/// mirror of the `checked` attribute onto `.checked`).
pub(crate) fn mark_checked_owned(input: &web_sys::HtmlInputElement) {
    set_expando(input, CHECKED_OWNED_PROP, &JsValue::from_str("1"));
}

fn is_checked_owned(input: &web_sys::HtmlInputElement) -> bool {
    get_expando_string(input, CHECKED_OWNED_PROP).is_some()
}

/// Whether `el` is a checkbox or radio `<input>`.
pub(super) fn is_checkable(el: &web_sys::Element) -> bool {
    el.dyn_ref::<web_sys::HtmlInputElement>()
        .is_some_and(|i| matches!(i.type_().as_str(), "checkbox" | "radio"))
}

/// The checkable `<input>` at `target`, if rinch owns its checked state.
fn owned_checkable(target: &web_sys::Element) -> Option<web_sys::HtmlInputElement> {
    let input = target.dyn_ref::<web_sys::HtmlInputElement>()?;
    (is_checkable(target) && is_checked_owned(input)).then(|| input.clone())
}

/// Undo the browser's pre-activation toggle of a click at `target` when the
/// click belongs to a rinch handler and rinch owns the input's checked state
/// (see the module docs). A radio's group is restored with it: the click
/// unchecked whichever member the app had checked.
pub(super) fn undo_native_toggle(target: &web_sys::Element) {
    let Some(input) = owned_checkable(target) else {
        return;
    };
    let Some((rid_el, _)) = nearest_live_rid(target) else {
        return;
    };
    // An `oninput`/`onchange` at or below the handler is the input reporting
    // its own state (a checkbox in a clickable row): those events read
    // `.checked` after the toggle, which is theirs to make.
    if target
        .closest("[data-oninput], [data-onchange]")
        .ok()
        .flatten()
        .is_some_and(|reporter| rid_el.contains(Some(&reporter)))
    {
        return;
    }
    // The same inputs the click listener dispatches for: a render surface and
    // the editor consume their own clicks.
    if target
        .closest("[data-render-surface]")
        .ok()
        .flatten()
        .is_some()
        || editor_owning(target).is_some()
    {
        return;
    }
    restore(&input);
    if input.type_() == "radio" {
        for member in radio_group(&input) {
            if is_checked_owned(&member) {
                restore(&member);
            }
        }
    }
}

/// Set `.checked` back to the `checked` attribute rinch last wrote.
fn restore(input: &web_sys::HtmlInputElement) {
    let owned = input.has_attribute("checked");
    if input.checked() != owned {
        input.set_checked(owned);
    }
}

/// The other radios in `input`'s group: same `name`, same form owner, same
/// tree (document or shadow root). An unnamed radio is a group of its own.
fn radio_group(input: &web_sys::HtmlInputElement) -> Vec<web_sys::HtmlInputElement> {
    let name = input.name();
    if name.is_empty() {
        return Vec::new();
    }
    const RADIOS: &str = "input[type=radio]";
    let root = input.get_root_node();
    let list = if let Some(doc) = root.dyn_ref::<web_sys::Document>() {
        doc.query_selector_all(RADIOS)
    } else if let Some(frag) = root.dyn_ref::<web_sys::DocumentFragment>() {
        frag.query_selector_all(RADIOS)
    } else {
        // A detached input: no click reaches it.
        return Vec::new();
    };
    let Ok(list) = list else {
        return Vec::new();
    };
    let form = input.form();
    (0..list.length())
        .filter_map(|i| list.item(i))
        .filter_map(|n| n.dyn_into::<web_sys::HtmlInputElement>().ok())
        .filter(|r| !r.is_same_node(Some(input)) && r.name() == name)
        .filter(|r| match (&r.form(), &form) {
            (Some(a), Some(b)) => a.is_same_node(Some(b)),
            (None, None) => true,
            _ => false,
        })
        .collect()
}
