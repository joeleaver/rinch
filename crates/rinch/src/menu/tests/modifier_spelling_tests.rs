use super::*;
fn probe() -> (Rc<Cell<u32>>, Rc<dyn Fn()>) {
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    (fired, Rc::new(move || f.set(f.get() + 1)))
}
/// muda's (and Electron's) modifier spellings used to be read as the key,
/// which the real key then overwrote: `CommandOrControl+S` was a *bare* S
/// chord that swallowed every s typed while the item was live, and — once
/// the native label came from the same parse (#1166) — a bare S label too.
/// They are the Ctrl-or-Cmd modifier now; an unknown one (`Hyper`) makes
/// the string unparseable. Neither fires on a plain S, and the known ones
/// fire on Ctrl+S.
#[test]
fn muda_modifier_spellings_are_the_ctrl_or_cmd_modifier_not_a_bare_key() {
    for s in ["CommandOrControl+S", "Command+S", "Super+S", "Hyper+S"] {
        let (fired, cb) = probe();
        let mut reg = MenuRegistration::default();
        let id = format!("r1166-{s}");
        reg.register_callback(&id, cb, None, CallbackFrame::current());
        reg.register_shortcut(s, &id);
        let bare = match_shortcut_code(false, false, false, false, "KeyS", None);
        let with_ctrl = match_shortcut_code(true, false, false, false, "KeyS", None);
        drop(reg);
        assert_eq!(with_ctrl, s != "Hyper+S", "{s}: Ctrl+S");
        assert!(
            !bare,
            "{s}: a plain S keystroke fired the item ({})",
            fired.get()
        );
    }
}
#[test]
fn two_keys_are_not_a_shortcut() {
    assert!(
        parse_shortcut_for_matching("Ctrl+Shift+C+A").is_none(),
        "two keys"
    );
}

/// Every code a modifier-less chord leaves to a focused text field
/// (#1169), bare and with Shift — and none of them with Ctrl, Cmd or Alt
/// held alone. Each is listed, not sampled: a code dropped from the list
/// would take its key from every field again.
#[test]
fn every_text_key_yields_bare_and_shifted_and_never_with_a_modifier() {
    let mut yielding: Vec<String> = Vec::new();
    yielding.extend(('A'..='Z').map(|c| format!("Key{c}")));
    yielding.extend(('0'..='9').map(|c| format!("Digit{c}")));
    yielding.extend(
        [
            "Equal",
            "Minus",
            "Backquote",
            "Backslash",
            "BracketLeft",
            "BracketRight",
            "Comma",
            "Period",
            "Quote",
            "Semicolon",
            "Slash",
            "IntlBackslash",
            "Space",
            "Enter",
            "Backspace",
            "Delete",
            "Home",
            "End",
            "PageUp",
            "PageDown",
            "ArrowUp",
            "ArrowDown",
            "ArrowLeft",
            "ArrowRight",
        ]
        .map(String::from),
    );
    for code in &yielding {
        // Shift is not an argument: it never changes the answer.
        assert!(
            chord_yields_to_text_input(false, false, false, code),
            "{code}"
        );
        assert!(
            !chord_yields_to_text_input(true, false, false, code),
            "Ctrl+{code}"
        );
        assert!(
            !chord_yields_to_text_input(false, true, false, code),
            "Cmd+{code}"
        );
        assert!(
            !chord_yields_to_text_input(false, false, true, code),
            "Alt+{code}"
        );
    }
    for code in [
        "Escape", "Tab", "F1", "F5", "F12", "KeyAB", "Digit10", "Key", "",
    ] {
        assert!(
            !chord_yields_to_text_input(false, false, false, code),
            "{code}"
        );
    }
}

