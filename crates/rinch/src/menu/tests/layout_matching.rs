//! Issue #1170: letter chords match the layout's character, and native-bar
//! chords left to the OS.

use super::*;

// ── Issue #1170: letter chords match the layout's character ───────────

/// Reset the override after a test that touches it, so a later test on
/// this same thread (and `cargo test` gives each test its own thread, but
/// a future runner change must not make this test order-dependent) sees
/// the documented default.
struct RestoreMatching;
impl Drop for RestoreMatching {
    fn drop(&mut self) {
        set_shortcut_matching(ShortcutMatching::LayoutAware);
    }
}

/// QWERTZ's Y/Z swap (#1170, option A): a chord declared `"Ctrl+Z"` is
/// stored under the *US* physical code `"KeyZ"`, but on a German layout
/// the key labelled Z sits where a US keyboard has Y — physical `"KeyY"`,
/// typing the character `'z'`. The chord must fire from that physical key,
/// not from the US-position `"KeyZ"` (which German labels Y and types
/// `'y'`).
///
/// Mutant this kills: matching only `shortcut.code == code` (the pre-#1170
/// rule, or `chord_key_matches` with the layout-character branch deleted)
/// never fires here, since `code` is `"KeyY"`, not `"KeyZ"`.
#[test]
fn a_letter_chord_matches_the_layouts_character_on_a_qwertz_keyboard() {
    let (fired, cb) = probe();
    let mut registration = MenuRegistration::default();
    registration.register_callback("qwertz-undo", cb, None, CallbackFrame::current());
    registration.register_shortcut("Ctrl+Z", "qwertz-undo");

    // The physical key labelled Z on German QWERTZ is `KeyY`, typing 'z'.
    assert!(
        match_shortcut_code(true, false, false, false, "KeyY", Some('z')),
        "the key labelled Z (physical KeyY, typing 'z') must fire Ctrl+Z"
    );
    assert_eq!(fired.get(), 1);

    // The US physical position of Z types 'y' on German QWERTZ and must
    // not fire Ctrl+Z — it is labelled Y there.
    assert!(
        !match_shortcut_code(true, false, false, false, "KeyZ", Some('y')),
        "the key labelled Y (physical KeyZ, typing 'y') must not fire Ctrl+Z"
    );
    assert_eq!(fired.get(), 1);
}

/// AZERTY's A/Q swap, the other direction from the QWERTZ case above: the
/// key labelled Q on a French keyboard is physical `KeyA` (US position),
/// typing `'q'`.
///
/// Mutant this kills: comparing `typed_letter` against `code`'s own US
/// letter by physical position instead of by [`letter_from_code`] of the
/// *chord's* key would get this backwards — this chord is declared `"Q"`,
/// not `"A"`.
#[test]
fn a_letter_chord_matches_the_layouts_character_on_an_azerty_keyboard() {
    let (fired, cb) = probe();
    let mut registration = MenuRegistration::default();
    registration.register_callback("azerty-quit", cb, None, CallbackFrame::current());
    registration.register_shortcut("Ctrl+Q", "azerty-quit");

    assert!(
        match_shortcut_code(true, false, false, false, "KeyA", Some('q')),
        "the key labelled Q (physical KeyA, typing 'q') must fire Ctrl+Q"
    );
    assert_eq!(fired.get(), 1);

    assert!(
        !match_shortcut_code(true, false, false, false, "KeyQ", Some('a')),
        "the key labelled A (physical KeyQ, typing 'a') must not fire Ctrl+Q"
    );
    assert_eq!(fired.get(), 1);
}

/// A Cyrillic (or Thai, Armenian, …) layout types no Latin letter at all
/// for the physical `Ctrl+C`/`Ctrl+V` position — the GTK/GNOME/Firefox bug
/// class #1170's recon found. `typed_letter` is then `None`, and the
/// chord must fall back to matching the physical key, or Ctrl+C would be
/// unreachable on such a layout exactly as it is in those toolkits today.
///
/// Mutant this kills: a layout-character branch with no `None` fallback
/// (`typed_letter.is_some_and(|t| t == letter)`, dropping the `None` arm
/// that falls back to `shortcut.code == code`) never fires here.
#[test]
fn a_letter_chord_falls_back_to_the_physical_key_when_the_layout_types_no_latin_letter() {
    let (fired, cb) = probe();
    let mut registration = MenuRegistration::default();
    registration.register_callback("cyrillic-copy", cb, None, CallbackFrame::current());
    registration.register_shortcut("Ctrl+C", "cyrillic-copy");

    assert!(
        match_shortcut_code(true, false, false, false, "KeyC", None),
        "with no Latin letter typed, the physical key must still fire the chord"
    );
    assert_eq!(fired.get(), 1);

    // A different physical key, still no Latin letter: must not fire.
    assert!(!match_shortcut_code(
        true, false, false, false, "KeyV", None
    ));
    assert_eq!(fired.get(), 1);
}

