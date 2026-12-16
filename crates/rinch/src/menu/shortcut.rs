//! Parsing shortcut strings (`"Ctrl+Shift+K"`) into chords, and the key
//! tables that name a key on the desktop and on the web.

use super::*;

// ── Shortcut parsing ────────────────────────────────────────────────────────

/// A parsed keyboard shortcut for matching against keyboard events.
#[derive(Debug, Clone)]
pub(crate) struct ParsedShortcut {
    pub ctrl_or_cmd: bool,
    pub alt: bool,
    pub shift: bool,
    /// The key's W3C UI Events `code` name — `"KeyK"`, `"Digit1"`, `"Enter"`,
    /// `"ArrowUp"`, `"F5"`.
    ///
    /// A string rather than a `winit::keyboard::KeyCode` so this module — and
    /// with it the DOM menu bar — builds with no windowing stack at all. It
    /// costs nothing on either side: winit's `KeyCode` variants are named after
    /// exactly this table (`key_code_name` is the one-to-one map), and a browser
    /// `KeyboardEvent.code` *is* this string, so the web path needs no
    /// translation whatsoever.
    pub code: &'static str,
}

/// The muda accelerator a shortcut string labels its native menu item with.
///
/// Derived from [`parse_shortcut_for_matching`] — the parse the chord itself is
/// registered from — rather than handed to muda's own string parser, so the
/// label and the chord cannot disagree. They used to: muda accepted `"Ctrl+/"`
/// and labelled an item whose chord no keystroke could fire (#1160), and refused
/// rinch's own `Plus`, `Return` and `Del` spellings, leaving a live chord with
/// no label. `Ctrl`, `Cmd` and `Meta` all fold into one modifier on both sides,
/// which muda spells `CmdOrCtrl`: Cmd on macOS, Ctrl elsewhere.
#[cfg(feature = "native-menus")]
pub(super) fn parse_shortcut(shortcut: &str) -> Option<Accelerator> {
    use muda::accelerator::{Code, Modifiers};
    let parsed = parse_shortcut_or_warn(shortcut)?;
    let mut mods = Modifiers::empty();
    if parsed.ctrl_or_cmd {
        // Cmd on macOS, Ctrl elsewhere.
        mods |= muda::accelerator::CMD_OR_CTRL;
    }
    if parsed.alt {
        mods |= Modifiers::ALT;
    }
    if parsed.shift {
        mods |= Modifiers::SHIFT;
    }
    // Every code the table produces is a W3C `code` name, which is what
    // `Code`'s `FromStr` reads; `the_native_accelerator_names_the_key_the_chord_matches`
    // walks all of them.
    let key = Code::from_str(parsed.code).ok()?;
    Some(Accelerator::new(mods, key))
}

thread_local! {
    /// The shortcut strings [`parse_shortcut_or_warn`] has already warned
    /// about, so a menu rebuilt on every render warns once, not once a frame.
    pub(super) static WARNED_SHORTCUTS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// [`parse_shortcut_for_matching`], logging a warning the first time a string
/// does not parse.
///
/// A shortcut that names no key registers no chord, and the DOM menu bar still
/// prints the string beside its item — so without the warning the keystroke
/// simply does nothing and nothing says why. Once per distinct string per
/// thread.
pub(super) fn parse_shortcut_or_warn(shortcut: &str) -> Option<ParsedShortcut> {
    let parsed = parse_shortcut_for_matching(shortcut);
    if parsed.is_none() {
        let first = WARNED_SHORTCUTS
            .try_with(|warned| warned.borrow_mut().insert(shortcut.to_string()))
            .unwrap_or(false);
        if first {
            #[cfg(test)]
            WARNINGS_EMITTED.with(|n| n.set(n.get() + 1));
            let key = shortcut.rsplit('+').next().unwrap_or(shortcut);
            match shifted_key_hint(key) {
                Some(base) => tracing::warn!(
                    "menu shortcut {shortcut:?} registers no chord: {key:?} is a character, \
                     not a key — spell it as the key and Shift (\"Shift+{base}\" on a US layout)"
                ),
                None => tracing::warn!(
                    "menu shortcut {shortcut:?} registers no chord: it names no key rinch \
                     can match (see the Menus guide for the accepted keys)"
                ),
            }
        }
    }
    parsed
}

/// The unshifted key a US layout makes a shifted character with — `"?"` →
/// `"/"` — for the warning [`parse_shortcut_or_warn`] gives when a shortcut is
/// spelled with the character. A hint only: nothing *matches* through it,
/// because which key makes `?` depends on the layout, and a chord is a key.
///
/// A slice of pairs rather than a `match`: `the_two_key_tables_name_the_same_codes`
/// reads the key table out of this file by the shape of its arms, and this table
/// must not look like it.
pub(crate) fn shifted_key_hint(key: &str) -> Option<&'static str> {
    const SHIFTED_ON_US_LAYOUT: [(&str, &str); 20] = [
        ("~", "`"),
        ("!", "1"),
        ("@", "2"),
        ("#", "3"),
        ("$", "4"),
        ("%", "5"),
        ("^", "6"),
        ("&", "7"),
        ("*", "8"),
        ("(", "9"),
        (")", "0"),
        ("_", "-"),
        ("{", "["),
        ("}", "]"),
        ("|", "\\"),
        (":", ";"),
        ("\"", "'"),
        ("<", ","),
        (">", "."),
        ("?", "/"),
    ];
    SHIFTED_ON_US_LAYOUT
        .iter()
        .find(|(shifted, _)| *shifted == key)
        .map(|(_, base)| *base)
}