/// Each [`KeyOwner`] keeps exactly its keys bare (#1290), and only a text
/// target keeps a modified press — and then only AltGr text (#934/#1291).
#[test]
fn each_owner_keeps_its_own_bare_keys_and_only_text_keeps_altgr_text() {
    let m = ChordYield::FocusedControls;
    let y = |owner, code| chord_yields_under(m, owner, false, false, false, code, false);
    // Select: arrows, paging, letters, digits, Space, Enter.
    for code in [
        "ArrowDown",
        "ArrowUp",
        "ArrowLeft",
        "Home",
        "PageDown",
        "KeyN",
        "Digit3",
        "Space",
        "Enter",
    ] {
        assert!(y(KeyOwner::Select, code), "select keeps {code}");
    }
    for code in ["Slash", "Backspace", "Delete", "Escape", "Tab", "F5"] {
        assert!(!y(KeyOwner::Select, code), "select leaves {code}");
    }
    // Activator: Space and Enter only.
    for code in ["Space", "Enter"] {
        assert!(y(KeyOwner::Activator, code), "button keeps {code}");
    }
    for code in ["KeyN", "ArrowDown", "Slash", "Escape", "F5"] {
        assert!(!y(KeyOwner::Activator, code), "button leaves {code}");
    }
    // AllKeys: every bare key, Escape and F-keys too.
    for code in ["KeyW", "Space", "Escape", "Tab", "F5", "ArrowUp"] {
        assert!(y(KeyOwner::AllKeys, code), "surface keeps {code}");
    }
    // Text: Escape and F5 are not its (#1169).
    assert!(y(KeyOwner::Text, "Slash"));
    assert!(!y(KeyOwner::Text, "Escape"));
    // Nothing focused: nothing yields.
    for code in ["KeyN", "Space", "Escape"] {
        assert!(!y(KeyOwner::None, code), "{code}");
    }
    // A modified press yields to no owner — except AltGr text to Text.
    for owner in [
        KeyOwner::None,
        KeyOwner::Select,
        KeyOwner::Activator,
        KeyOwner::AllKeys,
    ] {
        assert!(
            !chord_yields_under(m, owner, true, false, true, "KeyQ", true),
            "{owner:?}"
        );
        assert!(
            !chord_yields_under(m, owner, true, false, false, "KeyW", false),
            "{owner:?}"
        );
    }
    assert!(chord_yields_under(
        m,
        KeyOwner::Text,
        true,
        false,
        true,
        "KeyQ",
        true
    ));
    assert!(!chord_yields_under(
        m,
        KeyOwner::Text,
        true,
        false,
        true,
        "KeyQ",
        false
    ));
}

/// [`ChordYield::TextOnly`] — the escape hatch — keeps only a text
/// target's keys; every other owner is "nothing focused".
#[test]
fn text_only_mode_keeps_only_a_text_targets_keys() {
    let m = ChordYield::TextOnly;
    let y = |owner, code| chord_yields_under(m, owner, false, false, false, code, false);
    assert!(y(KeyOwner::Text, "Slash"));
    assert!(!y(KeyOwner::Select, "ArrowDown"));
    assert!(!y(KeyOwner::Activator, "Space"));
    assert!(!y(KeyOwner::AllKeys, "KeyW"));
    assert!(chord_yields_under(
        m,
        KeyOwner::Text,
        true,
        false,
        true,
        "KeyQ",
        true
    ));
}

