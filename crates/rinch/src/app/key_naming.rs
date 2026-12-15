//! Naming a key event: the string the keyboard hook and a focus target's
//! `on_key` hear (`hook_key_str`), the editor's key binding for it
//! (`editor_key_binding`), and the cursor `Motion` an arrow or Home/End key means.

use super::*;

/// A cursor motion produced by an arrow/Home/End key (design §7 keyboard).
#[cfg(feature = "windowing")]
#[derive(Clone, Copy)]
pub(crate) enum Motion {
    CharLeft,
    CharRight,
    WordLeft,
    WordRight,
    LineUp,
    LineDown,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
}

/// Derive the key string handed to the user keyboard hook (and the focus
/// registry's `on_key`) from a key event's keycode + text + layout-mapped
/// key value, spelled the way a browser spells `KeyboardEvent.key` — the
/// spacebar included, which is `" "` (its `code` is `"Space"`), as `rinch-web`
/// reports it by forwarding `event.key()`. Desktop named it `"Space"` until
/// issue #1161. Four steps, in order:
///
/// 1. **A named key wins over the text it would insert** — Tab reports
///    `"Tab"`, not `"\t"`. The spacebar's "name" is its character, `" "`, so a
///    release (which carries no text) and a chord (whose text a modifier
///    suppressed) spell it the same as a plain press.
/// 2. **A printable `text` wins for character keys**, so a non-QWERTY layout
///    reports the letter the user actually typed rather than the physical
///    QWERTY position — the same rule [`editor_key_binding`] follows. This is
///    also how punctuation is named: it arrives as `KeyCode::Other` from
///    hardware and from the debug channel alike, with the character in `text`.
/// 3. **`logical_key` — the layout-produced key value — is next.** A modifier
///    suppresses `text`, but winit's logical key survives it, so this is what
///    keeps step 2's promise for a *chord*: on AZERTY, `Ctrl` plus the key
///    labelled A reports `"a"`, not the `"q"` sitting at that physical
///    position. Without it the interceptor would contradict
///    [`editor_key_binding`], which reads the same field, about which letter
///    was pressed. The field is already `KeyboardEvent.key`-spelled at the
///    source, so it passes through **verbatim**: `Shift+A` is `"A"`,
///    `Shift+1` is `"!"` where the layout puts one, a dead key is `"Dead"` —
///    and a key rinch has no `KeyCode` for but winit names (CapsLock, a media
///    key) now reports that name instead of being invisible.
/// 4. **The physical key's own US-layout spelling is the last resort**, for
///    events that carry no logical key at all (the debug channel, injected and
///    embedded events): `Ctrl+S` → `"s"`, `Ctrl+1` → `"1"`, `F5` → `"F5"`.
///
/// Steps 3–4 are issue #336: before them, every key outside the twelve
/// Ctrl+letter combos rinch itself binds returned `None` under a modifier, and
/// the document-level interceptor was never even *invoked* for it — `Ctrl+S`
/// was unobservable.
///
/// **Case passes through untouched.** #336's `logical_key` was a lowercased
/// single ASCII letter, so a press took step 2 and kept its capital while its
/// release (which has no text) took step 3 and lost it: `Shift+A` went down as
/// `"A"` and came up as `"a"`. That defeats the one thing a release is for —
/// pairing it with its press (issue #337) — and it made desktop disagree with
/// `rinch-web`, which passes `event.key()` through untouched. The cure was
/// widening the field to the full case-accurate key value, so the two steps
/// agree *by construction*; a consumer wanting a case-insensitive identity
/// folds at the comparison site, as [`editor_key_binding`] does.
///
/// Returns `None` only for a key rinch has no `KeyCode` for — `KeyCode::Other`
/// — carrying no printable text and no logical key value. Under a modifier
/// that is every punctuation key except `-` and `=` when the event's source
/// supplies no `logical_key` (the debug channel); a real winit event names
/// them through step 3.
pub(crate) fn hook_key_str(
    key: KeyCode,
    text: Option<&str>,
    logical_key: Option<&str>,
) -> Option<String> {
    if let Some(named) = named_key_str(key) {
        return Some(named.to_string());
    }
    if let Some(t) = text.filter(|t| !t.is_empty() && t.chars().all(|c| !c.is_control())) {
        return Some(t.to_string());
    }
    if let Some(l) = logical_key.filter(|l| !l.is_empty() && l.chars().all(|c| !c.is_control())) {
        return Some(l.to_string());
    }
    character_key_str(key).map(str::to_string)
}

