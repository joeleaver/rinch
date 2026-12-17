//! The Tab order, the pointer claim, the edit path and read-only fields.

use super::*;

// ── 1. the Tab order ────────────────────────────────────────────────────────

/// The predicate in one assertion: only the enabled fields are Tab stops, and
/// the two disabled spellings are equally excluded.
#[test]
fn disabled_fields_are_not_tab_stops() {
    let (app, ids, _log) = mount_fixture();
    let order = app.collect_focusable_nodes();

    assert!(
        order.contains(&ids.plain),
        "the ordinary field is a Tab stop"
    );
    assert!(
        order.contains(&ids.readonly),
        "read-only is not disabled — it stays reachable"
    );
    assert!(
        order.contains(&ids.readonly_false),
        "read-only of any spelling stays reachable"
    );
    assert!(
        order.contains(&ids.data_disabled_false),
        "`data-disabled=\"false\"` is rinch's own escape and still opts out"
    );
    assert!(
        !order.contains(&ids.disabled),
        "the HTML spelling the component library writes must exclude: {order:?}"
    );
    assert!(
        !order.contains(&ids.data_disabled),
        "the old spelling still excludes: {order:?}"
    );
    assert!(
        !order.contains(&ids.disabled_false),
        "`disabled=\"false\"` is disabled — HTML has no falsey spelling, and a \
         browser agrees (#612): {order:?}"
    );
}

/// Tab walks past the disabled field rather than landing on it.
#[test]
fn tab_skips_a_disabled_field() {
    let (mut app, ids, _log) = mount_fixture();

    key(&mut app, KeyCode::Tab, None);
    assert_eq!(app.focused_input_node_id, Some(ids.plain));
    key(&mut app, KeyCode::Tab, None);
    assert_eq!(
        app.focused_input_node_id,
        Some(ids.readonly),
        "the disabled field between them is not a stop"
    );
}

// ── 2. the pointer claim ────────────────────────────────────────────────────

/// A press on a disabled field takes no input claim — and, just as important,
/// does not fall through to whatever encloses it.
#[test]
fn clicking_a_disabled_field_claims_nothing() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.disabled);

    assert_eq!(app.focused_input_node_id, None);
    assert_eq!(app.focus_target, FocusTarget::None);
    assert!(app.focused_input_state.is_none());
}

/// A disabled control takes no DOM `:focus` either. It owns no keyboard, so a
/// focus ring on it would be the style lying about who does — and the ring is
/// what the `.rinch-text-input:focus` rule paints, so this is visible.
#[test]
fn clicking_a_disabled_field_paints_no_focus_ring() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.plain);
    assert_eq!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .interaction
            .focused_node,
        Some(ids.plain),
        "an enabled field does take DOM focus, so the assertion below means \
         something"
    );

    click_center(&mut app, ids.disabled);

    assert_eq!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .interaction
            .focused_node,
        None,
        "a press on a disabled control leaves :focus nowhere"
    );
}

/// The control it *should* claim, for contrast — so the test above is not
/// passing because the click machinery is broken in the fixture.
#[test]
fn clicking_an_enabled_field_still_claims_it() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.plain);

    assert_eq!(app.focused_input_node_id, Some(ids.plain));
}

// ── 3. the edit path — the leg that is easy to skip ─────────────────────────

/// The whole point of the third leg. Focus an enabled field, type into it,
/// then have it go disabled under the caret (a reactive `disabled` prop). The
/// focus-side guards have already run and cannot help; only an edit-time check
/// stops the next keystroke.
#[test]
fn a_field_that_goes_disabled_while_focused_stops_accepting_keys() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "ab");
    assert_eq!(focused_text(&app), "ab", "typing works while enabled");

    set_attr(&mut app, ids.plain, "disabled", Some(""));
    type_str(&mut app, "cd");

    assert_eq!(
        dom_value(&app, ids.plain),
        "ab",
        "keys after the field went disabled must change nothing"
    );
    assert_eq!(
        *log.borrow(),
        vec!["plain:a".to_string(), "plain:ab".to_string()],
        "and must fire no oninput"
    );
}

