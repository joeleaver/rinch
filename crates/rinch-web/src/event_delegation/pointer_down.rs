//! The `pointerdown` delegate.

use super::*;

/// Install the bubble-phase `pointerdown` delegate.
pub(super) fn install_pointerdown(browser_doc: &web_sys::Document) {
    let browser_doc_for_click = browser_doc.clone();

    // Pointerdown delegation: find nearest [data-rid] ancestor and dispatch.
    // We use pointerdown (not click) so drag operations (sliders, element DnD)
    // can begin tracking movement immediately, on mouse and touch alike.
    let pointerdown_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // Registered by hand, so the cast wasm-bindgen makes into a typed
        // closure parameter was unchecked here too — see the keydown listener
        // below. A plain `Event` or a `MouseEvent` named "pointerdown" bubbling
        // from an element read `undefined` for `pointerType` and threw the same
        // TypeError. Not a pointer event, not a press: the capture-phase
        // pointerdown listeners registered through `add_capture` already ignore
        // it, and so does this.
        let Some(event) = event.dyn_ref::<web_sys::PointerEvent>() else {
            return;
        };
        // A drag is owned by a single pointer. A *primary* pointerdown means no
        // primary contact is currently down, so any drag still recorded is stale
        // — its pointerup/pointercancel was missed (e.g. a dropped mobile
        // system-gesture interruption, or the source removed mid-drag). Clear it
        // and proceed, so a stuck drag can't wedge all pointer input (the guarded
        // pointerdown + owns-gated move/up would otherwise leave no recovery path
        // on a touch device). A *secondary* (non-primary) pointerdown is a
        // concurrent finger during a live drag: ignore it so it neither starts a
        // second DnD nor disturbs the owning one.
        if WEB_DRAG.with(|d| d.borrow().is_some()) {
            if event.is_primary() {
                cancel_web_drag();
            } else {
                return;
            }
        }

        // A fresh primary pointerdown supersedes any deferred click whose pointerup
        // was missed (e.g. a dropped release), so a stale tap can't fire later.
        if event.is_primary() {
            clear_pending_click();
            clear_pending_press_focus();
        }

        if let Some(target) = event.target()
            && let Ok(el) = target.dyn_into::<web_sys::Element>()
        {
            // `data-nofocus`: this press takes the click but not the keyboard
            // (issue #312). `preventDefault()` on the pointerdown suppresses the
            // browser's own focus change — the mechanism the desktop backend's
            // claim walk now mirrors, and the one an editor toolbar has always
            // needed here too: a `<button>` in a browser is focusable by
            // default, so pressing Bold blurs the editor it acts on and the
            // selection the command reads is gone.
            //
            // `data-rid` dispatch happens below in this same listener, so the
            // click is unaffected. Matched with `closest`, so a whole toolbar
            // can carry the attribute once — the same "anywhere on the
            // ancestor chain" rule desktop applies. The `:not(…"false" i)` is
            // the boolean-attribute rule desktop's `node_is_nofocus` applies:
            // present means on whatever the value, and only the explicit
            // `"false"` (any case) opts out.
            //
            // A text field *inside* the region still focuses (issue #1579), as
            // on desktop, whose claim walk meets the field before the region:
            // the press is left alone when the nearest focusable on its chain
            // is a form control or editable content strictly below the region.
            // One above it, or the region itself, does not count, nor does a
            // disabled one, which takes no focus (#3980).
            if let Some(region) = el
                .closest("[data-nofocus]:not([data-nofocus=\"false\" i])")
                .ok()
                .flatten()
            {
                let field_inside = el
                    .closest(&format!(":is({PRESS_FOCUSABLE_SELECTOR}):not(:disabled)"))
                    .ok()
                    .flatten()
                    .is_some_and(|t| {
                        !t.is_same_node(Some(&region))
                            && region.contains(Some(&t))
                            && is_left_to_browser(&t)
                    });
                if !field_inside {
                    event.prevent_default();
                }
            }

            // Clear render surface focus if click is outside any surface
            if rinch::render_surface::focused_surface_id().is_some()
                && el.closest("[data-render-surface]").ok().flatten().is_none()
            {
                rinch::render_surface::set_focused_surface(None);
            }

            const DRAGGABLE: &str = "[draggable=\"true\"]";
            let pressed_draggable = el.closest(DRAGGABLE).ok().flatten();

            // Additive: fire data-onmousedown before the click dispatch below,
            // matching DOM order (down precedes click) and the desktop arm.
            dispatch_mouse_attr(&el, "data-onmousedown", event);

            // Element drag-and-drop: a pointerdown on a `draggable="true"` element
            // starts a pending drag (primary pointer only). Its click is deferred
            // to pointerup (and fires only if the drag never activates), matching
            // the desktop backend. A mouse arms on the movement threshold; a
            // touch/pen arms on a long-press hold (see the drag_machine module).
            //
            // A draggable that `data-onmousedown` just took out still counts:
            // what replaced it is dragged (`activate_web_drag`, #3980).
            let drag_source = pressed_draggable
                .filter(|s| !s.is_connected() || s.matches(DRAGGABLE).unwrap_or(false))
                .or_else(|| el.closest(DRAGGABLE).ok().flatten());
            if let Some(source) = &drag_source
                && event.is_primary()
            {
                mark_gesture_acted();
                let kind = PointerKind::from_type(&event.pointer_type());
                WEB_DRAG.with(|d| {
                    *d.borrow_mut() = Some(WebDragState {
                        source: source.clone(),
                        pressed: el.clone(),
                        pointer_id: event.pointer_id(),
                        kind,
                        start_x: event.client_x() as f32,
                        start_y: event.client_y() as f32,
                        cursor: (event.client_x() as f32, event.client_y() as f32),
                        active: false,
                        over_target: None,
                        captured: false,
                        long_press_timer: None,
                        _long_press_closure: None,
                        saved_touch_action: None,
                    });
                });

                // Touch/pen: arm the long-press timer. A stationary hold past
                // TOUCH_LONG_PRESS_MS activates the drag; movement before then
                // abandons it to scroll (handled in the move path). The timer is a
                // no-op if the drag was already cancelled or activated by the time
                // it fires (activate_web_drag guards on the current state).
                if kind.uses_long_press()
                    && let Some(win) = web_sys::window()
                {
                    let timer_cb = Closure::wrap(Box::new(activate_web_drag) as Box<dyn FnMut()>);
                    if let Ok(handle) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                        timer_cb.as_ref().unchecked_ref(),
                        drag_machine::TOUCH_LONG_PRESS_MS,
                    ) {
                        WEB_DRAG.with(|d| {
                            if let Some(s) = d.borrow_mut().as_mut() {
                                s.long_press_timer = Some(handle);
                                s._long_press_closure = Some(timer_cb);
                            }
                        });
                    }
                }
            }

            // Click dispatch (data-rid fires on pointerdown). A `data-rid` is a
            // `click`, and a browser clicks for the primary button only (issue
            // #1093): a right or middle press runs none — except a backdrop's
            // (`BACKDROP_ATTRIBUTE`), because dismissing an overlay on a press
            // outside it is a `mousedown` of any button. A live contextmenu
            // handler in the ancestry still takes a right press first, as on
            // desktop; a stale one (#141) is no handler. A macOS
            // Control-click is a right press here (#3509): the browser sends
            // `contextmenu` for it and no `click`.
            // Draggable sources defer their click to pointerup (above).
            let context_press = crate::editor_input::is_context_press(event);
            let click_allowed = drag_source.is_none()
                && ((event.button() == 0 && !context_press)
                    || (nearest_live_rid(&el).is_some_and(|(rid_el, _)| {
                        rid_el
                            .get_attribute(events::BACKDROP_ATTRIBUTE)
                            .is_some_and(|v| rinch_core::dom::data_attr_is_on(&v))
                    }) && nearest_handler(&el, "data-oncontextmenu")
                        .filter(|(_, id)| events::has_click_handler(*id))
                        .is_none()));

            // Dispatch the click for the nearest [data-rid] (draggables defer to
            // pointerup above).
            if click_allowed {
                // Touch/pen taps on a scrollable-contained element defer their
                // click to pointerup, so a scroll drag over the element pans the
                // container instead of selecting a row on contact (see
                // PendingClick). A quick tap that never scrolls still fires, on
                // release. Mouse pointers, and elements with no scrollable
                // ancestor (buttons, sliders, standalone controls), keep the
                // eager pointerdown click — preserving press-to-drag arming.
                let kind = PointerKind::from_type(&event.pointer_type());
                let defer_to_up = kind.uses_long_press()
                    && nearest_live_rid(&el).is_some()
                    && has_scrollable_ancestor(&el);

                if defer_to_up {
                    mark_gesture_acted();
                    // Its focus waits for the same release
                    // ([`PendingPressFocus`]); a form control is the browser's.
                    let press_focus = if event.default_prevented() {
                        PressFocus::Untouched
                    } else {
                        press_focus_for(&el)
                    };
                    // Prevented as the press on contact is (`dispatch_click_at`),
                    // unless the browser is to focus a form control here (#1588).
                    // Without it Chrome sends its compatibility `mousedown` after
                    // the lift to whatever is under the finger by then — an
                    // overlay the handler opened — and that press blurs the field
                    // the overlay focused. It does not stop a pan: `touch-action`
                    // decides that, and a pan still ends in `pointercancel`.
                    if !matches!(press_focus, PressFocus::Browser) {
                        event.prevent_default();
                    }
                    if let PressFocus::Focus(target) = press_focus {
                        defer_press_focus(target, active_in(&el), event);
                    }
                    PENDING_CLICK.with(|c| {
                        *c.borrow_mut() = Some(PendingClick {
                            target: el.clone(),
                            pointer_id: event.pointer_id(),
                            start_x: event.client_x() as f32,
                            start_y: event.client_y() as f32,
                        });
                    });
                } else {
                    // The press's handlers are its root's code (#2811), and
                    // so is the `Drag` one arms; the pointer stream after it
                    // (move, up, cancel) is not marked, since a gesture may
                    // cross into another root.
                    let _root = crate::mark_event_root(event);
                    // A touch or pen `pointerdown` grants no user activation
                    // (its `pointerup` does): a handler that needs it — the
                    // file picker (#1771) — is told which pointer to wait for.
                    if kind.uses_long_press() {
                        events::set_press_without_activation(Some(event.pointer_id()));
                    }
                    dispatch_click_at(&el, &browser_doc_for_click, event);
                    events::set_press_without_activation(None);

                    // If that click armed a pointer-capture `Drag` (slider, panel,
                    // resize handle — started from the handler via `Drag::start()`),
                    // capture the pointer on the element so touch/pen moves keep
                    // tracking on it and the pointermove handler's `preventDefault`
                    // can stop the page from scrolling out from under the drag.
                    // Released on pointerup/pointercancel.
                    if rinch_core::Drag::is_active() {
                        let _ = el.set_pointer_capture(event.pointer_id());
                        DRAG_POINTER_CAPTURE
                            .with(|c| *c.borrow_mut() = Some((el.clone(), event.pointer_id())));
                    }
                }
            }
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback(
            "pointerdown",
            pointerdown_closure.as_ref().unchecked_ref(),
        )
        .unwrap();
    pointerdown_closure.forget();
}
