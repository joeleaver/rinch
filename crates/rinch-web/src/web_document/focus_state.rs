//! Restoring focus, and knowing whether the page's focus is held anywhere.

use super::*;

/// [`DomFocus::restore_focus`](rinch_core::dom::DomFocus::restore_focus)'s browser half, run with no document
/// borrowed ([`DomFocus::take_after_borrow`](rinch_core::dom::DomFocus::take_after_borrow)).
pub(super) fn restore_focus_now(
    browser_doc: &web_sys::Document,
    root_el: &web_sys::Element,
    opener: Option<web_sys::HtmlElement>,
) {
    // A focused editor's capture field answers its container (issue #1126):
    // the field is in `<body>`, so read as itself an editor inside the overlay
    // looked like a focus the user had moved outside, and the closed overlay
    // kept the keyboard.
    let editor = crate::editor_input::keyboard_editor(browser_doc);
    let active = match &editor {
        Some((_, container)) => Some(container.clone()),
        None => browser_doc.active_element(),
    };
    // `<body>` is the browser's spelling of "nothing is focused", and a
    // browser restores from it too, so it counts as inside.
    let body = browser_doc.body();
    let nowhere = match (&active, &body) {
        (None, _) => true,
        (Some(a), Some(b)) => a.is_same_node(Some(b.unchecked_ref())),
        (Some(_), None) => false,
    };
    let inside = nowhere
        || active
            .as_ref()
            .is_some_and(|a| root_el.contains(Some(a.unchecked_ref())));
    if !inside {
        return;
    }
    // The editor inside lets the keyboard go first, as a press elsewhere would
    // take it: its capture field is blurred and the editor released (a
    // composition ends into it), whether or not the opener then takes it.
    if let Some((id, _)) = &editor {
        crate::editor_input::release_editor(*id);
    }

    if let Some(el) = opener {
        // An editor opener is given the keyboard back through its capture
        // field: its container is no focus target of its own.
        if el.has_attribute("data-pm-editor") {
            if let Some(id) = get_nid(el.unchecked_ref())
                && crate::editor_input::give_editor_keyboard(browser_doc, id.0)
            {
                return;
            }
        } else {
            let _ = el.focus();
            if browser_doc
                .active_element()
                .is_some_and(|a| el.is_same_node(Some(a.unchecked_ref())))
            {
                return;
            }
        }
    }

    // An editor was released above; anything else that held the keyboard
    // inside the overlay is blurred.
    if editor.is_none()
        && let Some(el) = active.and_then(|a| a.dyn_into::<web_sys::HtmlElement>().ok())
    {
        el.blur().ok();
    }
}

thread_local! {
    /// Whether an element other than `<body>` may hold the page's focus
    /// (issue #1478). `true` until [`watch_focus`] has looked.
    ///
    /// [`WebDocument::release_focus_within`] is asked before every structural
    /// verb and every text write; while this is `false` it answers without
    /// asking the browser anything. Raised by every `focusin` on the document,
    /// and lowered by a `focusout` that leaves `activeElement` at `<body>` or
    /// nothing (a window losing the focus fires one too, and leaves it where
    /// it was). It errs towards `true`, and is wrong only for a focus the
    /// browser reports with no `focusin` in this document: the focus moving
    /// into an `<iframe>`, and a `focus()` made while the page itself is not
    /// focused in a browser that holds its events back until it is. A node
    /// removed around such a focus is not blurred first.
    pub(super) static FOCUS_MAY_BE_HELD: Cell<bool> = const { Cell::new(true) };
    static FOCUS_WATCHED: Cell<bool> = const { Cell::new(false) };
}

/// Whether `doc`'s focus is nowhere: no active element, or `<body>`.
fn focus_is_nowhere(doc: &web_sys::Document) -> bool {
    match (doc.active_element(), doc.body()) {
        (None, _) => true,
        (Some(a), Some(b)) => a.is_same_node(Some(b.unchecked_ref())),
        (Some(_), None) => false,
    }
}

/// Start keeping [`FOCUS_MAY_BE_HELD`] for the page, once.
pub(super) fn watch_focus(doc: &web_sys::Document) {
    if FOCUS_WATCHED.with(|w| w.replace(true)) {
        return;
    }
    let listen = |kind: &str, f: Box<dyn FnMut(web_sys::Event)>| {
        let cb = Closure::wrap(f);
        let _ =
            doc.add_event_listener_with_callback_and_bool(kind, cb.as_ref().unchecked_ref(), true);
        cb.forget();
    };
    listen(
        "focusin",
        Box::new(|_| FOCUS_MAY_BE_HELD.with(|f| f.set(true))),
    );
    let d = doc.clone();
    listen(
        "focusout",
        Box::new(move |_| {
            if focus_is_nowhere(&d) {
                FOCUS_MAY_BE_HELD.with(|f| f.set(false));
            }
        }),
    );
    FOCUS_MAY_BE_HELD.with(|f| f.set(!focus_is_nowhere(doc)));
}

/// `blur()` on whatever kind of element holds the focus: an `HTMLElement`, or
/// an SVG or MathML one (focusable through `tabindex`), which has the method
/// without being one.
pub(super) fn blur_now(active: &web_sys::Element) {
    if let Some(el) = active.dyn_ref::<web_sys::HtmlElement>() {
        el.blur().ok();
    } else if let Ok(blur) = js_sys::Reflect::get(active, &JsValue::from_str("blur"))
        && let Some(blur) = blur.dyn_ref::<js_sys::Function>()
    {
        blur.call0(active).ok();
    }
}
