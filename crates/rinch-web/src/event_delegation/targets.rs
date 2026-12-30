//! Finding the element an event belongs to: the nearest handler, drop zone,
//! editor or text control, across shadow roots.

use super::*;

/// The nearest ancestor-or-self of `el` carrying handler attribute `attr`
/// (`data-rid`, `data-onmousedown`, `data-ondragover`, …) and its parsed
/// handler id.
pub(crate) fn nearest_handler(
    el: &web_sys::Element,
    attr: &str,
) -> Option<(web_sys::Element, events::EventHandlerId)> {
    let handler_el = el.closest(&format!("[{attr}]")).ok().flatten()?;
    let id = handler_el.get_attribute(attr)?.parse::<usize>().ok()?;
    Some((handler_el, events::EventHandlerId(id)))
}

/// The nearest `[data-rid]` ancestor-or-self of `el` and its parsed handler id.
fn nearest_rid(el: &web_sys::Element) -> Option<(web_sys::Element, events::EventHandlerId)> {
    nearest_handler(el, "data-rid")
}

/// The disabled form controls a click stops at: `rinch_dom::node_blocks_click`'s
/// four tags, disabled by the browser's own
/// rule (`:disabled`, which takes in a `<fieldset disabled>` outside its
/// first legend).
const CLICK_BLOCKING: &str = "button:disabled, input:disabled, select:disabled, textarea:disabled";

/// The nearest ancestor-or-self of `el` carrying a **live** `data-rid` —
/// desktop's `activate_focused_node` rule: a freed handler (its scope
/// disposed, the attribute outliving it — issue #141) is walked past rather
/// than swallowing the activation.
///
/// A disabled form control at or above `el` ends the walk
/// (`rinch_dom::click_handler_from` on the desktop): Chrome 159 sends a click
/// inside one to the elements below it, and not to the control or above it
/// (#3772, #3945), but it does send them `pointerdown`, which is where
/// rinch-web runs a `data-rid`.
pub(super) fn nearest_live_rid(
    el: &web_sys::Element,
) -> Option<(web_sys::Element, events::EventHandlerId)> {
    let blocking = el.closest(CLICK_BLOCKING).ok().flatten();
    let mut current = nearest_rid(el);
    while let Some((rid_el, id)) = current {
        // Both are at or above `el`, so a handler that contains the control
        // is the control's own or above it.
        if let Some(control) = &blocking
            && rid_el.contains(Some(control))
        {
            return None;
        }
        if events::has_click_handler(id) {
            return Some((rid_el, id));
        }
        current = rid_el.parent_element().and_then(|p| nearest_rid(&p));
    }
    None
}

/// The nearest ancestor-or-self of `el` carrying a **live** file-drop handler
/// of either kind — `onfiledrop` (paths, which a browser never has) or
/// `ondropfiles` (issue #1771) — and the `ondropfiles` id it carries, if any.
/// Desktop's drop walk stops at the same element, so nested zones pick the
/// same one on both; a freed handler is walked past, as there.
pub(super) fn nearest_drop_zone(
    el: &web_sys::Element,
) -> Option<(web_sys::Element, Option<events::EventHandlerId>)> {
    let live = |zone: &web_sys::Element, attr: &str, has: fn(events::EventHandlerId) -> bool| {
        zone.get_attribute(attr)
            .and_then(|v| v.parse::<usize>().ok())
            .map(events::EventHandlerId)
            .filter(|&id| has(id))
    };
    let mut current = el
        .closest("[data-onfiledrop],[data-ondropfiles]")
        .ok()
        .flatten();
    while let Some(zone) = current {
        let files = live(&zone, "data-ondropfiles", events::has_files_drop_handler);
        let paths = live(&zone, "data-onfiledrop", events::has_file_drop_handler);
        if files.is_some() || paths.is_some() {
            return Some((zone, files));
        }
        current = zone.parent_element().and_then(|p| {
            p.closest("[data-onfiledrop],[data-ondropfiles]")
                .ok()
                .flatten()
        });
    }
    None
}

/// The element `event` was dispatched at, inside a shadow root too: an
/// `HtmlView`'s document is in one (`isolate_styles`, #2357), and at the
/// document `event.target()` is retargeted to its host, the view. The links
/// helpers above need the element itself; the handler lookups (`data-rid`
/// on the view) keep the retargeted one.
pub(super) fn deep_target(event: &web_sys::Event) -> Option<web_sys::Element> {
    event
        .composed_path()
        .get(0)
        .dyn_into::<web_sys::Element>()
        .ok()
        .or_else(|| event.target()?.dyn_into::<web_sys::Element>().ok())
}