/// Keys whose `KeyboardEvent.key` spelling is fixed by the key itself, so it
/// wins over whatever text they would insert. For every key but the spacebar
/// that is a name; the spacebar's is the space character (#1161).
fn named_key_str(key: KeyCode) -> Option<&'static str> {
    Some(match key {
        KeyCode::ArrowLeft => "ArrowLeft",
        KeyCode::ArrowRight => "ArrowRight",
        KeyCode::ArrowUp => "ArrowUp",
        KeyCode::ArrowDown => "ArrowDown",
        KeyCode::Home => "Home",
        KeyCode::End => "End",
        KeyCode::Enter => "Enter",
        KeyCode::Backspace => "Backspace",
        KeyCode::Delete => "Delete",
        KeyCode::Tab => "Tab",
        KeyCode::Escape => "Escape",
        KeyCode::PageUp => "PageUp",
        KeyCode::PageDown => "PageDown",
        KeyCode::Space => " ",
        // Modifier keys (as physical key presses)
        KeyCode::ShiftLeft | KeyCode::ShiftRight => "Shift",
        KeyCode::ControlLeft | KeyCode::ControlRight => "Control",
        KeyCode::AltLeft | KeyCode::AltRight => "Alt",
        // Function keys insert no text, so their name is all they ever have.
        KeyCode::F1 => "F1",
        KeyCode::F2 => "F2",
        KeyCode::F3 => "F3",
        KeyCode::F4 => "F4",
        KeyCode::F5 => "F5",
        KeyCode::F6 => "F6",
        KeyCode::F7 => "F7",
        KeyCode::F8 => "F8",
        KeyCode::F9 => "F9",
        KeyCode::F10 => "F10",
        KeyCode::F11 => "F11",
        KeyCode::F12 => "F12",
        KeyCode::ContextMenu => "ContextMenu",
        _ => return None,
    })
}

/// The character a physical key produces on a US layout. Only reached when a
/// modifier suppressed the event's `text` (or there was none to begin with —
/// a `KeyUp` carries no text at all) *and* the event carries no layout-mapped
/// `logical_key` either, so a chord still reports a key. Being physical, this
/// is the step that gets a non-QWERTY layout wrong, which is why step 3 sits
/// in front of it.
fn character_key_str(key: KeyCode) -> Option<&'static str> {
    Some(match key {
        KeyCode::KeyA => "a",
        KeyCode::KeyB => "b",
        KeyCode::KeyC => "c",
        KeyCode::KeyD => "d",
        KeyCode::KeyE => "e",
        KeyCode::KeyF => "f",
        KeyCode::KeyG => "g",
        KeyCode::KeyH => "h",
        KeyCode::KeyI => "i",
        KeyCode::KeyJ => "j",
        KeyCode::KeyK => "k",
        KeyCode::KeyL => "l",
        KeyCode::KeyM => "m",
        KeyCode::KeyN => "n",
        KeyCode::KeyO => "o",
        KeyCode::KeyP => "p",
        KeyCode::KeyQ => "q",
        KeyCode::KeyR => "r",
        KeyCode::KeyS => "s",
        KeyCode::KeyT => "t",
        KeyCode::KeyU => "u",
        KeyCode::KeyV => "v",
        KeyCode::KeyW => "w",
        KeyCode::KeyX => "x",
        KeyCode::KeyY => "y",
        KeyCode::KeyZ => "z",
        KeyCode::Digit0 => "0",
        KeyCode::Digit1 => "1",
        KeyCode::Digit2 => "2",
        KeyCode::Digit3 => "3",
        KeyCode::Digit4 => "4",
        KeyCode::Digit5 => "5",
        KeyCode::Digit6 => "6",
        KeyCode::Digit7 => "7",
        KeyCode::Digit8 => "8",
        KeyCode::Digit9 => "9",
        KeyCode::Equal => "=",
        KeyCode::Minus => "-",
        _ => return None,
    })
}

