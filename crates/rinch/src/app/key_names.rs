//! Keys named the way the W3C `KeyboardEvent.key` spells them ("Enter",
//! "ArrowLeft", "a"), turned into the [`PlatformEvent::KeyDown`] /
//! [`PlatformEvent::KeyUp`] a physical keystroke delivers.
//!
//! Shared by the two callers that synthesize keystrokes rather than receive
//! them from winit: the debug interface's `key_press`/`key_down`/`key_up`/
//! `type_text` (`debug_keyboard.rs`) and the public test harness
//! (`crate::testing`, issue #2553). Both go through
//! [`RinchApp::dispatch_named_key_down`], which checks the menu shortcuts first
//! exactly as the winit `KeyboardInput` arm does (issue #533) — the yield to
//! the focused control, the runtime-popup early return, the AltGr text filter
//! — so neither can drift from the other or from a real keyboard.

use super::*;

/// Map a printable character to a physical `KeyCode` for synthesizing keystrokes
/// (the `text` field carries the actual character). Characters without a
/// dedicated keycode map to `KeyCode::Other` — exactly how real hardware
/// delivers punctuation (`shell/rinch_runtime/winit_input.rs` translates unlisted winit
/// keys to `Other`) — so the keyboard hook's key string falls through to the
/// `text` field instead of masquerading as a named key. Space keeps its
/// explicit arm: an injected `' '` must still read as the spacebar —
/// `code = "Space"`, `key = " "` — matching a physical spacebar press (issue
/// #151; the `key` spelling is #1161's).
pub(crate) fn char_to_keycode(c: char) -> KeyCode {
    match c.to_ascii_lowercase() {
        ' ' => KeyCode::Space,
        'a' => KeyCode::KeyA,
        'b' => KeyCode::KeyB,
        'c' => KeyCode::KeyC,
        'd' => KeyCode::KeyD,
        'e' => KeyCode::KeyE,
        'f' => KeyCode::KeyF,
        'g' => KeyCode::KeyG,
        'h' => KeyCode::KeyH,
        'i' => KeyCode::KeyI,
        'j' => KeyCode::KeyJ,
        'k' => KeyCode::KeyK,
        'l' => KeyCode::KeyL,
        'm' => KeyCode::KeyM,
        'n' => KeyCode::KeyN,
        'o' => KeyCode::KeyO,
        'p' => KeyCode::KeyP,
        'q' => KeyCode::KeyQ,
        'r' => KeyCode::KeyR,
        's' => KeyCode::KeyS,
        't' => KeyCode::KeyT,
        'u' => KeyCode::KeyU,
        'v' => KeyCode::KeyV,
        'w' => KeyCode::KeyW,
        'x' => KeyCode::KeyX,
        'y' => KeyCode::KeyY,
        'z' => KeyCode::KeyZ,
        '0' => KeyCode::Digit0,
        '1' => KeyCode::Digit1,
        '2' => KeyCode::Digit2,
        '3' => KeyCode::Digit3,
        '4' => KeyCode::Digit4,
        '5' => KeyCode::Digit5,
        '6' => KeyCode::Digit6,
        '7' => KeyCode::Digit7,
        '8' => KeyCode::Digit8,
        '9' => KeyCode::Digit9,
        _ => KeyCode::Other,
    }
}

/// Map a debug `key_press` key-name string to a `KeyCode`. Single-character
/// names go through [`char_to_keycode`] (punctuation → `KeyCode::Other`, with
/// the character delivered via the event's `text` field); unknown multi-char
/// names return `None` so the caller can fail loud instead of synthesizing a
/// silent no-text `Other` press.
pub(crate) fn keyname_to_keycode(key: &str) -> Option<KeyCode> {
    Some(match key {
        "ArrowLeft" => KeyCode::ArrowLeft,
        "ArrowRight" => KeyCode::ArrowRight,
        "ArrowUp" => KeyCode::ArrowUp,
        "ArrowDown" => KeyCode::ArrowDown,
        "Home" => KeyCode::Home,
        "End" => KeyCode::End,
        "PageUp" => KeyCode::PageUp,
        "PageDown" => KeyCode::PageDown,
        "Enter" => KeyCode::Enter,
        "Backspace" => KeyCode::Backspace,
        "Delete" => KeyCode::Delete,
        "Tab" => KeyCode::Tab,
        "Escape" => KeyCode::Escape,
        "Space" => KeyCode::Space,
        "F1" => KeyCode::F1,
        "F2" => KeyCode::F2,
        "F3" => KeyCode::F3,
        "F4" => KeyCode::F4,
        "F5" => KeyCode::F5,
        "F6" => KeyCode::F6,
        "F7" => KeyCode::F7,
        "F8" => KeyCode::F8,
        "F9" => KeyCode::F9,
        "F10" => KeyCode::F10,
        "F11" => KeyCode::F11,
        "F12" => KeyCode::F12,
        "ContextMenu" => KeyCode::ContextMenu,
        k if k.chars().count() == 1 => char_to_keycode(k.chars().next().unwrap()),
        _ => return None,
    })
}

