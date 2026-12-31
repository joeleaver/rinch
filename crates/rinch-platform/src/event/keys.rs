//! Keyboard input in platform-agnostic terms: modifier state, key codes,
//! key repeat, and the AltGr rule. Re-exported from [`crate::event`].

/// Platform-agnostic modifier key state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Command on macOS, Windows key on Windows/Linux.
    pub meta: bool,
}

impl Modifiers {
    /// Returns the "primary" modifier for keyboard shortcuts.
    ///
    /// On macOS this is `meta` (Cmd), on all other platforms this is `ctrl`.
    pub fn primary(&self) -> bool {
        if cfg!(target_vendor = "apple") {
            self.meta
        } else {
            self.ctrl
        }
    }
}

/// Whether a key press holding Ctrl and Alt typed `text` through **AltGr**,
/// rather than being a Ctrl+Alt chord (issues #934, #1291).
///
/// Windows reports AltGr as Ctrl+Alt (winit and browsers alike), so on a
/// layout that puts characters on AltGr — Polish AltGr+C `ć`, German AltGr+Q
/// `@`, AltGr+7 `{` — the press arrives with both modifiers held *and* text.
/// A browser treats such a press as typing, not as the Ctrl chord. The rule:
/// Ctrl and Alt are held (Cmd is not), the press produced one or more
/// printable characters, and that text is not simply the character the key
/// types with no modifiers (`unmodified`, winit's `key_without_modifiers`) —
/// winit's `text` ignores Ctrl, so a real Ctrl+Alt+C on Linux reports `"c"`,
/// the same as the bare key, and is a chord.
///
/// `unmodified` is `None` when the caller does not know it; the text is then
/// taken at its word. That is what [`PlatformEvent::KeyDown`](super::PlatformEvent::KeyDown)'s consumers do:
/// a backend leaves `text` out of a Ctrl+Alt press unless this function says
/// AltGr typed it ([`alt_graph_filtered_text`]).
///
/// `alt_graph_is_ctrl_alt` is the platform fact the rule rests on — AltGr
/// arrives as Ctrl+Alt — true on Windows alone ([`alt_graph_is_ctrl_alt`]);
/// where it is false the answer is always `false`. Linux's xkb AltGr is ISO
/// Level 3 (neither Ctrl nor Alt) and macOS's Option types without Ctrl, and
/// on both a Shift-held Ctrl+Alt press reports *shifted* text against an
/// unshifted `key_without_modifiers` (Ctrl+Alt+Shift+1: `"!"` against `"1"`),
/// which this rule would otherwise misread as AltGr.
pub fn is_alt_graph_text(
    alt_graph_is_ctrl_alt: bool,
    modifiers: Modifiers,
    text: Option<&str>,
    unmodified: Option<&str>,
) -> bool {
    if !alt_graph_is_ctrl_alt || !(modifiers.ctrl && modifiers.alt) || modifiers.meta {
        return false;
    }
    let Some(text) = text else {
        return false;
    };
    if text.is_empty() || text.chars().any(char::is_control) {
        return false;
    }
    unmodified.is_none_or(|u| text.to_lowercase() != u.to_lowercase())
}

/// The `text` a backend puts on a [`PlatformEvent::KeyDown`](super::PlatformEvent::KeyDown): what the
/// platform reported, except that a Ctrl+Alt press keeps it only when AltGr
/// typed it ([`is_alt_graph_text`]). So the runtime can read "Ctrl+Alt and
/// text" as "AltGr typed this" without knowing the layout.
pub fn alt_graph_filtered_text<'a>(
    alt_graph_is_ctrl_alt: bool,
    modifiers: Modifiers,
    text: Option<&'a str>,
    unmodified: Option<&str>,
) -> Option<&'a str> {
    if modifiers.ctrl
        && modifiers.alt
        && !is_alt_graph_text(alt_graph_is_ctrl_alt, modifiers, text, unmodified)
    {
        return None;
    }
    text
}

