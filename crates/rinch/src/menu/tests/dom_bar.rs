//! The DOM menu bar's registration, with and without `windowing`.

use super::*;

// ── The DOM menu bar's own registration ──────────────────────────────
//
// These run in *both* configurations — with `windowing` and without it — and
// that is the point: they are the half of the menu system a `rinch-web`
// build gets, where there is no muda to arm a chord and no winit `KeyCode`
// to match one with. A regression that re-coupled either to the desktop
// would take the whole web menu bar with it.

/// The web path's equivalent of building the native bar: declare a menu,
/// arm it, press the chord.
#[test]
fn register_menu_shortcuts_arms_a_declared_chord_including_inside_a_submenu() {
    let (top_fired, top_cb) = probe();
    let (nested_fired, nested_cb) = probe();

    let file = Menu::new()
        .item(
            MenuItem::new("Find")
                .shortcut("Ctrl+Shift+F")
                .on_click(move || top_cb()),
        )
        .separator()
        .submenu(
            "Recent",
            Menu::new().item(
                MenuItem::new("Reopen")
                    .shortcut("Ctrl+Shift+T")
                    .on_click(move || nested_cb()),
            ),
        );

    let _chords = register_menu_shortcuts(&[("File", &file)]);

    assert!(match_shortcut_code(true, false, false, true, "KeyF", None));
    assert_eq!(top_fired.get(), 1);
    assert!(
        match_shortcut_code(true, false, false, true, "KeyT", None),
        "a submenu's items declare chords like any other"
    );
    assert_eq!(nested_fired.get(), 1);
}

/// A menu callback runs under the document and in the context root its
/// item was made in (issue #1032), as a timer does (#963): a native menu
/// click and a chord arrive outside any dispatch, or inside another
/// document's, and an interceptor the callback registered or cleared
/// reached every document on the thread. Fired from inside root 4 /
/// document 2, off the fixed point; an item made outside any document
/// answers none, not the firing one. Both routes: the registry (a chord, a
/// muda click, a tray item) and the DOM bar's direct invocation.
#[test]
fn a_menu_callback_runs_under_the_document_and_root_its_item_was_made_in() {
    type Seen = Rc<RefCell<Vec<(u64, Option<u64>)>>>;
    use rinch_core::{
        current_context_root, current_dispatching_doc, push_context_root, push_dispatching_doc,
    };
    let seen: Seen = Rc::default();
    let record = |s: Seen| {
        move || {
            s.borrow_mut()
                .push((current_context_root(), current_dispatching_doc()))
        }
    };
    let in_doc = {
        let _root = push_context_root(9);
        let _doc = push_dispatching_doc(7);
        MenuItem::new("In a document")
            .shortcut("Ctrl+Shift+F7")
            .on_click(record(seen.clone()))
    };
    let outside = MenuItem::new("Outside")
        .shortcut("Ctrl+Shift+F8")
        .on_click(record(seen.clone()));
    let in_doc_direct = in_doc.clone();
    let menu = Menu::new().item(in_doc).item(outside);
    let _chords = register_menu_shortcuts(&[("File", &menu)]);

    {
        let _root = push_context_root(4);
        let _doc = push_dispatching_doc(2);
        assert!(match_shortcut_code(true, false, false, true, "F7", None));
        assert!(match_shortcut_code(true, false, false, true, "F8", None));
        // The DOM bar invokes straight from the `Menu`, not the registry.
        let cb = in_doc_direct.activation().expect("has a callback");
        assert!(invoke_menu_callback(
            &cb,
            in_doc_direct.callback_owner.as_ref(),
            in_doc_direct.callback_frame
        ));
        assert_eq!(
            (current_context_root(), current_dispatching_doc()),
            (4, Some(2)),
            "the firing root and document are restored"
        );
    }
    assert_eq!(*seen.borrow(), [(9, Some(7)), (0, None), (9, Some(7))]);
}

/// A disabled item fires nothing, so its chord must not be armed — else the
/// keystroke runs the callback the greyed-out item refuses to run, *and* is
/// swallowed on the way. `build_muda_item` has always applied this rule; the
/// DOM bar's registration has to apply it too.
#[test]
fn register_menu_shortcuts_skips_a_disabled_item_and_one_with_no_callback() {
    let (fired, cb) = probe();
    let shortcuts = shortcut_count();

    let view = Menu::new()
        .item(
            MenuItem::new("Zoom In")
                .shortcut("Ctrl+Alt+B")
                .enabled(false)
                .on_click(move || cb()),
        )
        .item(MenuItem::new("Zoom Out").shortcut("Ctrl+Alt+M"));

    let _chords = register_menu_shortcuts(&[("View", &view)]);

    assert_eq!(
        shortcut_count(),
        shortcuts,
        "neither item may arm a chord: one is disabled, the other runs nothing"
    );
    assert!(!match_shortcut_code(true, false, true, false, "KeyB", None));
    assert_eq!(fired.get(), 0);
    assert!(
        !match_shortcut_code(true, false, true, false, "KeyM", None),
        "an item with no on_click must not eat its key combination"
    );
}

