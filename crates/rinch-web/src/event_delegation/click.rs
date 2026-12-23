//! Dispatching a click or a keyboard activation to a `data-rid` handler,
//! and claimed links.

use super::*;

/// Ancestor chain of `rid_el` (immediate parent → root, absolute viewport
/// bounds) so handlers can use `find_click_ancestor()`/`click_ancestors()` —
/// matches the desktop backend. getBoundingClientRect already returns
/// absolute logical px, so no manual offset accumulation is needed.
fn click_ancestors_of(rid_el: &web_sys::Element) -> Vec<events::AncestorBounds> {
    let mut ancestors = Vec::new();
    let mut parent = rid_el.parent_element();
    while let Some(p) = parent {
        let p_rect = p.get_bounding_client_rect();
        ancestors.push(events::AncestorBounds {
            tag: p.tag_name().to_lowercase(),
            id: p.id(),
            // Not `class_name()`: `className` is an `SVGAnimatedString` on an SVG
            // element, and reading it as a string throws.
            class: p.get_attribute("class").unwrap_or_default(),
            x: p_rect.x() as f32,
            y: p_rect.y() as f32,
            width: p_rect.width() as f32,
            height: p_rect.height() as f32,
        });
        parent = p.parent_element();
    }
    ancestors
}

/// Publish the [`events::ClickContext`] and ancestor chain for a `data-rid`
/// dispatch on `rid_el`. `cursor` is the pointer position; `None` is a
/// keyboard (or otherwise pointer-less) activation, which takes the element's
/// centre like desktop's `activate_focused_node` — a synthesised click carries
/// `clientX = clientY = 0`, which would be wrong. `CLICK_CONTEXT` is never
/// cleared, so every dispatch path must set it or the handler reads the last
/// mouse click's coordinates (`Select` computes flip placement from them).
pub(crate) fn set_click_context_for(
    rid_el: &web_sys::Element,
    cursor: Option<(f32, f32)>,
    text_hit: events::TextHitInfo,
    button: events::MouseButton,
    modifiers: events::ModifierState,
) {
    let rect = rid_el.get_bounding_client_rect();
    let (element_x, element_y) = (rect.x() as f32, rect.y() as f32);
    let (element_width, element_height) = (rect.width() as f32, rect.height() as f32);
    let (mouse_x, mouse_y) = cursor.unwrap_or((
        element_x + element_width / 2.0,
        element_y + element_height / 2.0,
    ));
    let (vp_w, vp_h) = viewport_dims();
    events::set_click_context(events::ClickContext {
        mouse_x,
        mouse_y,
        element_x,
        element_y,
        element_width,
        element_height,
        text_hit,
        viewport_width: vp_w,
        viewport_height: vp_h,
        button,
        modifiers,
    });
    events::set_click_ancestors(click_ancestors_of(rid_el));
}