/// Which window-bar chords keep a native accelerator (#1284, #1291): none
/// that a focused control could keep. By default that is every bare chord
/// (a surface keeps them all); under `TextOnly`, only the text keys. On
/// Windows a Ctrl+Alt chord on a key AltGr types with loses it too; a
/// Ctrl+Alt chord on a non-typing key, and every Ctrl chord, keep theirs.
#[test]
fn native_accelerators_are_withheld_from_chords_a_control_could_keep() {
    let f = ChordYield::FocusedControls;
    let t = ChordYield::TextOnly;
    let ok = native_accelerator_allowed_under;
    for code in ["Slash", "KeyN", "Delete", "Space", "F5", "Escape"] {
        assert!(!ok(f, false, false, false, code), "bare {code}");
    }
    assert!(!ok(t, false, false, false, "Slash"));
    assert!(!ok(t, false, false, false, "Delete"));
    assert!(ok(t, false, false, false, "F5"), "F5 types nothing");
    assert!(ok(t, false, false, false, "Escape"));
    for code in ["KeyN", "Slash", "Delete", "F5"] {
        assert!(ok(f, true, true, false, code), "Ctrl+{code}");
        assert!(ok(f, false, true, false, code), "Ctrl+{code}, not Windows");
    }
    assert!(
        ok(f, false, false, true, "KeyQ"),
        "Alt+Q is no AltGr anywhere"
    );
    assert!(ok(f, false, true, true, "KeyQ"), "Ctrl+Alt+Q off Windows");
    assert!(
        !ok(f, true, true, true, "KeyQ"),
        "Ctrl+Alt+Q on Windows: AltGr+Q"
    );
    assert!(!ok(f, true, true, true, "Digit7"), "Ctrl+Alt+7: AltGr+7");
    assert!(
        ok(f, true, true, true, "Delete"),
        "Ctrl+Alt+Delete types nothing"
    );
    assert!(ok(f, true, true, true, "ArrowLeft"));
    assert!(ok(f, true, true, true, "F5"));
}

/// #1284: a window-bar item with a bare chord gets no native accelerator,
/// so once the bar's accelerators attach it still fires through rinch's
/// registry (which yields it to a focused control first); a Ctrl chord in
/// the same bar goes to the OS alone, as before.
#[cfg(feature = "native-menus")]
#[test]
fn a_bare_window_bar_chord_stays_in_rinchs_registry_after_the_bar_attaches() {
    let (slash, slash_cb) = probe();
    let (quit, quit_cb) = probe();
    let menu = Menu::new()
        .item(
            MenuItem::new("Find")
                .shortcut("/")
                .on_click(move || slash_cb()),
        )
        .item(
            MenuItem::new("Quit")
                .shortcut("Ctrl+Q")
                .on_click(move || quit_cb()),
        );
    let _bar = build_native_menu_bar(vec![("File", menu)]);
    mark_native_accelerator_attached();
    assert!(match_shortcut_code(
        false, false, false, false, "Slash", None
    ));
    assert_eq!(slash.get(), 1, "the bare chord is rinch's to match");
    assert!(!match_shortcut_code(
        true, false, false, false, "KeyQ", None
    ));
    assert_eq!(quit.get(), 0, "the Ctrl chord is the OS accelerator's");
}

/// The label of an item kept off the accelerator table carries its key
/// after a tab on Windows (the Win32 accelerator column), and stays bare
/// elsewhere and for an item that kept its accelerator.
#[cfg(feature = "native-menus")]
#[test]
fn an_unbound_window_bar_item_shows_its_key_after_a_tab_on_windows() {
    assert_eq!(
        plan::native_item_label_for(true, "Find", Some("/")),
        "Find\t/"
    );
    assert_eq!(
        plan::native_item_label_for(false, "Find", Some("/")),
        "Find"
    );
    assert_eq!(plan::native_item_label_for(true, "Find", None), "Find");
}

/// The `<input>` types with no text to type into, in any case, and the
/// ones that do take text — an absent or unknown type is `text` (#1169).
#[test]
fn input_type_takes_text_refuses_exactly_the_non_text_types_in_any_case() {
    for ty in [
        "checkbox", "radio", "range", "color", "file", "hidden", "image", "button", "submit",
        "reset",
    ] {
        assert!(!input_type_takes_text(ty), "{ty}");
        assert!(
            !input_type_takes_text(&ty.to_ascii_uppercase()),
            "{ty} upper"
        );
        let mixed: String = ty
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if i % 2 == 0 {
                    c.to_ascii_uppercase()
                } else {
                    c
                }
            })
            .collect();
        assert!(!input_type_takes_text(&mixed), "{mixed}");
    }
    for ty in [
        "", "text", "TEXT", "search", "number", "email", "password", "url", "tel", "date", "bogus",
    ] {
        assert!(input_type_takes_text(ty), "{ty:?}");
    }
}
