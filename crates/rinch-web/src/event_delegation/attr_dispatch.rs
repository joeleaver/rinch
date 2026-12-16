//! Reading browser events into rinch's types, and dispatching the
//! `data-on*` handler attributes of hover, form values and focus.

use super::*;

thread_local! {
    /// The elements carrying a `data-onenter`/`data-onleave` handler that
    /// hold the pointer: the element under it and its ancestors, innermost
    /// first. `onmouseenter`/`onmouseleave` are the DOM's `mouseenter`/
    /// `mouseleave` (#2671), as on desktop (`dispatch_enter_leave`): an
    /// element leaves when the pointer is no longer over it *or any of its
    /// descendants*, so moving into a descendant leaves nothing. Before, only
    /// the nearest handler element was kept, and moving from an element into
    /// a descendant with its own handler fired the element's leave.
    static HOVER_CHAIN: std::cell::RefCell<Vec<web_sys::Element>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The element the last `pointermove` targeted: a move over the same
    /// element as the last one leaves and enters nothing, so the walk up
    /// its ancestors (three calls into the browser each) is skipped.
    static HOVER_TARGET: std::cell::RefCell<Option<web_sys::Element>> =
        const { std::cell::RefCell::new(None) };
}

/// Map a browser `MouseEvent.button` index onto the core button enum.
pub(super) fn mouse_button_from_event(event: &web_sys::MouseEvent) -> events::MouseButton {
    match event.button() {
        1 => events::MouseButton::Middle,
        2 => events::MouseButton::Right,
        _ => events::MouseButton::Left,
    }
}

/// Read the keyboard modifier state carried by a browser mouse event.
pub(super) fn modifiers_from_event(event: &web_sys::MouseEvent) -> events::ModifierState {
    events::ModifierState {
        shift: event.shift_key(),
        ctrl: event.ctrl_key(),
        alt: event.alt_key(),
        meta: event.meta_key(),
    }
}

/// Current visual viewport size in CSS (logical) pixels, for the ClickContext's
/// `viewport_width`/`viewport_height` — consumed by flip/placement logic in
/// `Select`/`DropdownMenu`/`ContextMenu`. Mirrors the desktop backend, which
/// fills these on the click/mouse/contextmenu paths (but not the drag paths).
pub(super) fn viewport_dims() -> (f32, f32) {
    let win = web_sys::window();
    let w = win
        .as_ref()
        .and_then(|w| w.inner_width().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0) as f32;
    let h = win
        .as_ref()
        .and_then(|w| w.inner_height().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0) as f32;
    (w, h)
}

/// Move the pointer to `target` (`None`: off the document) for
/// `data-onenter`/`data-onleave` ([`HOVER_CHAIN`]). The handler elements of
/// the old chain that are not in the new one leave, innermost first; then
/// the new chain's elements that were not in the old one enter, outermost
/// first: Chrome's order for `mouseleave`/`mouseenter`. An element no longer
/// in the document is not told (desktop: a removed node has nothing to run).
/// The handler ids are read before any runs, so a handler that changes the
/// DOM does not change who is told.
pub(super) fn update_hover_chain(target: Option<&web_sys::Element>) {
    let same = HOVER_TARGET.with(|t| {
        let mut t = t.borrow_mut();
        let same = match (t.as_ref(), target) {
            (Some(a), Some(b)) => same_element(a, b),
            (None, None) => true,
            _ => false,
        };
        *t = target.cloned();
        same
    });
    if same {
        return;
    }
    let mut new_chain = Vec::new();
    let mut cur = target.cloned();
    while let Some(el) = cur {
        if el.has_attribute("data-onenter") || el.has_attribute("data-onleave") {
            new_chain.push(el.clone());
        }
        cur = el.parent_element();
    }
    let old_chain =
        HOVER_CHAIN.with(|c| std::mem::replace(&mut *c.borrow_mut(), new_chain.clone()));
    let holds = |chain: &[web_sys::Element], el: &web_sys::Element| {
        chain.iter().any(|e| same_element(e, el))
    };
    let handler = |el: &web_sys::Element, attr: &str| {
        el.get_attribute(attr)
            .and_then(|v| v.parse::<usize>().ok())
            .map(events::EventHandlerId)
    };
    let mut ids = Vec::new();
    for el in old_chain.iter().filter(|el| !holds(&new_chain, el)) {
        if el.is_connected() {
            ids.extend(handler(el, "data-onleave"));
        }
    }
    for el in new_chain.iter().rev().filter(|el| !holds(&old_chain, el)) {
        ids.extend(handler(el, "data-onenter"));
    }
    for id in ids {
        events::dispatch_event(id);
    }
}

/// Compare two elements by DOM node identity.
pub(super) fn same_element(a: &web_sys::Element, b: &web_sys::Element) -> bool {
    let a_node: &web_sys::Node = a.as_ref();
    let b_node: &web_sys::Node = b.as_ref();
    a_node.is_same_node(Some(b_node))
}