/// The W3C `KeyboardEvent.code` name for a debug `key_press` key name — the
/// same string [`crate::menu::match_shortcut_code`] (and the winit shell's own
/// `KeyboardInput` translation) key menu-chord matching off of.
///
/// Issue #533: `key_press` used to build a `PlatformEvent::KeyDown` directly
/// and hand it to `handle_event`, entering the pipeline *downstream* of the
/// menu-shortcut check the real winit `WindowEvent::KeyboardInput` arm makes
/// first — so an injected `Ctrl+D` never reached a registered "Ctrl+D" menu
/// item, whether or not the app's real shortcut worked. Mirrors
/// [`keyname_to_keycode`]'s table exactly (named keys verbatim, a single
/// character through [`char_to_w3c_code`]) so the two stay in lockstep; a
/// punctuation character has no entry here either, since `char_to_keycode`
/// never gave it a dedicated `KeyCode` and a debug `key_press` could not
/// reach a punctuation-bound chord before this change and still cannot.
pub(crate) fn keyname_to_w3c_code(key: &str) -> Option<&'static str> {
    Some(match key {
        "ArrowLeft" => "ArrowLeft",
        "ArrowRight" => "ArrowRight",
        "ArrowUp" => "ArrowUp",
        "ArrowDown" => "ArrowDown",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "PageUp",
        "PageDown" => "PageDown",
        "Enter" => "Enter",
        "Backspace" => "Backspace",
        "Delete" => "Delete",
        "Tab" => "Tab",
        "Escape" => "Escape",
        "Space" => "Space",
        "F1" => "F1",
        "F2" => "F2",
        "F3" => "F3",
        "F4" => "F4",
        "F5" => "F5",
        "F6" => "F6",
        "F7" => "F7",
        "F8" => "F8",
        "F9" => "F9",
        "F10" => "F10",
        "F11" => "F11",
        "F12" => "F12",
        "ContextMenu" => "ContextMenu",
        k if k.chars().count() == 1 => char_to_w3c_code(k.chars().next().unwrap())?,
        _ => return None,
    })
}

/// The W3C `code` name for a single character, mirroring [`char_to_keycode`]'s
/// table one-for-one (and returning `None` exactly where that one falls back
/// to `KeyCode::Other`).
pub(crate) fn char_to_w3c_code(c: char) -> Option<&'static str> {
    Some(match c.to_ascii_lowercase() {
        ' ' => "Space",
        'a' => "KeyA",
        'b' => "KeyB",
        'c' => "KeyC",
        'd' => "KeyD",
        'e' => "KeyE",
        'f' => "KeyF",
        'g' => "KeyG",
        'h' => "KeyH",
        'i' => "KeyI",
        'j' => "KeyJ",
        'k' => "KeyK",
        'l' => "KeyL",
        'm' => "KeyM",
        'n' => "KeyN",
        'o' => "KeyO",
        'p' => "KeyP",
        'q' => "KeyQ",
        'r' => "KeyR",
        's' => "KeyS",
        't' => "KeyT",
        'u' => "KeyU",
        'v' => "KeyV",
        'w' => "KeyW",
        'x' => "KeyX",
        'y' => "KeyY",
        'z' => "KeyZ",
        '0' => "Digit0",
        '1' => "Digit1",
        '2' => "Digit2",
        '3' => "Digit3",
        '4' => "Digit4",
        '5' => "Digit5",
        '6' => "Digit6",
        '7' => "Digit7",
        '8' => "Digit8",
        '9' => "Digit9",
        _ => return None,
    })
}

