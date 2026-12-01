//! Input after a menu cycle, and what keeps the browser's own menu.

use super::*;

// ── The mirror survives ─────────────────────────────────────────────────────

/// A soft keyboard and an IME edit the textarea and are reconciled by diffing
/// it against what the editor last wrote there. After a menu cycle that
/// mirror must be the caret's block again, or a composition commit would be
/// diffed against the sentinel. Kills: ending the cycle without re-syncing.
#[page_test]
fn an_ime_composition_after_a_menu_cycle_still_lands_in_the_document() {
    let f = Fixture::mount();
    let at = f.point(0, 7);
    f.focus_at(at);
    f.right_press(at);
    // The caret after "Hello", set while the cycle is still live: ending it
    // must mirror where the caret IS, not where the press put it.
    f.handle.set_selection(Selection::cursor(Pos(6)));
    keydown(&f.capture(), "Escape");

    let ta = f.capture();
    assert_eq!(
        ta.value(),
        "Hello world one",
        "positive control: the mirror is the caret's block"
    );
    let caret = selection_span(&ta).0;
    assert_eq!(
        caret, 5,
        "precondition: the caret is mirrored after \"Hello\""
    );
    // The IME's commit: it rewrites the field, then `compositionend` says what it composed.
    composition(&ta, "compositionstart", "");
    let mut value = ta.value();
    value.insert(caret as usize, 'ö');
    ta.set_value(&value);
    composition(&ta, "compositionend", "ö");

    assert_eq!(f.text(), "Helloö world one|Second paragraph here");
    f.teardown();
}

/// A `beforeinput` from a soft keyboard after a menu cycle inserts at the
/// editor's caret, and the mirror follows.
#[page_test]
fn soft_keyboard_typing_after_a_menu_cycle_still_lands_in_the_document() {
    let f = Fixture::mount();
    let at = f.point(1, 6); // after "Second"
    f.focus_at(at);
    f.right_press(at);
    keydown(&f.capture(), "Escape");

    let ta = f.capture();
    let init = web_sys::InputEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_input_type("insertText");
    init.set_data(Some("!"));
    let ev = web_sys::InputEvent::new_with_event_init_dict("beforeinput", &init).unwrap();
    ta.dispatch_event(&ev).unwrap();

    assert_eq!(f.text(), "Hello world one|Second! paragraph here");
    assert_eq!(
        ta.value(),
        "Second! paragraph here",
        "the mirror follows the edit"
    );
    f.teardown();
}

// ── An app's own menu wins ──────────────────────────────────────────────────

/// An editor inside an element carrying a live `data-oncontextmenu` gets the
/// app's menu, as every other element under that handler does: the textarea
/// stays where it is, the `contextmenu` reaches the handler and is prevented.
/// Kills: parking regardless of an app handler.
#[page_test]
fn an_apps_context_menu_handler_wins_over_the_editing_menu() {
    let f = Fixture::mount_with(true);
    let at = f.point(0, 8);
    f.focus_at(at);
    let (ev, tag) = f.right_press(at);

    assert_ne!(
        tag, "TEXTAREA",
        "the textarea is not parked under an app handler"
    );
    assert!(
        ev.default_prevented(),
        "the app's handler suppresses the browser's menu"
    );
    assert_eq!(f.app_menu.get(), 1, "and is dispatched");
    f.teardown();
}

// ── Touch ───────────────────────────────────────────────────────────────────

/// The right-press path must not disturb the touch tap-to-focus path: a touch
/// contact that goes down and comes up still focuses the editor.
#[page_test]
fn a_touch_tap_still_focuses_the_editor() {
    let f = Fixture::mount();
    let at = f.point(1, 2);
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_type("touch");
    init.set_pointer_id(7);
    init.set_is_primary(true);
    init.set_client_x(at.0 as i32);
    init.set_client_y(at.1 as i32);
    let target = under(at.0, at.1);
    let down = web_sys::PointerEvent::new_with_event_init_dict("pointerdown", &init).unwrap();
    target.dispatch_event(&down).unwrap();
    let up = web_sys::PointerEvent::new_with_event_init_dict("pointerup", &init).unwrap();
    target.dispatch_event(&up).unwrap();

    let ta = f.capture();
    assert!(
        document().active_element().as_deref() == Some(ta.as_ref()),
        "a tap focuses the capture textarea"
    );
    let head = f.handle.selection().head().0;
    assert!(
        (20..=21).contains(&head),
        "the caret lands at the tap, got {head}"
    );
    f.teardown();
}

// ── The page-wide suppression flag ──────────────────────────────────────────

/// With `set_suppress_native_context_menu(true)` the page takes the browser's
/// menu away everywhere — except in an editing context (issue #812), which the
/// parked textarea is. So the editor keeps its editing menu under the flag,
/// while the same right press on the editor's surface without the textarea
/// under it would be suppressed. Kills: a carve-out keyed on anything but the
/// event's target; parking after the delegation has already answered.
#[page_test]
fn with_the_flag_on_the_parked_textarea_keeps_the_browsers_menu() {
    let f = Fixture::mount();
    let at = f.point(0, 8);
    f.focus_at(at);
    rinch_web::set_suppress_native_context_menu(true);

    // Positive control: with the flag on, a contextmenu at the editor's surface
    // itself (nothing parked) is suppressed.
    let surface = under(at.0, at.1);
    assert!(!is_capture(&surface));
    let ev = mouse_on(&surface, "contextmenu", at.0, at.1, 2);
    assert!(
        ev.default_prevented(),
        "the flag suppresses the menu on the plain surface"
    );

    let (ev, tag) = f.right_press(at);
    assert_eq!(tag, "TEXTAREA");
    assert!(
        !ev.default_prevented(),
        "the parked textarea is an editing context: the browser's menu stays"
    );
    f.teardown();
}