/// Dispatch the click (`data-rid`) handler nearest to `el`, with a full
/// [`events::ClickContext`] (cursor, element bounds, text-hit, button,
/// modifiers) and `prevent_default`. Used for the mousedown click and for the
/// deferred click when a draggable's drag never activates, so both paths get
/// identical click semantics.
pub(super) fn dispatch_click_at(
    el: &web_sys::Element,
    browser_doc: &web_sys::Document,
    event: &web_sys::MouseEvent,
) {
    // The **live** rid, like desktop's pointer path (`click_handling.rs`) and
    // the keyboard/AT paths below: a freed handler (issue #141) is walked past
    // rather than swallowing the press that belongs to the row, backdrop or
    // modal wrapping it.
    if let Some((rid_el, rid)) = nearest_live_rid(el) {
        // Recorded before the handler runs, so a handler that raises a trusted
        // click of its own is still inside an acted gesture.
        mark_gesture_acted();
        note_gesture_ran(rid);
        let cursor = (event.client_x() as f32, event.client_y() as f32);
        let text_hit = resolve_text_hit(browser_doc, cursor.0, cursor.1).unwrap_or_default();
        set_click_context_for(
            &rid_el,
            Some(cursor),
            text_hit,
            mouse_button_from_event(event),
            modifiers_from_event(event),
        );

        // Prevent browser default behavior (e.g. text selection during slider
        // drag, <label> synthesizing extra events) — but only if a handler
        // actually ran.
        //
        // The liveness walk above makes a miss a same-tick race rather than
        // the routine #141 outcome, but the order still matters in a way it
        // does not on desktop: a detached element still satisfies `closest()`
        // within its own detached subtree, and suppressing the default with
        // nothing dispatched would be strictly worse than doing nothing —
        // text selection, `<label>` activation, native form submit and the
        // context menu are all cancelled while nothing is dispatched.
        //
        // That prevented default is also the browser's focus change on a
        // press, so the press is resolved here the way the browser resolves
        // it (issue #1146; desktop's `claim_press_focus`) — see
        // [`PressFocus`].
        let press_focus = if event.type_() == "pointerdown" && !event.default_prevented() {
            press_focus_for(el)
        } else {
            PressFocus::Untouched
        };
        // A touch or pen press focuses on release, once it is a tap and not
        // the start of a pan ([`PendingPressFocus`]).
        let touch = event
            .dyn_ref::<web_sys::PointerEvent>()
            .is_some_and(|p| PointerKind::from_type(&p.pointer_type()).uses_long_press());
        if let PressFocus::Focus(target) = &press_focus
            && !touch
        {
            // Before the handler: the field that had the focus is blurred
            // (and commits its `change`) before the click runs, and a focus
            // move the handler makes itself is not undone afterwards.
            focus_press_target(target);
        }
        let active = active_in(el);
        // The link the press went through on its way to the handler
        // (`events::click_link`), as on desktop.
        let deep = deep_target(event).filter(|d| contains_composed(el, d));
        events::set_click_link(link_in(deep.as_ref().unwrap_or(el), &rid_el));
        let ran = dispatch_rid(rid);
        events::set_click_link(None);
        if let PressFocus::Focus(target) = press_focus.clone()
            && touch
        {
            // With the focus from before the handler, so a move the handler
            // makes itself is seen and kept.
            defer_press_focus(target, active, event);
        }
        if ran && !matches!(press_focus, PressFocus::Browser) {
            event.prevent_default();
        }
    }
}

/// Keyboard / pointer-less activation of the nearest **live** `data-rid`
/// above `el` (issue #240): the keyboard-synthesised or AT `click`, and
/// Enter/Space on a focused `tabindex` element. Left button, no text hit, and
/// the element's centre unless the event carried a real `cursor`. Never
/// `prevent_default`s — on the click path that would cancel `<a href>`
/// navigation, the label→checkbox toggle and native form submit for keyboard
/// users only; the keydown caller consumes its own key. Returns the handler
/// that ran; an element with no live handler in its chain is a quiet no-op
/// so the key falls through and Tab keeps working. A click the handler in
/// progress raised itself is not a second activation of it (see
/// [`dispatch_rid`]) — and leaves its `ClickContext` untouched.
pub(super) fn dispatch_activation(
    el: &web_sys::Element,
    deep: &web_sys::Element,
    cursor: Option<(f32, f32)>,
    modifiers: events::ModifierState,
) -> Option<events::EventHandlerId> {
    let (rid_el, rid) = nearest_live_rid(el)?;
    if rid_in_flight(rid) {
        return None;
    }
    set_click_context_for(
        &rid_el,
        cursor,
        events::TextHitInfo::default(),
        events::MouseButton::Left,
        modifiers,
    );
    // A keyboard or AT activation of a link names it too (`deep`: the
    // element itself, in a shadow root under `el` or `el`).
    events::set_click_link(link_in(deep, &rid_el));
    let ran = dispatch_rid(rid);
    events::set_click_link(None);
    ran.then_some(rid)
}