/// Whether a [`PlatformEvent::KeyDown`](super::PlatformEvent::KeyDown) is a fresh physical press or an OS
/// auto-repeat — or neither, because the backend cannot see (issue #463).
///
/// Holding a key down makes the OS deliver a stream of presses indistinguishable
/// from real ones, so anything that must happen **once per physical press**
/// (activating a focused `tabindex` node with Enter/Space, a game's "jump")
/// needs to tell them apart. Without this the runtime could only *infer* it, by
/// latching the key on the way down and clearing it on the matching `KeyUp` —
/// and a release that never arrives (alt-tab while held, a window-manager grab,
/// a native menu or modal taking the keyboard) then strands the latch and eats
/// every later press of that key. That is the shape issue #189 fixed for a
/// pointer-capture drag, and the cure is the same one: a fact carried **by the
/// event being judged** cannot be swallowed the way a second event can.
///
/// Three states rather than a `bool`, exactly like
/// `rinch_core::PrimaryButton` on the drag path, because a backend that cannot
/// answer is a real case and must not be made to guess:
///
/// - **Desktop** (winit) reports it per event and answers `Fresh`/`Repeat`.
/// - **Android** reports it as `KeyEvent::repeat_count()` and answers
///   `Fresh`/`Repeat`.
/// - **An embed host** hand-building events, and the debug/MCP channel's
///   injected keys, answer `Unknown` unless they genuinely know.
/// - **`rinch-web` has no `PlatformEvent` pump at all** — the browser is the
///   arbiter there and supplies `KeyboardEvent.repeat` directly.
///
/// `Unknown` is the `Default` because it is the *conservative* answer: it keeps
/// the runtime's latch in play, so a backend that never learns to fill this in
/// behaves exactly as it did before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum KeyRepeat {
    /// The OS says this is a fresh physical press. **Authoritative**: it
    /// activates whatever a stale latch believes.
    Fresh,
    /// The OS says this is an auto-repeat of a key that is still held.
    /// **Authoritative**: it never activates.
    Repeat,
    /// The backend does not report it. The consumer falls back to whatever it
    /// can infer — on the runtime's activation path, the press/release latch.
    #[default]
    Unknown,
}

/// Platform-agnostic key codes.
///
/// This is a subset of physical key codes sufficient for rinch's needs.
/// Platform backends translate their native key codes to these variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    // Arrow keys
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,

    // Navigation
    Home,
    End,
    PageUp,
    PageDown,

    // Editing
    Enter,
    Backspace,
    Delete,
    Tab,
    Escape,
    Space,

    // Letters
    KeyA,
    KeyB,
    KeyC,
    KeyD,
    KeyE,
    KeyF,
    KeyG,
    KeyH,
    KeyI,
    KeyJ,
    KeyK,
    KeyL,
    KeyM,
    KeyN,
    KeyO,
    KeyP,
    KeyQ,
    KeyR,
    KeyS,
    KeyT,
    KeyU,
    KeyV,
    KeyW,
    KeyX,
    KeyY,
    KeyZ,

    // Digits
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,

    // Function keys
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,

    // Symbols
    Equal,
    Minus,

    // Modifier keys (as physical keys, not just modifier state)
    ShiftLeft,
    ShiftRight,
    ControlLeft,
    ControlRight,
    AltLeft,
    AltRight,

    /// The keyboard's menu key (W3C `code` and `key` `"ContextMenu"`), which
    /// opens the focused element's context menu, as Shift+F10 does (#3342).
    ContextMenu,

    /// A key code not covered by the common set.
    /// The platform backend may include additional info in the event's `text` field.
    Other,
}

impl KeyCode {
    /// The key's name as a browser spells `KeyboardEvent.code` (`"KeyA"`,
    /// `"ArrowLeft"`), and `""` for [`Other`](Self::Other), as a browser has
    /// it for a key it cannot identify.
    ///
    /// What a key event reports when its host gave no name of its own
    /// ([`PlatformEvent::with_code`](super::PlatformEvent::with_code)).
    pub fn code_name(self) -> String {
        match self {
            Self::Other => String::new(),
            // The variants are named after the W3C codes.
            key => format!("{key:?}"),
        }
    }
}

thread_local! {
    static ALT_GRAPH_IS_CTRL_ALT: std::cell::Cell<bool> =
        const { std::cell::Cell::new(cfg!(target_os = "windows")) };
}

/// Whether AltGr reaches this platform's key events as Ctrl+Alt — Windows
/// only — the first argument [`is_alt_graph_text`] and
/// [`alt_graph_filtered_text`] take from every runtime caller.
pub fn alt_graph_is_ctrl_alt() -> bool {
    ALT_GRAPH_IS_CTRL_ALT.with(std::cell::Cell::get)
}

