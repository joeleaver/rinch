//! The key tables and shortcut parsing, on the desktop and the web.

use super::*;

/// Every key a shortcut can name, both ways.
///
/// The five pairs above are a sample, and a sample is what a hand-written
/// 64-arm table is least safe against: flipping `KeyCode::KeyN => "KeyN"` to
/// `"KeyM"` survived the entire `menu::` suite, and in production that is
/// Ctrl+N on the desktop silently running the Ctrl+M item — with a green
/// board, because the *web* half of the same registration is unaffected. The
/// two backends diverge and nothing says so.
///
/// Neither direction is asserted against a second hand-written table, which
/// would only move the typo:
///
/// * the inverse table is checked against `Debug`, which is exactly what
///   `key_code_name` deliberately does **not** derive from. Its reason for
///   spelling the arms out — that an upstream *rename* must be a compile
///   error rather than a silent unbinding — survives, because a renamed
///   variant stops compiling here too;
/// * the forward table is checked against a spelling *derived* from the code
///   name (`KeyA` → `A`, `Digit0` → `0`, everything else is its own
///   spelling), so a typo in `parse_shortcut_for_matching` fails too.
///
/// Together they pin the bijection the two tables are: a code reachable from
/// a `KeyCode` is reachable from a shortcut string, and names the same key.
#[cfg(feature = "windowing")]
#[test]
fn every_arm_of_the_key_table_round_trips() {
    let mut seen: Vec<&'static str> = Vec::new();
    for key in NAMED_KEYS {
        let debug = format!("{key:?}");
        let code =
            key_code_name(key).unwrap_or_else(|| panic!("{debug}: no arm names this key any more"));
        assert_eq!(
            code, debug,
            "key_code_name({debug}) must name its own variant"
        );

        // The shortcut spelling this code answers to. Every code name but a
        // letter's and a digit's *is* an accepted spelling, uppercased.
        let spelling = code
            .strip_prefix("Key")
            .or_else(|| code.strip_prefix("Digit"))
            .unwrap_or(code);
        let parsed = parse_shortcut_for_matching(spelling)
            .unwrap_or_else(|| panic!("{code}: \"{spelling}\" must parse as a shortcut"));
        assert_eq!(
            parsed.code, code,
            "\"{spelling}\" must parse back to {code}"
        );
        assert!(
            !parsed.ctrl_or_cmd && !parsed.alt && !parsed.shift,
            "\"{spelling}\" is a bare key, not a modifier"
        );

        assert!(
            !seen.contains(&code),
            "{code} is reached by two KeyCodes: one of them shadows the other"
        );
        seen.push(code);
    }
}

/// The keys [`key_code_name`] answers to.
///
/// Listed rather than iterated because `winit::keyboard::KeyCode` is
/// `#[non_exhaustive]` with hundreds of variants and no iterator. A variant
/// *renamed* upstream fails to compile here, which is the whole reason the
/// source table is spelled out; a variant **added** to the table without
/// being added here is caught by
/// [`the_two_key_tables_name_the_same_codes`], which counts the arms.
#[cfg(feature = "windowing")]
const NAMED_KEYS: [KeyCode; 73] = [
    KeyCode::KeyA,
    KeyCode::KeyB,
    KeyCode::KeyC,
    KeyCode::KeyD,
    KeyCode::KeyE,
    KeyCode::KeyF,
    KeyCode::KeyG,
    KeyCode::KeyH,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyM,
    KeyCode::KeyN,
    KeyCode::KeyO,
    KeyCode::KeyP,
    KeyCode::KeyQ,
    KeyCode::KeyR,
    KeyCode::KeyS,
    KeyCode::KeyT,
    KeyCode::KeyU,
    KeyCode::KeyV,
    KeyCode::KeyW,
    KeyCode::KeyX,
    KeyCode::KeyY,
    KeyCode::KeyZ,
    KeyCode::Digit0,
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
    KeyCode::F1,
    KeyCode::F2,
    KeyCode::F3,
    KeyCode::F4,
    KeyCode::F5,
    KeyCode::F6,
    KeyCode::F7,
    KeyCode::F8,
    KeyCode::F9,
    KeyCode::F10,
    KeyCode::F11,
    KeyCode::F12,
    KeyCode::Equal,
    KeyCode::Minus,
    KeyCode::Enter,
    KeyCode::Escape,
    KeyCode::Backspace,
    KeyCode::Tab,
    KeyCode::Space,
    KeyCode::Delete,
    KeyCode::Home,
    KeyCode::End,
    KeyCode::PageUp,
    KeyCode::PageDown,
    KeyCode::ArrowUp,
    KeyCode::ArrowDown,
    KeyCode::ArrowLeft,
    KeyCode::ArrowRight,
    KeyCode::Backquote,
    KeyCode::Backslash,
    KeyCode::BracketLeft,
    KeyCode::BracketRight,
    KeyCode::Comma,
    KeyCode::Period,
    KeyCode::Quote,
    KeyCode::Semicolon,
    KeyCode::Slash,
];