/// Translate a platform key event into an editor-core `KeyBinding` for keymap lookup.
///
/// **Letters resolve LOGICALLY** (`logical_key`, the layout-mapped letter from winit) so
/// `Mod-b` is correct on every layout — on Dvorak/AZERTY the key labelled B fires bold,
/// not the physical QWERTY-B position. **Digits, symbols, and named keys resolve
/// PHYSICALLY** (`KeyCode`), because the shifted glyph is layout-dependent — `Mod-Shift-8`
/// must match the `8` key regardless of what Shift+8 types. This mirrors the web view
/// (logical `event.key()` for letters, physical `event.code()` otherwise). Returns `None`
/// for keys with no bindable identity, which then fall through to text input.
/// The one `char` of a one-`char` string, or `None` — the shape a
/// single-letter test on a DOM key string takes (`"A"` yes, `"F5"` no).
#[cfg(feature = "windowing")]
fn single_char(s: &str) -> Option<char> {
    let mut it = s.chars();
    match (it.next(), it.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

#[cfg(feature = "windowing")]
pub(super) fn editor_key_binding(
    key: KeyCode,
    logical_key: Option<&str>,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> Option<rinch_editor_core::KeyBinding> {
    use rinch_editor_core::{Key, KeyBinding, Modifiers};
    // A layout-mapped ASCII letter wins over the physical position. The field
    // is case-accurate (`"A"` under Shift, issue #337) while a keymap chord is
    // a case-insensitive identity plus a shift *flag*, so this is the
    // comparison site that folds — the source must not, or a press and its
    // release would spell differently.
    if let Some(c) = logical_key
        .and_then(single_char)
        .filter(char::is_ascii_alphabetic)
    {
        return Some(KeyBinding::new(
            Key::Char(c.to_ascii_lowercase()),
            Modifiers {
                primary: ctrl,
                shift,
                alt,
            },
        ));
    }
    let k = match key {
        KeyCode::KeyA => Key::Char('a'),
        KeyCode::KeyB => Key::Char('b'),
        KeyCode::KeyC => Key::Char('c'),
        KeyCode::KeyD => Key::Char('d'),
        KeyCode::KeyE => Key::Char('e'),
        KeyCode::KeyF => Key::Char('f'),
        KeyCode::KeyG => Key::Char('g'),
        KeyCode::KeyH => Key::Char('h'),
        KeyCode::KeyI => Key::Char('i'),
        KeyCode::KeyJ => Key::Char('j'),
        KeyCode::KeyK => Key::Char('k'),
        KeyCode::KeyL => Key::Char('l'),
        KeyCode::KeyM => Key::Char('m'),
        KeyCode::KeyN => Key::Char('n'),
        KeyCode::KeyO => Key::Char('o'),
        KeyCode::KeyP => Key::Char('p'),
        KeyCode::KeyQ => Key::Char('q'),
        KeyCode::KeyR => Key::Char('r'),
        KeyCode::KeyS => Key::Char('s'),
        KeyCode::KeyT => Key::Char('t'),
        KeyCode::KeyU => Key::Char('u'),
        KeyCode::KeyV => Key::Char('v'),
        KeyCode::KeyW => Key::Char('w'),
        KeyCode::KeyX => Key::Char('x'),
        KeyCode::KeyY => Key::Char('y'),
        KeyCode::KeyZ => Key::Char('z'),
        KeyCode::Digit0 => Key::Char('0'),
        KeyCode::Digit1 => Key::Char('1'),
        KeyCode::Digit2 => Key::Char('2'),
        KeyCode::Digit3 => Key::Char('3'),
        KeyCode::Digit4 => Key::Char('4'),
        KeyCode::Digit5 => Key::Char('5'),
        KeyCode::Digit6 => Key::Char('6'),
        KeyCode::Digit7 => Key::Char('7'),
        KeyCode::Digit8 => Key::Char('8'),
        KeyCode::Digit9 => Key::Char('9'),
        KeyCode::Minus => Key::Char('-'),
        KeyCode::Equal => Key::Char('='),
        KeyCode::Enter => Key::Enter,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Tab => Key::Tab,
        KeyCode::Escape => Key::Escape,
        KeyCode::Space => Key::Space,
        KeyCode::ArrowLeft => Key::ArrowLeft,
        KeyCode::ArrowRight => Key::ArrowRight,
        KeyCode::ArrowUp => Key::ArrowUp,
        KeyCode::ArrowDown => Key::ArrowDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        _ => return None,
    };
    Some(KeyBinding::new(
        k,
        Modifiers {
            primary: ctrl,
            shift,
            alt,
        },
    ))
}

#[cfg(test)]
mod hook_key_str_tests {
    use super::hook_key_str;
    use rinch_platform::KeyCode;

    fn k(key: KeyCode, text: Option<&str>) -> Option<String> {
        hook_key_str(key, text, None)
    }

    /// The same call with the layout-mapped key value the shell passes
    /// alongside a real `KeyDown` (`winit_logical_key_str`).
    fn kl(key: KeyCode, text: Option<&str>, logical: &str) -> Option<String> {
        hook_key_str(key, text, Some(logical))
    }

    #[test]
    fn other_keycode_falls_through_to_the_text_field() {
        // Punctuation — hardware and debug channel alike — arrives as
        // `KeyCode::Other` with the character in `text`; the hook must see the
        // character, not a named key (issue #151).
        assert_eq!(k(KeyCode::Other, Some(".")), Some(".".to_string()));
    }

    #[test]
    fn other_keycode_without_text_is_the_one_unnamed_key() {
        // The only remaining `None`: a key with no `KeyCode` identity and no
        // printable text to borrow one from.
        assert_eq!(k(KeyCode::Other, None), None);
        assert_eq!(k(KeyCode::Other, Some("")), None);
        assert_eq!(k(KeyCode::Other, Some("\u{1}")), None);
    }

    #[test]
    fn spacebar_reports_the_browser_key_whatever_the_event_carries() {
        // `KeyboardEvent.key` for the spacebar is " " (its `code` is "Space"),
        // and #1161 made desktop agree with rinch-web. The fixed arm must win
        // on every shape: a press (text " "), a release or chord (no text), an
        // event whose text is something else entirely.
        assert_eq!(k(KeyCode::Space, Some(" ")), Some(" ".to_string()));
        assert_eq!(k(KeyCode::Space, None), Some(" ".to_string()));
        assert_eq!(k(KeyCode::Space, Some("x")), Some(" ".to_string()));
        // Same for Tab, whose text is a control character anyway.
        assert_eq!(k(KeyCode::Tab, Some("\t")), Some("Tab".to_string()));
    }

    #[test]
    fn the_layout_letter_wins_over_the_physical_position() {
        // Unmodified, `text` is what the layout actually produced: the AZERTY
        // key at the physical QWERTY-Q position types 'a', and that is what a
        // hook must see. (The same rule `editor_key_binding` follows.)
        assert_eq!(k(KeyCode::KeyQ, Some("a")), Some("a".to_string()));
        // Shift is not suppressed, so the capital survives.
        assert_eq!(k(KeyCode::KeyA, Some("A")), Some("A".to_string()));
    }

    #[test]
    fn a_modifier_chord_still_names_its_key() {
        // Issue #336: a modifier suppresses `text`, and before the physical
        // fallback every key outside the twelve Ctrl+letters rinch binds
        // returned `None` — so the interceptor was never invoked for Ctrl+S at
        // all. Every letter, digit and symbol now reports a spelling.
        assert_eq!(k(KeyCode::KeyS, None), Some("s".to_string()));
        assert_eq!(k(KeyCode::KeyC, None), Some("c".to_string()));
        assert_eq!(k(KeyCode::Digit1, None), Some("1".to_string()));
        assert_eq!(k(KeyCode::Digit0, None), Some("0".to_string()));
        assert_eq!(k(KeyCode::Equal, None), Some("=".to_string()));
        assert_eq!(k(KeyCode::Minus, None), Some("-".to_string()));
    }

    #[test]
    fn function_keys_report_their_name() {
        // They insert no text, so before #336 they reported nothing at all.
        assert_eq!(k(KeyCode::F1, None), Some("F1".to_string()));
        assert_eq!(k(KeyCode::F5, None), Some("F5".to_string()));
        assert_eq!(k(KeyCode::F12, None), Some("F12".to_string()));
    }

    #[test]
    fn every_named_keycode_reports_a_spelling_with_no_text() {
        // The contract in one assertion: a `KeyUp` carries no text at all, so
        // anything that returns `None` here is invisible to a release.
        let named = [
            KeyCode::ArrowLeft,
            KeyCode::ArrowRight,
            KeyCode::ArrowUp,
            KeyCode::ArrowDown,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::Enter,
            KeyCode::Backspace,
            KeyCode::Delete,
            KeyCode::Tab,
            KeyCode::Escape,
            KeyCode::Space,
            KeyCode::ShiftLeft,
            KeyCode::ShiftRight,
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
        ];
        for key in named {
            assert!(k(key, None).is_some(), "{key:?} reports no key string");
        }
        for key in [
            KeyCode::KeyA,
            KeyCode::KeyZ,
            KeyCode::Digit5,
            KeyCode::F7,
            KeyCode::Equal,
            KeyCode::Minus,
        ] {
            assert!(k(key, None).is_some(), "{key:?} reports no key string");
        }
    }

    #[test]
    fn a_chord_reports_the_keycap_letter_not_the_physical_position() {
        // AZERTY puts the key labelled A at the physical QWERTY-Q position. A
        // modifier suppresses `text`, but winit's layout-mapped letter
        // survives it and the shell hands it over — and `editor_key_binding`
        // acts on exactly that field, so the interceptor has to agree with it
        // or one keystroke means two different letters inside one runtime.
        assert_eq!(kl(KeyCode::KeyQ, None, "a"), Some("a".to_string()));
        // On a US layout the two agree and nothing changes.
        assert_eq!(kl(KeyCode::KeyS, None, "s"), Some("s".to_string()));
        // Case passes through: `Ctrl+Shift+A` reports `"A"` where `Ctrl+A`
        // reports `"a"` — measured browser behaviour, and the only spelling
        // under which a shifted press and its release agree (issue #337).
        assert_eq!(kl(KeyCode::KeyQ, None, "A"), Some("A".to_string()));
        // With no logical key at all — the debug channel, an injected or
        // embedded event — the physical US fallback still names the chord.
        assert_eq!(k(KeyCode::KeyQ, None), Some("q".to_string()));
    }

    #[test]
    fn the_inserted_text_still_outranks_the_logical_letter() {
        // Unmodified, `text` carries dead-key composition that the logical
        // key value cannot; when both are present they normally agree.
        assert_eq!(kl(KeyCode::KeyA, Some("A"), "A"), Some("A".to_string()));
        // And a named key still outranks both.
        assert_eq!(
            kl(KeyCode::Enter, Some("x"), "y"),
            Some("Enter".to_string())
        );
        assert_eq!(kl(KeyCode::Space, Some("x"), "y"), Some(" ".to_string()));
    }

    #[test]
    fn the_widened_logical_value_passes_through_verbatim() {
        // A shifted non-letter chord — or its release, which never has text —
        // names the layout's glyph, not the physical digit under it. The old
        // single-ASCII-letter field dropped `'!'` entirely, so a release fell
        // to the physical table and disagreed with its own press.
        assert_eq!(kl(KeyCode::Digit1, None, "!"), Some("!".to_string()));
        // A key rinch has no `KeyCode` for but winit names is visible now.
        assert_eq!(
            kl(KeyCode::Other, None, "CapsLock"),
            Some("CapsLock".to_string())
        );
        // A dead key spells the way a browser spells one.
        assert_eq!(kl(KeyCode::Other, None, "Dead"), Some("Dead".to_string()));
        // The empty string and control characters are still no spelling at all.
        assert_eq!(kl(KeyCode::Other, None, ""), None);
        assert_eq!(kl(KeyCode::Other, None, "\u{1}"), None);
    }

    #[test]
    fn both_physical_modifier_keys_share_one_name() {
        assert_eq!(k(KeyCode::ShiftRight, None), k(KeyCode::ShiftLeft, None));
        assert_eq!(k(KeyCode::AltRight, None), Some("Alt".to_string()));
        assert_eq!(k(KeyCode::ControlRight, None), Some("Control".to_string()));
    }
}

#[cfg(all(test, feature = "windowing"))]
mod editor_key_binding_tests {
    use super::editor_key_binding;
    use rinch_editor_core::{Key, KeyBinding, Modifiers};
    use rinch_platform::KeyCode;

    #[test]
    fn logical_letter_wins_over_physical_position() {
        // Dvorak: the key that types 'b' sits at the physical QWERTY-N position, so
        // `key`=KeyN but `logical`=Some('b'). The logical letter must win → Mod-b.
        let b = editor_key_binding(KeyCode::KeyN, Some("b"), true, false, false).unwrap();
        assert_eq!(
            b,
            KeyBinding::new(
                Key::Char('b'),
                Modifiers {
                    primary: true,
                    shift: false,
                    alt: false
                }
            )
        );
    }

    #[test]
    fn falls_back_to_the_physical_key_without_a_logical_letter() {
        // No logical letter (e.g. an injected/synthetic key) → the physical KeyCode maps.
        let b = editor_key_binding(KeyCode::KeyB, None, true, false, false).unwrap();
        assert_eq!(b.key, Key::Char('b'));
    }

    #[test]
    fn digits_use_the_physical_key_ignoring_a_non_letter_logical() {
        // Shift+8 has a logical '*' (not a letter) → fall back to the physical Digit8='8'
        // so `Mod-Shift-8` matches regardless of the shifted glyph.
        let b = editor_key_binding(KeyCode::Digit8, Some("*"), true, true, false).unwrap();
        assert_eq!(b.key, Key::Char('8'));
        assert!(b.mods.primary && b.mods.shift);
    }

    #[test]
    fn a_capital_folds_here_at_the_comparison_site() {
        // `logical_key` is case-accurate now (issue #337): Ctrl+Shift+B
        // arrives as `"B"`. The keymap's identity is the lowercase letter plus
        // the shift *flag*, so the fold happens here — not at the source,
        // where it made a press and its release spell differently.
        let b = editor_key_binding(KeyCode::KeyB, Some("B"), true, true, false).unwrap();
        assert_eq!(b.key, Key::Char('b'));
        assert!(b.mods.shift, "the shift flag still carries the case intent");
    }

    #[test]
    fn a_named_logical_value_is_not_mistaken_for_a_letter() {
        // The widened field can carry `"Enter"`; only a *single* ASCII letter
        // takes the logical arm — everything else keeps resolving physically.
        let b = editor_key_binding(KeyCode::Enter, Some("Enter"), false, false, false).unwrap();
        assert_eq!(b.key, Key::Enter);
    }
}