/// The user-visible value of a native form control, read identically by the
/// `input` and `change` listeners — provided we read the right property off
/// each control kind.
pub(super) fn form_control_value(target: &web_sys::EventTarget) -> Option<String> {
    if let Ok(input) = target.clone().dyn_into::<web_sys::HtmlInputElement>() {
        // Checkbox/radio carry their state in `.checked`; their `.value`
        // is the static attribute (e.g. "on"), which never changes. Emit
        // the boolean as "true"/"false" so a Fn(String) handler can
        // observe toggles (a text input keeps delivering its `.value`).
        match input.type_().as_str() {
            "checkbox" | "radio" => Some(input.checked().to_string()),
            _ => Some(input.value()),
        }
    } else if let Ok(textarea) = target.clone().dyn_into::<web_sys::HtmlTextAreaElement>() {
        Some(textarea.value())
    } else if let Ok(select) = target.clone().dyn_into::<web_sys::HtmlSelectElement>() {
        // A native <select> fires `input`/`change` on selection change; deliver
        // the selected option's value. Without this, `oninput`/`onchange`
        // on a <select> were silently dropped (issue #95).
        Some(select.value())
    } else {
        None
    }
}

/// JS expando property recording the value a form control held when it gained
/// focus (written by the document-level `focusin` listener). The Enter commit
/// path compares against it to implement only-if-modified semantics
/// (issue #226).
pub(crate) const FOCUS_VALUE_PROP: &str = "__rinch_focus_value";

/// JS expando property recording the last value committed to `data-onchange`
/// during the current focus session. Lets the `change` listener skip the
/// browser's deferred duplicate of a commit the Enter branch already delivered
/// (issue #226). Cleared on `focusin`.
pub(super) const COMMITTED_VALUE_PROP: &str = "__rinch_committed";

/// Read a string-valued JS expando property off `el` (the same
/// `js_sys::Reflect` pattern as `__nid` in `web_document/node_registry.rs`). `None` when
/// the property is absent or not a string.
pub(crate) fn get_expando_string(el: &web_sys::Element, prop: &str) -> Option<String> {
    js_sys::Reflect::get(el, &prop.into()).ok()?.as_string()
}

/// Write a JS expando property on `el`; `JsValue::UNDEFINED` clears it.
pub(crate) fn set_expando(el: &web_sys::Element, prop: &str, value: &JsValue) {
    let _ = js_sys::Reflect::set(el, &prop.into(), value);
}

/// Walk up from `target` to the nearest ancestor carrying `attr` (a
/// handler-id attribute like `data-oninput`/`data-onchange`) and dispatch the
/// registered input handler with `value`. Reports whether a handler fired.
pub(super) fn dispatch_form_value_attr(
    target: &web_sys::EventTarget,
    attr: &str,
    value: String,
) -> bool {
    if let Ok(el) = target.clone().dyn_into::<web_sys::Element>() {
        let mut current: Option<web_sys::Element> = Some(el);
        while let Some(el) = current {
            if let Some(handler_str) = el.get_attribute(attr)
                && let Ok(handler_id) = handler_str.parse::<usize>()
            {
                events::dispatch_input_event(events::EventHandlerId(handler_id), value);
                return true;
            }
            current = el.parent_element();
        }
    }
    false
}

/// Walk up from `el` to the nearest ancestor carrying `attr`, set the
/// [`events::ClickContext`] (cursor + element bounds + button + modifiers from
/// `event`), and dispatch the registered handler. Mirrors the `data-rid`
/// pattern; used for `data-onmousedown`/`data-onmouseup`/`data-onmousemove`.
pub(super) fn dispatch_mouse_attr(el: &web_sys::Element, attr: &str, event: &web_sys::MouseEvent) {
    if let Some((target_el, id)) = nearest_handler(el, attr) {
        set_click_context_for(
            &target_el,
            Some((event.client_x() as f32, event.client_y() as f32)),
            Default::default(),
            mouse_button_from_event(event),
            modifiers_from_event(event),
        );
        events::dispatch_event(id);
    }
}

/// Run the `attr` focus handler (issue #2731) of a focus event's target —
/// and, for the bubbling pair, of each of its ancestors, nearest first. Every
/// id is read before any handler runs, so one that moves an element cannot
/// change which handlers this event reaches.
pub(super) fn dispatch_focus_attr(event: &web_sys::FocusEvent, attr: &str, bubbles: bool) {
    let Some(target) = event
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };
    let mut ids = Vec::new();
    let mut cur = Some(target);
    while let Some(el) = cur {
        if let Some(id) = el.get_attribute(attr).and_then(|v| v.parse::<usize>().ok()) {
            ids.push(events::EventHandlerId(id));
        }
        if !bubbles {
            break;
        }
        cur = el.parent_element();
    }
    for id in ids {
        events::dispatch_event(id);
    }
}