/// Every punctuation key a shortcut string can name, by its character, with
/// the winit key and the W3C `code` a keystroke on it carries (#1160).
///
/// Each one used to register **no chord at all**, silently, on both
/// backends: the forward table had no row for the character and
/// `key_code_name` no arm for the key, so neither the desktop nor the
/// browser could fire the item from the keyboard — while the native menu,
/// whose accelerator muda parses on its own, still *labelled* it.
#[cfg(feature = "windowing")]
const PUNCTUATION: [(&str, KeyCode, &str); 9] = [
    ("`", KeyCode::Backquote, "Backquote"),
    ("\\", KeyCode::Backslash, "Backslash"),
    ("[", KeyCode::BracketLeft, "BracketLeft"),
    ("]", KeyCode::BracketRight, "BracketRight"),
    (",", KeyCode::Comma, "Comma"),
    (".", KeyCode::Period, "Period"),
    ("'", KeyCode::Quote, "Quote"),
    (";", KeyCode::Semicolon, "Semicolon"),
    ("/", KeyCode::Slash, "Slash"),
];

/// `Ctrl+/`, `Ctrl+,`, `Ctrl+[` … fire their item from the keyboard on
/// **both** backends — every row, not a sample (#807's lesson): the desktop
/// through winit's `KeyCode`, the browser through `KeyboardEvent.code`.
/// Alt rides along so no other test's chord on this thread can answer.
#[cfg(feature = "windowing")]
#[test]
fn every_punctuation_shortcut_fires_on_the_desktop_and_the_web() {
    for (ch, key, code) in PUNCTUATION {
        let chord = format!("Ctrl+Alt+{ch}");
        let (fired, cb) = probe();
        let id = format!("punct-{code}");
        let mut registration = MenuRegistration::default();
        registration.register_callback(&id, cb, None, CallbackFrame::current());
        registration.register_shortcut(&chord, &id);

        assert!(
            match_shortcut(
                true,
                false,
                true,
                false,
                key,
                &no_latin_letter(),
                KeyOwner::None,
                false
            ),
            "{chord}: the desktop keystroke ({key:?}) must fire the item"
        );
        assert!(
            match_shortcut_code(true, false, true, false, code, None),
            "{chord}: the browser keystroke (code {code}) must fire the item"
        );
        assert_eq!(fired.get(), 2, "{chord}");
        assert!(
            !match_shortcut_code(true, false, true, true, code, None),
            "{chord}: Shift is part of the chord, so Ctrl+Alt+Shift+{ch} is another one"
        );
        drop(registration);
    }
}

/// `Ctrl+Space` is matched on the key's **code**, which is `"Space"` on
/// both backends; the spacebar's `key` changing to `" "` on desktop
/// (#1161) is invisible here. Pinned so a future move to key-based
/// matching has to keep it: Alt rides along so no other test's chord on
/// this thread can answer.
#[cfg(feature = "windowing")]
#[test]
fn a_space_chord_fires_on_the_desktop_and_the_web() {
    let (fired, cb) = probe();
    let mut registration = MenuRegistration::default();
    registration.register_callback("space-chord", cb, None, CallbackFrame::current());
    registration.register_shortcut("Ctrl+Alt+Space", "space-chord");
    assert!(match_shortcut(
        true,
        false,
        true,
        false,
        KeyCode::Space,
        &no_latin_letter(),
        KeyOwner::None,
        false
    ));
    assert!(match_shortcut_code(true, false, true, false, "Space", None));
    assert_eq!(fired.get(), 2);
    assert!(!match_shortcut_code(true, false, true, false, " ", None));
}