/// …and the claim is **released**, the way a browser moves focus to the body.
/// Keeping an inert claim would leave a `:focus` ring on a control that owns
/// no keyboard, keep the OS IME enabled for it (`ime_state` reports
/// `enabled: true` for any `FocusTarget::Input`), and keep
/// `has_focused_input()` answering `true` — which is what an embed host routes
/// its keyboard on.
#[test]
fn a_field_that_goes_disabled_while_focused_releases_the_keyboard() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "ab");
    set_attr(&mut app, ids.plain, "disabled", Some(""));
    type_str(&mut app, "c");

    assert_eq!(app.focus_target, FocusTarget::None);
    assert_eq!(app.focused_input_node_id, None);
    assert!(app.focused_input_state.is_none());
    assert!(!app.has_focused_input());
    assert!(
        !app.ime_state().enabled,
        "and the OS input method is switched back off"
    );
    assert_eq!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .interaction
            .focused_node,
        None,
        "and no :focus ring is left behind"
    );
}

/// The release must **not** run the field's `data-onchange` commit. Everywhere
/// else that commit is load-bearing — a window blur retains the claim
/// precisely so alt-tabbing cannot fire it (#226) — but a control going
/// disabled is not the user committing an edit, and browsers dispatch no
/// `change` for it either.
#[test]
fn the_release_suppresses_the_change_commit() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "ab");
    log.borrow_mut().clear();

    set_attr(&mut app, ids.plain, "disabled", Some(""));
    type_str(&mut app, "c");
    assert_eq!(app.focus_target, FocusTarget::None, "it did release");

    assert!(
        log.borrow().is_empty(),
        "no data-onchange from a control going disabled: {:?}",
        log.borrow()
    );

    // The same field, blurred the ordinary way, *does* commit — so the
    // assertion above is a suppression and not a handler that never fires.
    let (mut app, ids, log) = mount_fixture();
    click_center(&mut app, ids.plain);
    type_str(&mut app, "ab");
    log.borrow_mut().clear();
    click_center(&mut app, ids.readonly);
    assert_eq!(
        *log.borrow(),
        vec!["plain-change:ab".to_string()],
        "an ordinary blur commits"
    );
}

/// Backspace and Delete go through the same choke point, so they are covered
/// by the same guard — pinned separately because "typing" is easy to read as
/// "insertion only".
#[test]
fn a_disabled_field_refuses_deletion_too() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "abc");
    set_attr(&mut app, ids.plain, "disabled", Some(""));

    key(&mut app, KeyCode::Backspace, None);
    key(&mut app, KeyCode::Delete, None);

    assert_eq!(dom_value(&app, ids.plain), "abc");
}

/// Enter is a commit boundary rather than an edit command, and it takes the
/// same route, so a disabled field does not fire `data-onchange` either.
#[test]
fn a_disabled_field_does_not_commit_on_enter() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "x");
    log.borrow_mut().clear();
    set_attr(&mut app, ids.plain, "disabled", Some(""));

    key(&mut app, KeyCode::Enter, None);

    assert!(
        log.borrow().is_empty(),
        "no commit from a disabled field: {:?}",
        log.borrow()
    );
}

// ── 4. read-only: reachable, selectable, unchangeable ───────────────────────

/// A read-only field focuses and holds the claim — that is what separates it
/// from disabled.
#[test]
fn a_readonly_field_still_takes_focus() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.readonly);

    assert_eq!(app.focused_input_node_id, Some(ids.readonly));
}

/// …but refuses every command that would change its text.
#[test]
fn a_readonly_field_refuses_text_changes() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.readonly);
    type_str(&mut app, "nope");
    key(&mut app, KeyCode::Backspace, None);

    assert_eq!(focused_text(&app), "");
    assert!(
        log.borrow().is_empty(),
        "no oninput from a read-only field: {:?}",
        log.borrow()
    );
}

/// Selection and caret motion are *not* mutations, so they keep working — the
/// difference `EditCommand::mutates_text` exists to draw.
#[test]
fn a_readonly_field_still_selects() {
    let (mut app, ids, _log) = mount_fixture();

    // Give it text the way an app would (a `value` write), then focus it.
    set_attr(&mut app, ids.readonly, "value", Some("hello"));
    click_center(&mut app, ids.readonly);
    assert_eq!(focused_text(&app), "hello");

    app.handle_event(
        PlatformEvent::KeyDown {
            key: KeyCode::KeyA,
            logical_key: None,
            text: None,
            modifiers: Modifiers {
                ctrl: true,
                ..Default::default()
            },
            repeat: KeyRepeat::Unknown,
        },
        (800, 600),
        1.0,
    );

    let state = app.focused_input_state.as_ref().expect("still focused");
    assert!(
        state.selection.anchor != state.selection.head,
        "Ctrl+A selected the text of a read-only field"
    );
    assert_eq!(focused_text(&app), "hello", "and changed nothing");
}