/// The physical key a synthesized character is typed with on a US keyboard,
/// as `KeyboardEvent.code` names it (`","` and `"<"` are `"Comma"`), and `""`
/// for a character that keyboard does not type: what the event reports
/// (#3876). [`char_to_w3c_code`] is the menu chords' table, and a synthesized
/// press matches no punctuation-bound chord.
pub(crate) fn char_code(c: char) -> &'static str {
    char_to_w3c_code(c).unwrap_or(match c {
        '!' => "Digit1",
        '@' => "Digit2",
        '#' => "Digit3",
        '$' => "Digit4",
        '%' => "Digit5",
        '^' => "Digit6",
        '&' => "Digit7",
        '*' => "Digit8",
        '(' => "Digit9",
        ')' => "Digit0",
        '-' | '_' => "Minus",
        '=' | '+' => "Equal",
        '[' | '{' => "BracketLeft",
        ']' | '}' => "BracketRight",
        '\\' | '|' => "Backslash",
        ';' | ':' => "Semicolon",
        '\'' | '"' => "Quote",
        '`' | '~' => "Backquote",
        ',' | '<' => "Comma",
        '.' | '>' => "Period",
        '/' | '?' => "Slash",
        _ => "",
    })
}

/// The `code` a press and a release of the key `key` names report.
pub(crate) fn key_name_code(key: &str) -> &'static str {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => char_code(c),
        _ => keyname_to_w3c_code(key).unwrap_or(""),
    }
}

/// The release of the key `key` names, spelled as its press is, or `None` for
/// a name [`keyname_to_keycode`] does not know.
pub(crate) fn named_key_up(key: &str, modifiers: Modifiers) -> Option<PlatformEvent> {
    Some(
        PlatformEvent::KeyUp {
            key: keyname_to_keycode(key)?,
            logical_key: named_logical_key(key, modifiers.shift),
            modifiers,
        }
        .with_code(key_name_code(key)),
    )
}

/// The single lowercase ASCII letter a debug `key_press`'s `key` name spells,
/// or `None` for anything else — the debug equivalent of winit's
/// `key_without_modifiers` / a browser's lowercased `event.key()` that
/// `crate::menu::chord_key_matches` reads for issue #1170's layout-character
/// matching. MCP has no layout to consult, so (as `logical_key` below already
/// assumes) the key name IS the character: `key_press(key: "D", shift: true)`
/// types the same letter a QWERTY `Shift+D` does.
pub(crate) fn keyname_typed_letter(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    c.is_ascii_alphabetic().then(|| c.to_ascii_lowercase())
}

/// The `logical_key` a key name resolves to with Shift `shift`, shared by the
/// press (`key_press`/`key_down`, the harness's `key_down`) and the release
/// (`key_up`, issue #485): a release must spell the same `logical_key` as its
/// press, or a consumer pairing them by that string (issue #337) never sees
/// them match.
///
/// What winit's `Key` spells, through `winit_logical_key_str`: a character is
/// itself (MCP and the harness have no layout to consult, so the name *is* the
/// character), a single ASCII letter uppercased while Shift is held, as a
/// QWERTY layout gives it; `"Space"` is `" "` (winit's `Character(" ")`); any
/// other named key is its W3C name (`"Enter"`, `"ArrowLeft"`).
pub(crate) fn named_logical_key(key: &str, shift: bool) -> Option<String> {
    let mut it = key.chars();
    match (it.next(), it.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() && shift => {
            Some(c.to_ascii_uppercase().to_string())
        }
        (Some(c), None) if !c.is_control() => Some(c.to_string()),
        (Some(_), None) | (None, _) => None,
        _ if key == "Space" => Some(" ".to_string()),
        _ => Some(key.to_string()),
    }
}

/// The text a press of the key `key` names types with Shift `shift`: a
/// character types itself (an ASCII letter uppercased under Shift), Space a
/// space, Enter a line break, and the other named keys nothing.
pub(crate) fn named_key_text(key: &str, shift: bool) -> Option<String> {
    match key {
        "Enter" => Some("\n".to_string()),
        "Space" => Some(" ".to_string()),
        k if k.chars().count() == 1 => named_logical_key(k, shift),
        _ => None,
    }
}