/// A shortcut string's key is a **key**, not the character Shift makes of
/// it. The browser reports Ctrl+Shift+/ on a US layout as `code: "Slash"`,
/// `key: "?"`, `shiftKey: true` (measured, Chrome 153), and rinch matches
/// on `code` + modifiers, so the chord is spelled `"Ctrl+Shift+/"`. `"?"`
/// names no key — which one makes it depends on the layout — so
/// `"Ctrl+?"` registers nothing, and says so once.
#[cfg(feature = "windowing")]
#[test]
fn a_shifted_character_is_spelled_as_its_key_and_shift() {
    let (fired, cb) = probe();
    let mut registration = MenuRegistration::default();
    registration.register_callback("help", cb, None, CallbackFrame::current());
    registration.register_shortcut("Ctrl+Shift+/", "help");
    assert!(match_shortcut(
        true,
        false,
        false,
        true,
        KeyCode::Slash,
        &no_latin_letter(),
        KeyOwner::None,
        false
    ));
    assert!(match_shortcut_code(true, false, false, true, "Slash", None));
    assert_eq!(fired.get(), 2);

    assert!(
        parse_shortcut_for_matching("Ctrl+?").is_none(),
        "\"?\" is a character, not a key"
    );
}

/// A shortcut string that names no key used to vanish without a word — the
/// item showed its label and the keystroke did nothing. It now warns, once
/// per string, however many times a menu is rebuilt with it.
#[test]
fn an_unparseable_shortcut_warns_once_and_registers_nothing() {
    let shortcuts = shortcut_count();
    let warned = warned_shortcut_count();
    let emitted = warnings_emitted();
    let mut registration = MenuRegistration::default();
    registration.register_shortcut("Ctrl+?", "unparseable-1");
    registration.register_shortcut("Ctrl+?", "unparseable-2");
    registration.register_shortcut("Ctrl+Nope", "unparseable-3");
    assert_eq!(shortcut_count(), shortcuts, "no chord registered");
    assert_eq!(
        warned_shortcut_count(),
        warned + 2,
        "one warning per distinct string, not per registration"
    );
    assert_eq!(
        warnings_emitted(),
        emitted + 2,
        "and one warning *emitted* per distinct string: three registrations, two strings"
    );
    assert_eq!(
        shifted_key_hint("?"),
        Some("/"),
        "the warning names the key a US layout makes it with"
    );
    assert_eq!(shifted_key_hint("/"), None);

    // Positive control: a string that parses warns about nothing.
    registration.register_shortcut("Ctrl+Alt+/", "parseable");
    assert_eq!(shortcut_count(), shortcuts + 1);
    assert_eq!(warned_shortcut_count(), warned + 2);
    assert_eq!(warnings_emitted(), emitted + 2);
}

/// The native menu's accelerator is derived from the **same** parse the
/// chord is, for every key the table knows — so the label muda shows and
/// the chord that fires cannot disagree. They used to be two parsers:
/// muda's accepted `"Ctrl+/"` (a label over a dead chord, #1160) and
/// refused rinch's own `Plus`, `Return` and `Del` spellings (a live chord
/// with no label).
#[cfg(feature = "native-menus")]
#[test]
fn the_native_accelerator_names_the_key_the_chord_matches() {
    use muda::accelerator::{Code, Modifiers};
    // Cmd is `META` since muda 0.22 deprecated `SUPER` for it; macOS
    // reads either as Cmd, so this pins the modifier, not a spelling.
    let ctrl = if cfg!(target_os = "macos") {
        Modifiers::META
    } else {
        Modifiers::CONTROL
    };
    for key in NAMED_KEYS {
        let code = key_code_name(key).expect("every named key has a code");
        let spelling = code
            .strip_prefix("Key")
            .or_else(|| code.strip_prefix("Digit"))
            .unwrap_or(code);
        let expected = Accelerator::new(
            ctrl | Modifiers::SHIFT,
            Code::from_str(code).expect("a W3C code muda knows"),
        );
        assert_eq!(
            parse_shortcut(&format!("Ctrl+Shift+{spelling}")),
            Some(expected),
            "{code}"
        );
    }
    for (ch, _, code) in PUNCTUATION {
        assert_eq!(
            parse_shortcut(&format!("Alt+{ch}")),
            Some(Accelerator::new(
                Modifiers::ALT,
                Code::from_str(code).unwrap()
            )),
            "{ch}"
        );
    }
    for (alias, code) in [
        ("Plus", Code::Equal),
        ("Return", Code::Enter),
        ("Del", Code::Delete),
    ] {
        assert_eq!(
            parse_shortcut(&format!("Ctrl+{alias}")),
            Some(Accelerator::new(ctrl, code)),
            "{alias} arms a chord, so it must label one"
        );
    }
    // Keys muda's own parser knows and the chord table does not: with the
    // label taken from muda, each of these labelled a dead chord.
    for unchorded in ["Ctrl+?", "Ctrl+Insert", "F13", "Ctrl+NumpadAdd"] {
        assert!(
            parse_shortcut_for_matching(unchorded).is_none(),
            "control: {unchorded} arms no chord"
        );
        assert_eq!(
            parse_shortcut(unchorded),
            None,
            "{unchorded}: no chord, no label"
        );
    }
    // muda's and Electron's modifier spellings are the one Ctrl-or-Cmd
    // modifier too, on the label and on the chord alike.
    for spelling in [
        "Command",
        "CommandOrControl",
        "CommandOrCtrl",
        "CmdOrControl",
        "Super",
    ] {
        assert_eq!(
            parse_shortcut(&format!("{spelling}+N")),
            Some(Accelerator::new(ctrl, Code::KeyN)),
            "{spelling}+N"
        );
    }
    // A second key, or anything after the key, is not a shortcut: no label.
    for malformed in ["Hyper+N", "Ctrl+Shift+C+A", "Ctrl+N+Shift"] {
        assert_eq!(parse_shortcut(malformed), None, "{malformed}");
    }
}