/// Override [`alt_graph_is_ctrl_alt`] on this thread, so a test on any host
/// can drive the Windows answer (or the other one). Not for apps.
#[doc(hidden)]
pub fn set_alt_graph_is_ctrl_alt(on: bool) {
    ALT_GRAPH_IS_CTRL_ALT.with(|c| c.set(on));
}

#[cfg(test)]
mod alt_graph_tests {
    use super::*;

    fn ctrl_alt() -> Modifiers {
        Modifiers {
            ctrl: true,
            alt: true,
            ..Modifiers::default()
        }
    }

    /// Polish AltGr+C on Windows: Ctrl+Alt, text `ć`, the bare key types `c`.
    #[test]
    fn altgr_letters_are_text() {
        assert!(is_alt_graph_text(true, ctrl_alt(), Some("ć"), Some("c")));
        assert!(is_alt_graph_text(true, ctrl_alt(), Some("Ć"), Some("c")));
        // German AltGr+Q `@`, AltGr+7 `{`.
        assert!(is_alt_graph_text(true, ctrl_alt(), Some("@"), Some("q")));
        assert!(is_alt_graph_text(true, ctrl_alt(), Some("{"), Some("7")));
        // The layout unknown: the text is taken at its word.
        assert!(is_alt_graph_text(true, ctrl_alt(), Some("ż"), None));
    }

    /// A real Ctrl+Alt+C (winit's `text` ignores Ctrl): the same character as
    /// the bare key, a control character, no text, Ctrl alone, Alt alone, or
    /// Cmd held — none of them is AltGr text.
    #[test]
    fn chords_are_not_text() {
        assert!(!is_alt_graph_text(true, ctrl_alt(), Some("c"), Some("c")));
        assert!(!is_alt_graph_text(true, ctrl_alt(), Some("C"), Some("c")));
        assert!(!is_alt_graph_text(
            true,
            ctrl_alt(),
            Some("\u{3}"),
            Some("c")
        ));
        assert!(!is_alt_graph_text(true, ctrl_alt(), Some(""), None));
        assert!(!is_alt_graph_text(true, ctrl_alt(), None, Some("c")));
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert!(!is_alt_graph_text(true, ctrl, Some("ć"), Some("c")));
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        assert!(!is_alt_graph_text(true, alt, Some("ć"), Some("c")));
        let cmd = Modifiers {
            meta: true,
            ..ctrl_alt()
        };
        assert!(!is_alt_graph_text(true, cmd, Some("ć"), Some("c")));
    }

    #[test]
    fn filtered_text_drops_only_a_ctrl_alt_chords_text() {
        assert_eq!(
            alt_graph_filtered_text(true, ctrl_alt(), Some("c"), Some("c")),
            None
        );
        assert_eq!(
            alt_graph_filtered_text(true, ctrl_alt(), Some("ć"), Some("c")),
            Some("ć")
        );
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert_eq!(
            alt_graph_filtered_text(true, ctrl, Some("c"), Some("c")),
            Some("c")
        );
        assert_eq!(
            alt_graph_filtered_text(true, Modifiers::default(), Some("c"), Some("c")),
            Some("c")
        );
    }

    /// Off Windows AltGr is not Ctrl+Alt, and a Shift-held Ctrl+Alt press
    /// reports shifted text against the unshifted key (Linux xkb, AppKit):
    /// Ctrl+Alt+Shift+1 with `"!"` against `"1"` is a chord, and keeps no text.
    #[test]
    fn off_windows_a_shifted_ctrl_alt_press_is_a_chord() {
        let m = Modifiers {
            shift: true,
            ..ctrl_alt()
        };
        assert!(!is_alt_graph_text(false, m, Some("!"), Some("1")));
        assert!(!is_alt_graph_text(false, ctrl_alt(), Some("ć"), Some("c")));
        assert_eq!(
            alt_graph_filtered_text(false, m, Some("!"), Some("1")),
            None
        );
        // Windows: AltGr still types.
        assert!(is_alt_graph_text(true, ctrl_alt(), Some("ć"), Some("c")));
    }
}