/// What [`RinchApp::dispatch_named_key_down`] made of a key name.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NamedKeyDown {
    /// A `KeyDown` went to the app. The release a caller owes it is a
    /// `KeyUp` of this key, logical key and modifiers.
    Dispatched {
        key: KeyCode,
        logical_key: Option<String>,
        modifiers: Modifiers,
    },
    /// A menu shortcut took the chord before the app saw it: no `KeyDown` was
    /// dispatched, so nothing is armed and no release is owed — as with a
    /// real keystroke a menu owns.
    MenuShortcut,
    /// Not a key name [`keyname_to_keycode`] knows.
    UnknownKey,
}

impl RinchApp {
    /// Press the key `key` names with `modifiers` held: check the menu
    /// shortcuts first — exactly as the real winit `WindowEvent::KeyboardInput`
    /// arm does in `rinch_runtime/window_events.rs` (issue #533) — and otherwise dispatch a
    /// `PlatformEvent::KeyDown` through `handle_event`. The actions it asked
    /// for are appended to `actions`. The chord check is
    /// `RinchApp::try_menu_shortcut`'s: no chord under an open runtime popup
    /// (#822), and a keystroke the focused control keeps yields to it
    /// (#1169, #1290). The text goes through the AltGr filter (#934).
    pub(crate) fn dispatch_named_key_down(
        &mut self,
        key: &str,
        modifiers: Modifiers,
        actions: &mut Vec<AppAction>,
        window_size: (u32, u32),
        scale_factor: f64,
    ) -> NamedKeyDown {
        let Modifiers {
            shift,
            ctrl,
            alt,
            meta,
        } = modifiers;
        // Unknown multi-char key names fail loud — a silent no-text `Other`
        // press would be indistinguishable from a dead key (#151).
        let Some(key_code) = keyname_to_keycode(key) else {
            return NamedKeyDown::UnknownKey;
        };
        // `key_owner` lets a keystroke the focused control keeps yield to it
        // (#1169, #1290), as `try_menu_shortcut` does for a real keystroke;
        // an open runtime popup (the text context menu, a `<select>` list)
        // owns the keyboard and runs no chord at all (#822). Both are
        // desktop-only machinery: an `android`/`embed` build without
        // `desktop` never yields. A named key types its own character, never
        // AltGr text, so `alt_graph_text` is `false`.
        #[cfg(feature = "windowing")]
        let (owner, popup_open) = (
            self.key_owner(),
            self.open_text_menu.is_some() || self.is_select_open(),
        );
        #[cfg(not(feature = "windowing"))]
        let (owner, popup_open) = (crate::menu::KeyOwner::None, false);
        if !popup_open && let Some(code) = keyname_to_w3c_code(key) {
            let yields = crate::menu::chord_yields_to(owner, ctrl, meta, alt, code, false);
            if !yields {
                let typed_letter = keyname_typed_letter(key);
                if crate::menu::match_shortcut_code(ctrl, meta, alt, shift, code, typed_letter) {
                    // A fresh press `handle_event` never sees: it drops a
                    // stale record of its key among the app-wide key
                    // listeners here, as the shell's chord does (#3062).
                    rinch_core::note_fresh_key_press(code);
                    return NamedKeyDown::MenuShortcut;
                }
            }
        }
        // The key is its own unmodified character, so Ctrl+Alt+c is a chord
        // and carries no text — as the shell's winit arm says (#934).
        let text = rinch_platform::alt_graph_filtered_text(
            rinch_platform::alt_graph_is_ctrl_alt(),
            modifiers,
            named_key_text(key, shift).as_deref(),
            Some(key),
        )
        .map(str::to_string);
        let logical_key = named_logical_key(key, shift);
        actions.extend(
            self.handle_event(
                PlatformEvent::KeyDown {
                    key: key_code,
                    logical_key: logical_key.clone(),
                    text,
                    modifiers,
                    repeat: rinch_platform::KeyRepeat::Fresh,
                }
                .with_code(key_name_code(key)),
                window_size,
                scale_factor,
            ),
        );
        NamedKeyDown::Dispatched {
            key: key_code,
            logical_key,
            modifiers,
        }
    }
}