/// Re-arming a rebuilt bar must release the previous build, or a menu
/// rebuilt at runtime grows the registry without bound — the leak
/// `MenuRegistration` exists to close, reached by the other builder.
#[test]
fn re_arming_the_menu_bar_releases_the_previous_builds_chords() {
    let callbacks = callback_count();
    let shortcuts = shortcut_count();

    // Every build's token is kept alive to the end, so this asserts the
    // *replacement* releases the previous build — not a token drop.
    let mut tokens = Vec::new();
    for _ in 0..5 {
        let menu = Menu::new().item(MenuItem::new("Save").shortcut("Ctrl+Alt+S").on_click(|| {}));
        tokens.push(register_menu_shortcuts(&[("File", &menu)]));
        assert_eq!(
            callback_count(),
            callbacks + 1,
            "a rebuild must not accumulate"
        );
        assert_eq!(shortcut_count(), shortcuts + 1);
    }

    // Releasing the slot is what actually reclaims the last build.
    MENU_BAR_REGISTRATION.with(|slot| slot.borrow_mut().take());
    assert_eq!(callback_count(), callbacks);
    assert_eq!(shortcut_count(), shortcuts);
    drop(tokens);
}

/// The other half of "arming replaces": an island that *unmounts* has
/// nothing to replace its build, so its token has to take the chords back
/// down — otherwise a removed widget goes on running its callback and goes
/// on calling `preventDefault` on its host page for the rest of the session
/// (measured in Chrome 153; `rinch-web/tests/it/components/menu_bar_shortcuts.rs` is the
/// browser half of this pair).
#[test]
fn dropping_the_token_disarms_the_chords_it_armed() {
    let (fired, cb) = probe();
    let menu = Menu::new().item(
        MenuItem::new("Focus Search")
            .shortcut("Ctrl+Alt+K")
            .on_click(move || cb()),
    );

    let chords = register_menu_shortcuts(&[("View", &menu)]);
    assert!(
        match_shortcut_code(true, false, true, false, "KeyK", None),
        "control: armed while the bar is up"
    );
    assert_eq!(fired.get(), 1);

    drop(chords);

    assert!(
        !match_shortcut_code(true, false, true, false, "KeyK", None),
        "an unmounted bar must not go on eating its chord"
    );
    assert_eq!(fired.get(), 1, "nor go on running its item");
}

/// Release is "only if the slot is still mine", the [`take_callback_if_ours`]
/// discipline one level up. Two islands on one page share the chord
/// registry and the second to arm wins; the first unmounting afterwards
/// must leave the second's chords alone — a token that reclaimed on the
/// strength of having *once* armed would silently disarm a live bar.
#[test]
fn a_stale_token_leaves_a_later_builds_chords_armed() {
    let (first_fired, first_cb) = probe();
    let (second_fired, second_cb) = probe();
    let first_menu = Menu::new().item(
        MenuItem::new("One")
            .shortcut("Ctrl+Alt+Y")
            .on_click(move || first_cb()),
    );
    let second_menu = Menu::new().item(
        MenuItem::new("Two")
            .shortcut("Ctrl+Alt+Z")
            .on_click(move || second_cb()),
    );

    let first = register_menu_shortcuts(&[("First", &first_menu)]);
    let second = register_menu_shortcuts(&[("Second", &second_menu)]);

    drop(first);

    assert!(
        match_shortcut_code(true, false, true, false, "KeyZ", None),
        "the second build is the one the slot holds; a stale token must not take it"
    );
    assert_eq!(second_fired.get(), 1);
    assert!(
        !match_shortcut_code(true, false, true, false, "KeyY", None),
        "the first build was released by the replacement, not by its token"
    );
    assert_eq!(first_fired.get(), 0);

    drop(second);
    assert!(
        !match_shortcut_code(true, false, true, false, "KeyZ", None),
        "and the live token still disarms its own"
    );
}

/// The shortcut string is parsed once, into a `code` name both sides agree
/// on. This pins that agreement: the desktop matches by winit `KeyCode`, the
/// browser by `KeyboardEvent.code`, and one registration must answer to
/// both.
#[cfg(feature = "windowing")]
#[test]
fn the_winit_keycode_and_the_web_code_name_reach_the_same_callback() {
    for (chord, key, code) in [
        ("Ctrl+K", KeyCode::KeyK, "KeyK"),
        ("Ctrl+0", KeyCode::Digit0, "Digit0"),
        ("F5", KeyCode::F5, "F5"),
        ("Ctrl+=", KeyCode::Equal, "Equal"),
        ("Alt+ArrowUp", KeyCode::ArrowUp, "ArrowUp"),
    ] {
        let parsed =
            parse_shortcut_for_matching(chord).unwrap_or_else(|| panic!("{chord} must parse"));
        assert_eq!(parsed.code, code, "{chord}");
        assert_eq!(
            key_code_name(key),
            Some(code),
            "{chord}: winit's KeyCode must name the same key as the web code"
        );
    }
}
