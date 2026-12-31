//! The form-value (`input`, `change`), IME composition and focus delegates.

use super::*;

/// Install the form-value, composition and focus listeners.
pub(super) fn install_form_and_focus(browser_doc: &web_sys::Document) {
    // Input delegation: find [data-oninput] on the target or ancestors.
    let browser_doc2 = browser_doc.clone();
    let input_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // This root's code (#2811): see `crate::mark_event_root`.
        let _root = crate::mark_event_root(&event);
        if let Some(target) = event.target()
            && let Some(value) = form_control_value(&target)
        {
            dispatch_form_value_attr(&target, "data-oninput", value);
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc2
        .add_event_listener_with_callback("input", input_closure.as_ref().unchecked_ref())
        .unwrap();
    input_closure.forget();

    // Focus-gesture baseline (issue #226): `focusin` (which, unlike `focus`,
    // bubbles to the document) snapshots the control's value at the start of
    // each focus session so the keydown Enter branch can implement
    // only-if-modified commit semantics, and clears the committed-value
    // bookkeeping left over from the previous session.
    let browser_doc_focusin = browser_doc.clone();
    let focusin_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        if let Some(target) = event.target()
            && let Some(value) = form_control_value(&target)
            && let Ok(el) = target.dyn_into::<web_sys::Element>()
        {
            set_expando(&el, FOCUS_VALUE_PROP, &JsValue::from_str(&value));
            set_expando(&el, COMMITTED_VALUE_PROP, &JsValue::UNDEFINED);
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc_focusin
        .add_event_listener_with_callback("focusin", focusin_closure.as_ref().unchecked_ref())
        .unwrap();
    focusin_closure.forget();

    // IME composition bookkeeping for programmatic value writes (issue #238).
    // A native `<input>`/`<textarea>` has no composition state of its own
    // (only the editor's capture textarea tracks one), so flag the control
    // for the composition's duration: `WebDocument`'s `value` sync defers a
    // write while the flag is set — `.value =` mid-composition would move
    // the caret under the composition — and the flush at `compositionend`
    // applies the last deferred write. Capture phase, ahead of any consumer
    // that stops propagation.
    add_capture(
        browser_doc,
        "compositionstart",
        |event: web_sys::CompositionEvent| {
            if let Some(el) = event
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            {
                set_expando(&el, COMPOSING_PROP, &JsValue::TRUE);
            }
        },
    );
    add_capture(
        browser_doc,
        "compositionend",
        |event: web_sys::CompositionEvent| {
            if let Some(el) = event
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            {
                set_expando(&el, COMPOSING_PROP, &JsValue::UNDEFINED);
                flush_deferred_value(&el);
            }
        },
    );
    // Failsafe: a composition cannot outlive the control's focus, but a
    // `compositionend` is not guaranteed to arrive (a control detached and
    // re-inserted mid-composition by a keyed list move, some engines' blur).
    // A stuck flag would silently swallow every later value write into the
    // pending slot, so clear it — and apply whatever it parked — at focusout.
    add_capture(browser_doc, "focusout", |event: web_sys::FocusEvent| {
        if let Some(el) = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        {
            set_expando(&el, COMPOSING_PROP, &JsValue::UNDEFINED);
            flush_deferred_value(&el);
        }
    });

    // Focus moved (issue #434): a popup that owns the keyboard while focus is
    // inside it (`push_key_handler`, the `Select` list) closes once focus has
    // left it. `focusin` names the new focus; a `focusout` with no
    // `relatedTarget` is focus going nowhere (a click on the page background),
    // for which no `focusin` follows. The window losing focus fires one too, but
    // `activeElement` is unchanged while it runs, so it closes nothing; the
    // `window` `blur` listener below does that (#1171).
    // A `focusout`
    // that does have one is followed by that element's `focusin`, and asking
    // then would see the transient `<body>` in between. Document key 0: this
    // listener serves every island on the page, and an unmarked key reaches
    // every entry.
    unfocused_press::install(browser_doc);
    add_capture(browser_doc, "focusin", |_event: web_sys::FocusEvent| {
        unfocused_press::focus_taken();
        rinch_core::notify_focus_moved(0);
    });
    add_capture(browser_doc, "focusout", |event: web_sys::FocusEvent| {
        if event.related_target().is_none() {
            unfocused_press::focus_fell();
            rinch_core::notify_focus_moved(0);
        }
    });
    // An element's own focus events (issue #2731): `onfocus` / `onblur` on
    // the event's target alone (the browser's `focus` / `blur` do not bubble,
    // so a capture listener on the document is what sees them), `onfocusin` /
    // `onfocusout` on the target and every ancestor, nearest first. The
    // browser decides when and in what order they fire — `blur` before
    // `focus`, nothing while the window lacks the keyboard, `blur` and `focus`
    // again as the window loses and regains it — which is the rule the
    // desktop runtime is written to (`RinchApp::fire_focus_events`).
    for (name, attr, bubbles) in [
        ("focus", "data-onfocus", false),
        ("blur", "data-onblur", false),
        ("focusin", "data-onfocusin", true),
        ("focusout", "data-onfocusout", true),
    ] {
        add_capture(browser_doc, name, move |event: web_sys::FocusEvent| {
            let _root = crate::mark_event_root(&event);
            dispatch_focus_attr(&event, attr, bubbles);
        });
    }
    // The window losing the keyboard (#1171): a native `<select>`'s popup
    // closes then, and so does Mantine's `Select` dropdown, though the focused
    // element stays focused. A capture listener on `window` also sees every
    // element's `blur` on its way down, so only the event aimed at `window`
    // itself (the at-target phase) counts.
    if let Some(win) = web_sys::window() {
        let target: web_sys::EventTarget = win.into();
        add_capture_on(&target, "blur", |event: web_sys::Event| {
            if event.event_phase() == web_sys::Event::AT_TARGET {
                rinch_core::notify_window_blurred(0);
            }
        });
    }

    // Change delegation (issue #226): find [data-onchange] on the target or
    // ancestors. The browser fires `change` exactly at the commit boundary the
    // attribute promises — blur after modification, Enter, a <select> pick —
    // with its own only-if-modified bookkeeping, so the native event is simply
    // delegated (desktop's rule is written to match the browser). `change`
    // bubbles, so one document-level listener covers every control. One
    // exception: when Enter hit a [data-onsubmit] ancestor, its
    // preventDefault suppressed the browser's change-on-Enter, so the keydown
    // branch above delivered the commit itself — a later native `change`
    // repeating that exact value is the browser's deferred duplicate and is
    // skipped.
    let browser_doc_change = browser_doc.clone();
    let change_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // This root's code (#2811): see `crate::mark_event_root`.
        let _root = crate::mark_event_root(&event);
        if let Some(target) = event.target()
            && let Some(value) = form_control_value(&target)
            && let Ok(el) = target.clone().dyn_into::<web_sys::Element>()
        {
            // A checkbox's or radio's native `change` is always a toggle the
            // user just made: Enter never toggles one, so the browser raises
            // no deferred duplicate of an Enter commit to skip, and the value
            // it reports ("true"/"false") repeats whenever the app moved the
            // box in between (issue #3169).
            if !checkable::is_checkable(&el)
                && get_expando_string(&el, COMMITTED_VALUE_PROP).as_deref() == Some(value.as_str())
            {
                // The browser's deferred duplicate of the Enter commit we
                // already delivered — skip it.
                return;
            }
            if dispatch_form_value_attr(&target, "data-onchange", value.clone()) {
                // Keep the bookkeeping coherent when several commits happen
                // within one focus session (Enter, more typing, blur).
                set_expando(&el, COMMITTED_VALUE_PROP, &JsValue::from_str(&value));
            }
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc_change
        .add_event_listener_with_callback("change", change_closure.as_ref().unchecked_ref())
        .unwrap();
    change_closure.forget();
}