/// Digit and punctuation chords are untouched by #1170: they match the
/// physical key alone whatever `typed_letter` says, because
/// [`chord_key_matches`] only reads it for a chord whose key
/// [`letter_from_code`] answers `Some` for.
///
/// Mutant this kills: applying the layout-character branch to every
/// chord (dropping the `letter_from_code` guard) would make `"Ctrl+1"`
/// match `typed_letter == Some('q')` on `"Digit1"` and refuse to match a
/// physical `"Digit1"` press reporting `typed_letter: None` — neither of
/// which this test allows.
#[test]
fn a_digit_chord_matches_the_physical_key_regardless_of_typed_letter() {
    let (fired, cb) = probe();
    let mut registration = MenuRegistration::default();
    registration.register_callback("digit-one", cb, None, CallbackFrame::current());
    registration.register_shortcut("Ctrl+1", "digit-one");

    // No Latin letter at all — the ordinary case for a digit key — still
    // matches by physical code.
    assert!(match_shortcut_code(
        true, false, false, false, "Digit1", None
    ));
    assert_eq!(fired.get(), 1);

    // The wrong physical key, even carrying a letter that happens to equal
    // nothing of this chord's, must not fire.
    assert!(!match_shortcut_code(
        true,
        false,
        false,
        false,
        "Digit2",
        Some('q')
    ));
    assert_eq!(fired.get(), 1);
}

/// [`ShortcutMatching::Physical`] turns the layout-character branch off
/// entirely: every chord, letters included, matches physical-only — the
/// pre-#1170 rule, and the override's whole point (a user who wants
/// shortcut *positions* to stay fixed under a remapped layout).
///
/// Mutant this kills: `chord_key_matches` not checking
/// `shortcut_matching()` at all (always taking the layout-aware branch)
/// would fire on `"KeyA"` below and refuse `"KeyQ"`, the opposite of what
/// this test asserts.
#[test]
fn the_physical_override_matches_every_chord_by_physical_key_only() {
    let _restore = RestoreMatching;
    let (fired, cb) = probe();
    let mut registration = MenuRegistration::default();
    registration.register_callback("azerty-quit-physical", cb, None, CallbackFrame::current());
    registration.register_shortcut("Ctrl+Q", "azerty-quit-physical");

    set_shortcut_matching(ShortcutMatching::Physical);

    // Under the override, the AZERTY character match from
    // `a_letter_chord_matches_the_layouts_character_on_an_azerty_keyboard`
    // must NOT fire: the override cares only about the physical code.
    assert!(!match_shortcut_code(
        true,
        false,
        false,
        false,
        "KeyA",
        Some('q')
    ));
    assert_eq!(fired.get(), 0);

    // The chord's own physical key still fires, whatever character it
    // types under the override.
    assert!(match_shortcut_code(
        true,
        false,
        false,
        false,
        "KeyQ",
        Some('a')
    ));
    assert_eq!(fired.get(), 1);
}

/// The default is layout-aware — [`ShortcutMatching::default`] and
/// [`shortcut_matching`] agree with no override ever having been set.
#[test]
fn shortcut_matching_defaults_to_layout_aware() {
    assert_eq!(ShortcutMatching::default(), ShortcutMatching::LayoutAware);
}

/// The desktop half of #1170's character matching, exercised directly
/// (review of #1304, finding 1 — every other fixture hand-fed an
/// `Option<char>` straight into `match_shortcut_code`, so a mutant that
/// deleted `.to_ascii_lowercase()` here survived the whole suite).
///
/// Mutant this kills: that exact deletion — `Character("Z".into())`
/// would then answer `Some('Z')`, which disagrees with the lowercase
/// `Some('z')` asserted below.
#[cfg(feature = "windowing")]
#[test]
fn winit_typed_letter_lowercases_a_shifted_character_and_rejects_everything_else() {
    use winit::keyboard::{Key, NativeKey};

    assert_eq!(winit_typed_letter(&Key::Character("Z".into())), Some('z'));
    assert_eq!(winit_typed_letter(&Key::Character("z".into())), Some('z'));
    assert_eq!(winit_typed_letter(&Key::Character("1".into())), None);
    // Cyrillic С (U+0421) — not ASCII, so no Latin letter.
    assert_eq!(winit_typed_letter(&Key::Character("С".into())), None);
    // More than one character: not a single key's letter.
    assert_eq!(winit_typed_letter(&Key::Character("ab".into())), None);
    assert_eq!(
        winit_typed_letter(&Key::Unidentified(NativeKey::Unidentified)),
        None
    );
}

