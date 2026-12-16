//! The `click`, `auxclick` and `dragstart` delegates.

use super::*;

/// Install the `click` delegate.
pub(super) fn install_click(browser_doc: &web_sys::Document) {
    // Click delegation (issue #240): the browser's *own* click is what
    // keyboard activation of a native control produces — Enter/Space on a
    // focused <button>, Enter on <a href>, Space on a checkbox — and what
    // assistive technology and `element.click()` dispatch. None of those has
    // a pointerdown behind it (Chromium's AT click does, and dispatches from
    // it like a mouse press), so `data-rid` never fired for them. A click
    // that belongs to a pointer gesture is the duplicate of the pointerdown
    // dispatch and is suppressed (see POINTER_GESTURE) — when that pointerdown
    // acted at all (GESTURE_ACTED, issue #272). No `prevent_default`
    // here: it would cancel link navigation, the label→control toggle and
    // native form submit for keyboard users only.
    let click_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // This root's code (#2811): see `crate::mark_event_root`.
        let _root = crate::mark_event_root(&event);
        // Deliberately NOT narrowed to `MouseEvent` (issue #811): a plain
        // `Event("click")` from page script or automation activates a
        // `data-rid` element, as an untrusted click always has here (#240).
        // It carries no position and no modifiers, so it is read as the
        // pointer-less click it is — the element's centre, nothing held —
        // rather than through `MouseEvent` getters that read `undefined`
        // (a throw under wasm-bindgen's debug glue).
        let mouse = event.dyn_ref::<web_sys::MouseEvent>();
        let trusted = event.is_trusted() || FORCE_TRUSTED.with(|t| t.get());
        let acted_gesture = POINTER_GESTURE.with(|p| p.get()) && GESTURE_ACTED.with(|a| a.get());
        let target_el = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        // A checkbox or radio whose state rinch writes is the handler's to
        // change, not the click's (issue #3169): undo the toggle the browser
        // made before this listener, whether the click dispatches below or is
        // suppressed as the press's duplicate.
        if let Some(el) = &target_el {
            checkable::undo_native_toggle(el);
        }
        // A link inside an element that claims its links (`data-claim-links`,
        // `HtmlView`) is the app's to follow: the browser never navigates
        // the app's own tab to it, whatever input clicked it.
        let deep_el = deep_target(&event);
        if deep_el
            .as_ref()
            .is_some_and(|el| claimed_link(el).is_some())
        {
            event.prevent_default();
        }
        if !activation::click_should_dispatch(acted_gesture, trusted)
            // A `<label>`'s forwarded click reaching a handler the press did
            // not run is the label's activation of its control, not the
            // press's duplicate (issue #2033): it dispatches, once.
            && !target_el.as_ref().is_some_and(is_new_label_forward)
        {
            // The gesture's trailing click: the interaction is over once this
            // task ends. A `<label>`'s forwarded click (a second trusted click,
            // at the control) is dispatched synchronously inside this task and
            // is still suppressed when it reaches a handler the press already
            // ran; an assistive-technology click after it is not.
            // A prevented click's label forwards nothing (the listener is on
            // the document's bubble phase, after the label's own listeners).
            if let Some(el) = &target_el
                && !event.default_prevented()
            {
                note_gesture_label_forward(el);
            }
            schedule_gesture_end(0);
            return;
        }
        if let Some(el) = target_el
            // The editor and a render surface consume their own pointer
            // input (each stops an in-target pointerdown before the generic
            // delegation), so a click inside either must not reach an
            // enclosing clickable — by any input device. (A pointer-less
            // click there — assistive technology, `element.click()` — would
            // otherwise activate what the mouse cannot.) A node view's
            // component inside an editor is not the editor's: its own
            // clickables activate as anywhere else.
            && el.closest("[data-render-surface]").ok().flatten().is_none()
            && editor_owning(&el).is_none()
        {
            // The click a `<label>` forwards to its control after its own
            // click dispatched in this task (a pointer-less activation of the
            // label: AT, `label.click()`) is the same interaction — see
            // LABEL_FORWARD.
            if let Some(pending) = LABEL_FORWARD.with(|l| l.get())
                && el.matches(LABELABLE_SELECTOR).unwrap_or(false)
                && nearest_live_rid(&el).is_some_and(|(_, rid)| rid == pending)
            {
                return;
            }
            // A synthesised click (keyboard, AT, label activation) carries
            // `detail == 0` and `clientX = clientY = 0`: activate at the
            // element's centre. A real pointer position is kept.
            let cursor = mouse
                .filter(|m| m.detail() != 0)
                .map(|m| (m.client_x() as f32, m.client_y() as f32));
            let modifiers = mouse.map(modifiers_from_event).unwrap_or_default();
            let deep = deep_el.unwrap_or_else(|| el.clone());
            if let Some(rid) = dispatch_activation(&el, &deep, cursor, modifiers)
                && el.closest("label").ok().flatten().is_some()
            {
                LABEL_FORWARD.with(|l| l.set(Some(rid)));
                after_task(0, || LABEL_FORWARD.with(|l| l.set(None)));
            }
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback("click", click_closure.as_ref().unchecked_ref())
        .unwrap();
    click_closure.forget();
}

/// Install the `auxclick` delegate.
pub(super) fn install_auxclick(browser_doc: &web_sys::Document) {
    // A middle click on a claimed link (`data-claim-links`) opens it in a new
    // tab, with no `click` at all: it is cancelled, and handed to the handler
    // around it as a click with `MouseButton::Middle` and the link in
    // `click_link`, so the app decides (and can tell it from a plain click).
    let auxclick_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // This root's code (#2811): see `crate::mark_event_root`.
        let _root = crate::mark_event_root(&event);
        let Some(mouse) = event.dyn_ref::<web_sys::MouseEvent>() else {
            return;
        };
        let Some(el) = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let deep = deep_target(&event).unwrap_or_else(|| el.clone());
        if claimed_link(&deep).is_none() {
            return;
        }
        event.prevent_default();
        if mouse.button() != 1 {
            return;
        }
        if let Some((rid_el, rid)) = nearest_live_rid(&el) {
            set_click_context_for(
                &rid_el,
                Some((mouse.client_x() as f32, mouse.client_y() as f32)),
                events::TextHitInfo::default(),
                events::MouseButton::Middle,
                modifiers_from_event(mouse),
            );
            events::set_click_link(link_in(&deep, &rid_el));
            dispatch_rid(rid);
            events::set_click_link(None);
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback("auxclick", auxclick_closure.as_ref().unchecked_ref())
        .unwrap();
    auxclick_closure.forget();
}

/// Install the `dragstart` delegate.
pub(super) fn install_dragstart(browser_doc: &web_sys::Document) {
    // Suppress the browser's native HTML5 drag for rinch draggables: the element
    // drag-and-drop above is synthesized from pointer events, and a native drag
    // would otherwise hijack the gesture (suppressing pointermove/pointerup).
    // Preventing the default on `dragstart` cancels the native drag so the pointer
    // events keep flowing. (This is the browser's own `dragstart` event for
    // images/text/links — unrelated to our `data-ondragstart` handler attribute.)
    let dragstart_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        if let Some(target) = event.target()
            && let Ok(el) = target.dyn_into::<web_sys::Element>()
            && (el.closest("[draggable=\"true\"]").ok().flatten().is_some()
                // A claimed link dragged to the tab bar would open it.
                || deep_target(&event).is_some_and(|d| claimed_link_menu_blocked(&d)))
        {
            event.prevent_default();
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback("dragstart", dragstart_closure.as_ref().unchecked_ref())
        .unwrap();
    dragstart_closure.forget();
}