/// `el.closest(selector)`, continuing from a shadow root to its host.
pub(super) fn closest_composed(el: &web_sys::Element, selector: &str) -> Option<web_sys::Element> {
    let mut from = el.clone();
    loop {
        if let Some(found) = from.closest(selector).ok().flatten() {
            return Some(found);
        }
        let root = from.get_root_node();
        from = root.dyn_ref::<web_sys::ShadowRoot>()?.host();
    }
}

/// `outer.contains(inner)`, counting what is in shadow roots below `outer`.
pub(super) fn contains_composed(outer: &web_sys::Element, inner: &web_sys::Element) -> bool {
    let mut node = inner.clone();
    loop {
        if outer.contains(Some(&node)) {
            return true;
        }
        let root = node.get_root_node();
        match root.dyn_ref::<web_sys::ShadowRoot>() {
            Some(shadow) => node = shadow.host(),
            None => return false,
        }
    }
}

/// The rich-text editor `el` belongs to — its `[data-pm-editor]` container —
/// unless `el` is **inside** a node view's component (an app's own subtree drawn
/// in the editor, below an element carrying
/// [`NODE_VIEW_ATTR`](rinch_editor_view::NODE_VIEW_ATTR)): a press or a key
/// there is the component's, and the editor has no part in it. The view's host
/// itself (its frame) is the editor's. An editor nested inside a view is its own.
pub(crate) fn editor_owning(el: &web_sys::Element) -> Option<web_sys::Element> {
    let selector = format!("[data-pm-editor], [{}]", rinch_editor_view::NODE_VIEW_ATTR);
    let hit = el.closest(&selector).ok().flatten()?;
    if hit.has_attribute("data-pm-editor") {
        return Some(hit);
    }
    if !hit.is_same_node(Some(el)) {
        return None;
    }
    hit.closest("[data-pm-editor]").ok().flatten()
}

/// `(editor container, view host)` when `el` is inside a node view's component
/// (see [`editor_owning`]).
pub(crate) fn node_view_around(
    el: &web_sys::Element,
) -> Option<(web_sys::Element, web_sys::Element)> {
    let attr = rinch_editor_view::NODE_VIEW_ATTR;
    let host = el
        .parent_element()?
        .closest(&format!("[{attr}]"))
        .ok()
        .flatten()?;
    let editor = host.closest("[data-pm-editor]").ok().flatten()?;
    // The nearest editor above `el` must be the host's own: `el` is not in an
    // editor nested inside the view.
    let nearest = el.closest("[data-pm-editor]").ok().flatten()?;
    nearest
        .is_same_node(Some(&editor))
        .then_some((editor, host))
}

/// Whether keys at `el` belong to a text control or the rich-text editor:
/// Enter there is a submit/newline/commit, never an activation of a surrounding
/// clickable. `editor_input` asks the same question of a press outside every
/// editor — one predicate, so the two cannot drift (issue #271).
pub(crate) fn in_text_control(el: &web_sys::Element) -> bool {
    // Form controls and the rich-text editor — but not a node view's component
    // drawn in one: a button there is the component's.
    el.closest("input, textarea, select")
        .ok()
        .flatten()
        .is_some()
        || editor_owning(el).is_some()
        || in_content_editable(el)
}

/// Whether what is typed with the focus on `el` goes into it: an `<input>` with
/// text to type into, a `<textarea>` or editable content.
pub(crate) fn takes_typing(el: &web_sys::Element) -> bool {
    if let Some(input) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        return rinch::menu::input_type_takes_text(&input.type_());
    }
    el.is_instance_of::<web_sys::HtmlTextAreaElement>() || in_content_editable(el)
}

/// Whether `el` is editable content. Read from `isContentEditable` — the
/// *effective* state, so a `contenteditable="false"` island opts out, which a
/// `[contenteditable]` attribute selector would not — on the nearest HTML
/// element, since an SVG element has none of its own.
pub(super) fn in_content_editable(el: &web_sys::Element) -> bool {
    let mut current = Some(el.clone());
    while let Some(e) = current {
        if let Some(html) = e.dyn_ref::<web_sys::HtmlElement>() {
            return html.is_content_editable();
        }
        current = e.parent_element();
    }
    false
}
