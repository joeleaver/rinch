//! The `pointermove`, `pointerout`, `pointerup` and `pointercancel` delegates.

use super::*;

/// Install the pointer delegates that follow a press.
pub(super) fn install_pointer_tracking(browser_doc: &web_sys::Document) {
    // Pointermove delegation: feed active drag operations.
    let pointermove_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // Not a pointer event, not a move (issue #811; see `pointerup`). A
        // plain `Event` read `buttons` as 0 and healed a live `Drag` through
        // `on_cancel`, as though its release had been swallowed.
        let Some(event) = event.dyn_ref::<web_sys::PointerEvent>() else {
            return;
        };
        // Tell the pointer-capture `Drag` whether the primary contact is still
        // down. `buttons & 1 == 0` on a move means the release that should have
        // ended the drag was swallowed (a native context menu, a print dialog,
        // the pointer leaving a non-capturing surface), and the drag heals
        // itself through `on_cancel` rather than following the cursor for the
        // rest of the session (issue #189). Same condition WEB_DRAG has always
        // self-healed on, now shared by both drag machines.
        let released = drag_machine::primary_released(event.buttons());
        if released {
            // Whatever the heal finds, no pointer capture taken for a `Drag`
            // outlives the contact that justified it. Idempotent, so the
            // ordinary hover moves that also land here cost a `None` take.
            release_drag_pointer_capture();
        }
        let (drag_active, _) = rinch_core::update_drag_with_button(
            event.client_x() as f32,
            event.client_y() as f32,
            if released {
                rinch_core::PrimaryButton::Up
            } else {
                rinch_core::PrimaryButton::Down
            },
        );
        if drag_active {
            event.prevent_default();
        }

        if let Some(el) = pointer_hit_element(event) {
            dispatch_mouse_attr(&el, "data-onmousemove", event);

            // Element drag-and-drop: if a drag is pending/active, advance it and
            // skip hover — an active drag owns the move (mirrors desktop). A live
            // captured touch/pen drag asks us to block the browser's scroll.
            if WEB_DRAG.with(|d| d.borrow().is_some()) {
                if handle_web_pointer_move(event) {
                    event.prevent_default();
                }
                return;
            }

            // Deferred (touch/pen) click: once the owning contact travels past the
            // scroll slop the gesture is a scroll, not a tap — abandon the click so
            // the browser pans and no selection fires on release.
            let pending = PENDING_CLICK.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|p| (p.pointer_id, p.start_x, p.start_y))
            });
            if let Some((pid, sx, sy)) = pending
                && pid == event.pointer_id()
                && drag_machine::pending_click_is_scroll(
                    event.client_x() as f32 - sx,
                    event.client_y() as f32 - sy,
                )
            {
                clear_pending_click();
            }
            // The same slop ends a pending touch focus: the press is a pan. Not
            // while a pointer-capture `Drag` holds the contact (a slider
            // dragged by a finger does not pan the page).
            let focus_pending = pending_press_focus_origin();
            if let Some((pid, sx, sy)) = focus_pending
                && pid == event.pointer_id()
                && !drag_active
                && drag_machine::pending_click_is_scroll(
                    event.client_x() as f32 - sx,
                    event.client_y() as f32 - sy,
                )
            {
                clear_pending_press_focus();
            }

            // Hover: the DOM's mouseenter/mouseleave over the handler
            // elements holding the pointer (#2671).
            update_hover_chain(Some(&el));
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback(
            "pointermove",
            pointermove_closure.as_ref().unchecked_ref(),
        )
        .unwrap();
    pointermove_closure.forget();

    // The mouse leaving the document (the window, or into a frame): a
    // `pointerout` that goes to no element of this document. Everything the
    // pointer was over hears its leave, as Chrome fires `mouseleave` there
    // and as desktop does on `PointerLeft` (#2672). A `pointerout` to
    // another element of the page is only a move, which the `pointermove`
    // after it settles. A touch or pen contact's `pointerout` on lifting is
    // not a mouse leaving: its hover is left as it was.
    let pointerout_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        let Some(event) = event.dyn_ref::<web_sys::PointerEvent>() else {
            return;
        };
        if event.pointer_type() != "mouse" || event.related_target().is_some() {
            return;
        }
        update_hover_chain(None);
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback("pointerout", pointerout_closure.as_ref().unchecked_ref())
        .unwrap();
    pointerout_closure.forget();

    // Pointerup delegation: stop active drag operations and fire data-onmouseup.
    let browser_doc_for_up = browser_doc.clone();
    let pointerup_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // Registered by hand, so a typed closure parameter here was cast
        // unchecked (see the keydown listener). A plain `Event("pointerup")`
        // from page script read `clientX`/`clientY` as `undefined`: release
        // glue coerced them to 0 and committed a live `Drag` through
        // `on_end(0, 0)`, debug glue threw (issue #811). A `MouseEvent` under
        // that name would commit at whatever position it carried. Only a
        // pointer release ends a pointer gesture.
        let Some(event) = event.dyn_ref::<web_sys::PointerEvent>() else {
            return;
        };
        // Finish (not cancel) any pointer-capture Drag so its `on_end` fires with
        // the release position. Desktop ends it on the release of the button
        // that armed it (`finish_drag_for_button`, issue #1087); a browser's
        // `pointerup` fires only once every button is up, so `finish_drag` is
        // the same rule here. A no-op when no drag is active. pointercancel
        // still uses `Drag::cancel()` (no commit).
        rinch_core::finish_drag(event.client_x() as f32, event.client_y() as f32);
        release_drag_pointer_capture();
        if let Some(el) = pointer_hit_element(event) {
            dispatch_mouse_attr(&el, "data-onmouseup", event);
        }

        // Element drag-and-drop: only the owning pointer finishes the drag (a
        // secondary finger lifting must not end it). Finish drop/dragend, or fire
        // the click deferred when this draggable's pointerdown started a pending
        // drag (a tap that never activated).
        let owns = WEB_DRAG.with(|d| {
            d.borrow()
                .as_ref()
                .is_some_and(|s| s.pointer_id == event.pointer_id())
        });
        if owns && let Some(mut state) = WEB_DRAG.with(|d| d.borrow_mut().take()) {
            clear_long_press_timer(&mut state);
            release_capture_and_scroll(&mut state);
            if state.active {
                let x = event.client_x() as f32;
                let y = event.client_y() as f32;
                finish_active_drag(&state, x, y, true);
            } else {
                // Never activated (a quick tap / sub-threshold press) — a click
                // on what was pressed, which only the primary button makes
                // (issue #1093), as on the pointerdown path. Desktop clicks at
                // the press point (#2133): the pressed element, or, when a
                // re-render took it out of the document, whatever is at that
                // point now. Not a macOS Control-click (#3509), which
                // clicks nothing.
                if event.button() == 0 && !crate::editor_input::is_context_press(event) {
                    let target = if state.pressed.is_connected() {
                        Some(state.pressed.clone())
                    } else {
                        element_from_point(state.start_x, state.start_y)
                    };
                    if let Some(target) = target {
                        // The click is the pressed root's code (#2811); the
                        // rest of the release is no root's.
                        let _root = crate::root_doc_of(Some(target.as_ref()))
                            .map(rinch_core::push_dispatching_doc);
                        dispatch_click_at(&target, &browser_doc_for_up, event);
                    }
                }
            }
        }

        // A touch/pen press that ended without a pan: make the focus move it
        // held back ([`PendingPressFocus`]), before a deferred click's handler
        // runs, as a mouse press focuses before its handler.
        apply_pending_press_focus(event);

        // A deferred (touch/pen) tap on a scrollable-contained element that never
        // became a scroll: fire its click now, on release, matching the browser's
        // native click timing. Only the owning pointer fires it.
        let deferred = PENDING_CLICK.with(|c| {
            let mut b = c.borrow_mut();
            match b.as_ref() {
                Some(p) if p.pointer_id == event.pointer_id() => b.take().map(|p| p.target),
                _ => None,
            }
        });
        if let Some(target) = deferred {
            {
                // The tap's click is its root's code (#2811); the drag end
                // below is no root's, so a drag the handler armed ends.
                let _root =
                    crate::root_doc_of(Some(target.as_ref())).map(rinch_core::push_dispatching_doc);
                dispatch_click_at(&target, &browser_doc_for_up, event);
            }
            // A `Drag` the handler armed has already seen its release: end it
            // here, at the release, rather than leave it following a finger
            // that has lifted. A control that drags wants `touch-action: none`,
            // which keeps its click on contact (`has_scrollable_ancestor`).
            rinch_core::finish_drag(event.client_x() as f32, event.client_y() as f32);
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback("pointerup", pointerup_closure.as_ref().unchecked_ref())
        .unwrap();
    pointerup_closure.forget();

    // Pointercancel delegation: the browser took the pointer away (e.g. a system
    // gesture, or scrolling won out). Cancel the owning drag like Escape — an
    // active drag fires dragend, a pending one is just cleared — and release any
    // slider drag too.
    let pointercancel_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // Not a pointer event: nothing took a pointer away (issue #811).
        let Some(event) = event.dyn_ref::<web_sys::PointerEvent>() else {
            return;
        };
        let owns = WEB_DRAG.with(|d| {
            d.borrow()
                .as_ref()
                .is_some_and(|s| s.pointer_id == event.pointer_id())
        });
        if owns {
            cancel_web_drag();
        }
        // Scrolling won out (or a system gesture stole the contact): drop any
        // deferred click so it doesn't fire when the pointer is taken away.
        clear_pending_click();
        clear_pending_press_focus();
        rinch_core::Drag::cancel();
        release_drag_pointer_capture();
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback(
            "pointercancel",
            pointercancel_closure.as_ref().unchecked_ref(),
        )
        .unwrap();
    pointercancel_closure.forget();
}