/// Parse a shortcut string into a ParsedShortcut for keyboard event matching.
pub(super) fn parse_shortcut_for_matching(shortcut: &str) -> Option<ParsedShortcut> {
    let parts: Vec<&str> = shortcut.split('+').collect();
    if parts.is_empty() {
        return None;
    }

    let mut ctrl_or_cmd = false;
    let mut alt = false;
    let mut shift = false;
    let mut key_str = "";

    for part in &parts {
        // The key is the last token. Anything after it — a second key
        // (`Ctrl+Shift+C+A`), a modifier written late (`Ctrl+N+Shift`), or an
        // unknown modifier taken as a key (`Hyper+N`) — is not a shortcut, and
        // [`parse_shortcut_or_warn`] says so. Taking the last key token instead
        // made `Hyper+N` a *bare* N, which swallowed every n typed while the
        // item was live.
        if !key_str.is_empty() {
            return None;
        }
        let part_lower = part.to_lowercase();
        match part_lower.as_str() {
            // One modifier on every platform: Ctrl or Command, whichever is held
            // (`match_shortcut_code` folds `meta` into `ctrl`). Every spelling
            // muda and Electron accept for either is taken here, so none of them
            // falls through to be read as the key.
            "cmd" | "command" | "ctrl" | "control" | "meta" | "super" | "cmdorctrl"
            | "cmdorcontrol" | "commandorctrl" | "commandorcontrol" => ctrl_or_cmd = true,
            "alt" | "option" => alt = true,
            "shift" => shift = true,
            _ => key_str = part,
        }
    }

    let code = key_spelling_code(key_str)?;

    Some(ParsedShortcut {
        ctrl_or_cmd,
        alt,
        shift,
        code,
    })
}

/// The W3C `code` name a shortcut string's key token spells (`"k"` →
/// `"KeyK"`, `"/"` → `"Slash"`, `"PageUp"` → `"PageUp"`), case-insensitively,
/// or `None` for a token that names no key a chord can match.
///
/// The one key vocabulary of the crate: a menu shortcut ([`parse_shortcut_for_matching`])
/// and a global hotkey (`crate::hotkey`, which adds its modifier keys and a few
/// keys a menu has no use for on top) read their key token through it, so a
/// key that works in one works in the other.
pub(crate) fn key_spelling_code(key_str: &str) -> Option<&'static str> {
    Some(match key_str.to_uppercase().as_str() {
        "A" => "KeyA",
        "B" => "KeyB",
        "C" => "KeyC",
        "D" => "KeyD",
        "E" => "KeyE",
        "F" => "KeyF",
        "G" => "KeyG",
        "H" => "KeyH",
        "I" => "KeyI",
        "J" => "KeyJ",
        "K" => "KeyK",
        "L" => "KeyL",
        "M" => "KeyM",
        "N" => "KeyN",
        "O" => "KeyO",
        "P" => "KeyP",
        "Q" => "KeyQ",
        "R" => "KeyR",
        "S" => "KeyS",
        "T" => "KeyT",
        "U" => "KeyU",
        "V" => "KeyV",
        "W" => "KeyW",
        "X" => "KeyX",
        "Y" => "KeyY",
        "Z" => "KeyZ",
        "0" => "Digit0",
        "1" => "Digit1",
        "2" => "Digit2",
        "3" => "Digit3",
        "4" => "Digit4",
        "5" => "Digit5",
        "6" => "Digit6",
        "7" => "Digit7",
        "8" => "Digit8",
        "9" => "Digit9",
        "=" | "EQUAL" | "PLUS" => "Equal",
        "-" | "MINUS" => "Minus",
        // Punctuation, by the key's unshifted character on a US layout or by
        // its code name (#1160). A shifted character (`?`, `<`, `:` …) is not
        // here on purpose: a chord is a key and modifiers, so `?` is spelled
        // `Shift+/` — see `shifted_key_hint`.
        "`" | "BACKQUOTE" => "Backquote",
        "\\" | "BACKSLASH" => "Backslash",
        "[" | "BRACKETLEFT" => "BracketLeft",
        "]" | "BRACKETRIGHT" => "BracketRight",
        "," | "COMMA" => "Comma",
        "." | "PERIOD" => "Period",
        "'" | "QUOTE" => "Quote",
        ";" | "SEMICOLON" => "Semicolon",
        "/" | "SLASH" => "Slash",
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
        "ENTER" | "RETURN" => "Enter",
        "ESCAPE" | "ESC" => "Escape",
        "BACKSPACE" => "Backspace",
        "TAB" => "Tab",
        "SPACE" => "Space",
        "DELETE" | "DEL" => "Delete",
        "HOME" => "Home",
        "END" => "End",
        "PAGEUP" => "PageUp",
        "PAGEDOWN" => "PageDown",
        "UP" | "ARROWUP" => "ArrowUp",
        "DOWN" | "ARROWDOWN" => "ArrowDown",
        "LEFT" | "ARROWLEFT" => "ArrowLeft",
        "RIGHT" | "ARROWRIGHT" => "ArrowRight",
        _ => return None,
    })
}