/// The `href` of the nearest `<a href>` at or above `el` that is inside the
/// handler's element `rid_el` (`events::click_link`). `el` may be in a
/// shadow root under `rid_el` ([`deep_target`]).
pub(super) fn link_in(el: &web_sys::Element, rid_el: &web_sys::Element) -> Option<String> {
    closest_composed(el, "a[href]")
        .filter(|a| contains_composed(rid_el, a))
        .and_then(|a| a.get_attribute("href"))
}

/// The `<a href>` at or above `el` when an element around it claims its
/// links (`data-claim-links`), across shadow roots.
pub(super) fn claimed_link(el: &web_sys::Element) -> Option<web_sys::Element> {
    let a = closest_composed(el, "a[href]")?;
    closest_composed(&a, "[data-claim-links]").map(|_| a)
}

/// Whether the browser's own ways to open a claimed link other than a click
/// — its context menu ("Open link in new tab") and dragging it to the tab
/// bar — are cancelled on `el`: on a claimed link, unless the claiming
/// element allows them (`data-claim-links="menu"`).
pub(super) fn claimed_link_menu_blocked(el: &web_sys::Element) -> bool {
    let Some(a) = claimed_link(el) else {
        return false;
    };
    closest_composed(&a, "[data-claim-links]")
        .and_then(|c| c.get_attribute("data-claim-links"))
        .is_none_or(|v| !v.split_whitespace().any(|t| t == "menu"))
}

/// Read the keyboard modifier state carried by a browser keyboard event.
pub(crate) fn modifiers_from_key_event(event: &web_sys::KeyboardEvent) -> events::ModifierState {
    events::ModifierState {
        shift: event.shift_key(),
        ctrl: event.ctrl_key(),
        alt: event.alt_key(),
        meta: event.meta_key(),
    }
}

/// Enter/Space on a focused element the browser does not activate itself
/// (issue #240 — the `Tree` node shape, `<div tabindex="0" data-rid>`; Space
/// on `<a href>`). Returns whether the keydown should be consumed.
///
/// Eligible: an activation key without a Ctrl/Meta chord (desktop's `!ctrl`
/// — Alt and Shift ride along in the `ClickContext`), outside IME
/// composition, on a deliberate activation target
/// ([`activation::ACTIVATABLE_SELECTOR`]) that is not a text control and
/// that the browser does not activate itself on this key
/// ([`activation::native_activation_selector`] — those get their click from
/// the browser, dispatched by the click listener; dispatching here too would
/// fire twice).
///
/// An eligible node with a live `data-rid` in its chain activates once per
/// physical press: auto-repeat keydowns are consumed without dispatching, which
/// is what keeps a held Space from scrolling the page after the first press. A
/// node with no live handler is a quiet no-op so the key falls through and
/// Tab/scrolling keep working.
///
/// The browser hands us `KeyboardEvent.repeat` and this reads it, so there is
/// nothing to strand. Desktop reaches the same answer through
/// `PlatformEvent::KeyDown`'s `KeyRepeat`, which winit fills in — its
/// `node_activation_held` latch is now only the fallback for a backend that
/// cannot tell (issue #463).
pub(super) fn try_keyboard_activation(event: &web_sys::KeyboardEvent, key: &str) -> bool {
    if !activation::key_activates(key)
        || event.ctrl_key()
        || event.meta_key()
        || event.is_composing()
    {
        return false;
    }
    let Some(target) = event
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    else {
        return false;
    };
    // The focused element itself, in an `HtmlView`'s shadow root too
    // (#2357); its handler is found from the retargeted `target`.
    let el = deep_target(event).unwrap_or_else(|| target.clone());
    if !el
        .matches(activation::ACTIVATABLE_SELECTOR)
        .unwrap_or(false)
        || in_text_control(&el)
    {
        return false;
    }
    if let Some(native) = activation::native_activation_selector(key)
        && el.matches(native).unwrap_or(false)
    {
        return false;
    }
    if event.repeat() {
        return nearest_live_rid(&target).is_some();
    }
    dispatch_activation(&target, &el, None, modifiers_from_key_event(event)).is_some()
}