/// The two tables name the **same set** of codes — the other direction, and
/// the one a per-arm walk cannot reach.
///
/// [`every_arm_of_the_key_table_round_trips`] starts from a `KeyCode` and so
/// only ever visits codes the inverse table produces. A spelling added to
/// `parse_shortcut_for_matching` whose code **no** `KeyCode` arm produces is
/// invisible to it: measured, adding a `Comma` spelling to the forward table
/// survives that test and the whole `menu::` suite. The consequence is
/// #807's own bug one direction along — `MenuItem::shortcut("Ctrl+Comma")`
/// arms and fires on the web, which matches `KeyboardEvent.code` directly,
/// and is permanently dead on the desktop, where `key_code_name` answers
/// `None`. Two backends, one declaration, silently different.
///
/// Both tables are read out of **`shortcut.rs`'s own source**, because a set
/// comparison has nothing else to derive them from and a hand-written third
/// list would only move the typo. That also pins the arm *count*, so a 65th
/// arm added to `key_code_name` without a 65th entry in [`NAMED_KEYS`] fails
/// here rather than going unwalked.
///
/// The parse is deliberately narrow — a trimmed, non-comment line whose
/// right-hand side is a quoted string literal followed by a comma — which is
/// the shape `cargo fmt` gives both tables and nothing else in that file. A
/// trailing `//` comment is stripped first, because an arm outside the
/// accepted shape is *silently uncovered* on the forward side (see the loop)
/// where the inverse side fails loud through the count. The length
/// assertions are the positive control: a parse that matched nothing would
/// otherwise compare two empty sets and pass.
#[cfg(feature = "windowing")]
#[test]
fn the_two_key_tables_name_the_same_codes() {
    let source = include_str!("../shortcut.rs");
    let mut from_key_codes: BTreeSet<&str> = BTreeSet::new();
    let mut from_spellings: BTreeSet<&str> = BTreeSet::new();
    let mut inverse_arms = 0usize;

    for line in source.lines() {
        // A trailing `//` comment is stripped rather than skipped, and that
        // is not cosmetic: `cargo fmt` accepts an arm written with one, and
        // skipping the line makes a *forward*-only spelling invisible —
        // the sets stay equal and the M5 defect passes. The inverse side
        // fails loud either way, through the arm count, which is exactly the
        // asymmetry (it has something to count against and the forward side
        // does not). A `//` inside one of the string literals would be
        // wrong to strip, and neither table contains one.
        let line = line.split("//").next().unwrap_or(line).trim();
        let Some((lhs, rhs)) = line.split_once(" => ") else {
            continue;
        };
        // `"Code",` and nothing else: `_ => return None,` and the modifier
        // table (whose arms assign a bool) both fail this.
        let Some(code) = rhs
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix("\","))
            .filter(|code| !code.contains('"'))
        else {
            continue;
        };
        if let Some(variant) = lhs.strip_prefix("KeyCode::") {
            if variant.contains(' ') {
                continue;
            }
            inverse_arms += 1;
            from_key_codes.insert(code);
        } else if lhs.starts_with('"') && lhs.ends_with('"') {
            from_spellings.insert(code);
        }
    }

    assert_eq!(
        inverse_arms,
        NAMED_KEYS.len(),
        "key_code_name has {inverse_arms} arms and NAMED_KEYS lists {}: \
         an arm nothing walks is an arm nothing checks",
        NAMED_KEYS.len()
    );
    assert_eq!(
        from_key_codes.len(),
        NAMED_KEYS.len(),
        "two arms name the same code, or the parse found the wrong table"
    );
    assert_eq!(
        from_spellings, from_key_codes,
        "a code one table can produce and the other cannot: \
         a shortcut string that arms on the web and is dead on the desktop, \
         or a KeyCode no shortcut string can name"
    );
}