/// The W3C `code` name of a winit key, or `None` for a key no shortcut string
/// can name.
///
/// The inverse of the table in [`parse_shortcut_for_matching`], and the only
/// place a `winit` type meets [`ParsedShortcut`]. Spelled out rather than
/// derived from `Debug`: the two happen to agree today, and a rename upstream
/// would silently unbind every shortcut in every app.
#[cfg(feature = "windowing")]
pub(super) fn key_code_name(key: KeyCode) -> Option<&'static str> {
    Some(match key {
        KeyCode::KeyA => "KeyA",
        KeyCode::KeyB => "KeyB",
        KeyCode::KeyC => "KeyC",
        KeyCode::KeyD => "KeyD",
        KeyCode::KeyE => "KeyE",
        KeyCode::KeyF => "KeyF",
        KeyCode::KeyG => "KeyG",
        KeyCode::KeyH => "KeyH",
        KeyCode::KeyI => "KeyI",
        KeyCode::KeyJ => "KeyJ",
        KeyCode::KeyK => "KeyK",
        KeyCode::KeyL => "KeyL",
        KeyCode::KeyM => "KeyM",
        KeyCode::KeyN => "KeyN",
        KeyCode::KeyO => "KeyO",
        KeyCode::KeyP => "KeyP",
        KeyCode::KeyQ => "KeyQ",
        KeyCode::KeyR => "KeyR",
        KeyCode::KeyS => "KeyS",
        KeyCode::KeyT => "KeyT",
        KeyCode::KeyU => "KeyU",
        KeyCode::KeyV => "KeyV",
        KeyCode::KeyW => "KeyW",
        KeyCode::KeyX => "KeyX",
        KeyCode::KeyY => "KeyY",
        KeyCode::KeyZ => "KeyZ",
        KeyCode::Digit0 => "Digit0",
        KeyCode::Digit1 => "Digit1",
        KeyCode::Digit2 => "Digit2",
        KeyCode::Digit3 => "Digit3",
        KeyCode::Digit4 => "Digit4",
        KeyCode::Digit5 => "Digit5",
        KeyCode::Digit6 => "Digit6",
        KeyCode::Digit7 => "Digit7",
        KeyCode::Digit8 => "Digit8",
        KeyCode::Digit9 => "Digit9",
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
        KeyCode::Equal => "Equal",
        KeyCode::Minus => "Minus",
        KeyCode::Backquote => "Backquote",
        KeyCode::Backslash => "Backslash",
        KeyCode::BracketLeft => "BracketLeft",
        KeyCode::BracketRight => "BracketRight",
        KeyCode::Comma => "Comma",
        KeyCode::Period => "Period",
        KeyCode::Quote => "Quote",
        KeyCode::Semicolon => "Semicolon",
        KeyCode::Slash => "Slash",
        KeyCode::Enter => "Enter",
        KeyCode::Escape => "Escape",
        KeyCode::Backspace => "Backspace",
        KeyCode::Tab => "Tab",
        KeyCode::Space => "Space",
        KeyCode::Delete => "Delete",
        KeyCode::Home => "Home",
        KeyCode::End => "End",
        KeyCode::PageUp => "PageUp",
        KeyCode::PageDown => "PageDown",
        KeyCode::ArrowUp => "ArrowUp",
        KeyCode::ArrowDown => "ArrowDown",
        KeyCode::ArrowLeft => "ArrowLeft",
        KeyCode::ArrowRight => "ArrowRight",
        _ => return None,
    })
}

// ── Test-support accessors ──────────────────────────────────────────────────

#[cfg(test)]
thread_local! {
    /// How many shortcut warnings this thread has actually emitted — what
    /// "warns once" is a claim about, as opposed to the dedupe set's size.
    pub(super) static WARNINGS_EMITTED: Cell<usize> = const { Cell::new(0) };
}

/// How many shortcut warnings this thread has emitted. See [`WARNINGS_EMITTED`].
#[cfg(test)]
pub(super) fn warnings_emitted() -> usize {
    WARNINGS_EMITTED.with(Cell::get)
}

/// How many distinct shortcut strings have been warned about on this thread.
#[cfg(test)]
pub(super) fn warned_shortcut_count() -> usize {
    WARNED_SHORTCUTS.with(|warned| warned.borrow().len())
}