// ── Issue #1170, "B": a window-bar item on macOS/Windows skips rinch's
//    own chord, leaving it to the OS alone ──────────────────────────────

/// The pure decision [`skips_rinch_chord`] makes, exhaustively: only a
/// window-bar item (`native_bar: true`) whose native accelerator has
/// actually attached (`accelerator_attached: true`) skips rinch's own
/// chord. A tray item, or a window-bar item whose attach did not happen
/// or did not succeed, always keeps matching through the registry.
///
/// This is the host-independent half of "B" — see
/// [`attach_menu_to_window`]'s Windows/macOS docs for where the second
/// bool is actually recorded, which this (Linux) host's test suite
/// cannot exercise directly — only this boolean rule can. A macOS and a
/// Windows host both still need a manual check that an item's native
/// accelerator fires its callback exactly once, not twice.
#[test]
fn skips_rinch_chord_is_true_only_for_a_native_bar_item_whose_accelerator_attached() {
    assert!(skips_rinch_chord(true, true), "native bar + attached");
    assert!(
        !skips_rinch_chord(true, false),
        "native bar, but the attach did not happen or did not succeed \
         (Linux, a non-Win32 handle, a failed init_for_hwnd) — rinch must still match"
    );
    assert!(
        !skips_rinch_chord(false, true),
        "a tray item is never attached to a window at all"
    );
    assert!(!skips_rinch_chord(false, false));
}

/// The fact-based half, end to end (review of #1304, finding 2): a
/// `native_bar` chord fires through rinch's own registry right up until
/// the native accelerator actually attaches, and only then goes silent —
/// never unconditionally from `target_os` alone. This is exactly the
/// case a window whose attach failed (a non-Win32 handle, a failed
/// `init_for_hwnd`) depends on: without it, such a window's shortcut
/// would be unreachable by any path.
///
/// Mutant this kills: deciding the skip from `native_bar` alone (ignoring
/// [`native_accelerator_attached`]) fires neither assertion below.
#[cfg(feature = "native-menus")]
#[test]
fn a_native_bar_chord_fires_until_the_accelerator_actually_attaches_then_goes_silent() {
    let (fired, cb) = probe();
    let mut registration = MenuRegistration::default();
    registration.register_callback("mac-quit-1304", cb, None, CallbackFrame::current());
    registration.register_shortcut_native_bar("Ctrl+Q", "mac-quit-1304", true);

    // Before `attach_menu_to_window` ever records success — the Linux
    // default, and a Windows window whose handle was not `Win32` — the
    // chord fires: nothing else is going to.
    assert!(match_shortcut_code(true, false, false, false, "KeyQ", None));
    assert_eq!(fired.get(), 1);

    // Once the native accelerator actually attaches, the OS owns this
    // item and rinch stops matching it.
    mark_native_accelerator_attached();
    assert!(!match_shortcut_code(
        true, false, false, false, "KeyQ", None
    ));
    assert_eq!(fired.get(), 1);
}

/// The same attached flag must not silence a non-`native_bar` chord — a
/// tray item or the DOM bar's, neither of which `attach_menu_to_window`
/// ever touches.
///
/// Mutant this kills: reading only `accelerator_attached` in
/// `skips_rinch_chord` (dropping the `native_bar &&`) silences this too.
#[cfg(feature = "native-menus")]
#[test]
fn a_non_native_bar_chord_keeps_matching_after_the_accelerator_attaches() {
    let (fired, cb) = probe();
    let mut registration = MenuRegistration::default();
    registration.register_callback("tray-quit-1304", cb, None, CallbackFrame::current());
    registration.register_shortcut("Ctrl+Alt+Shift+F9", "tray-quit-1304");

    mark_native_accelerator_attached();
    assert!(match_shortcut_code(true, false, true, true, "F9", None));
    assert_eq!(fired.get(), 1);
}
