//! Matching a keystroke against the registered chords, and the policy for
//! when a chord yields the key to the focused control.

use super::*;

// ── Keystroke matching ──────────────────────────────────────────────────────

/// Check if a keyboard event matches a registered menu shortcut.
/// If so, dispatch the callback and return `true`.
///
/// The matched ids are taken out of the registry before dispatching, so a
/// shortcut's callback may register a shortcut of its own.
///
/// `true` means a callback actually **ran**, because the caller uses it to
/// swallow the keystroke. Every chord that matches is tried, in registration
/// order, until one fires: a chord whose creating component has since unmounted
/// (pruned by [`dispatch_menu_event`]) must not shadow a live duplicate, and a
/// chord registered for an item with no callback at all must fall through to the
/// app instead of eating that key combination forever.
///
/// `owner` says what kind of control holds the keyboard and `alt_graph_text`
/// whether AltGr typed text with this press; a keystroke that
/// [`chord_yields_to`] gives the control then matches nothing (#1169, #1290,
/// #934/#1291).
///
/// `key_without_modifiers` is winit's layout-resolved, modifier-ignoring key
/// for this physical press (issue #1170): a **letter** chord matches the
/// *character* the layout types for the pressed key (so Ctrl+Z fires from the
/// key labelled Z on a QWERTZ keyboard, which is physically `KeyY`), falling
/// back to the physical code when the layout types no single Latin letter
/// there (Cyrillic, Thai, …) — see [`chord_key_matches`]. Punctuation and
/// digit chords are unaffected and keep matching by physical code alone, as
/// before #1170.
#[cfg(feature = "windowing")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn match_shortcut(
    ctrl: bool,
    meta: bool,
    alt: bool,
    shift: bool,
    key: KeyCode,
    key_without_modifiers: &winit::keyboard::Key,
    owner: KeyOwner,
    alt_graph_text: bool,
) -> bool {
    let Some(code) = key_code_name(key) else {
        return false;
    };
    if chord_yields_to(owner, ctrl, meta, alt, code, alt_graph_text) {
        return false;
    }
    let typed_letter = winit_typed_letter(key_without_modifiers);
    match_shortcut_code(ctrl, meta, alt, shift, code, typed_letter)
}

/// The single ASCII letter `key` types, lowercased — or `None` when it is
/// anything else (a non-character key, a dead key, more than one character,
/// or a character outside `a..=z`/`A..=Z`, which is what a non-Latin layout
/// — Cyrillic, Thai, Armenian — produces for every letter position).
///
/// Feeds [`chord_key_matches`]'s layout-character branch; `None` is exactly
/// the "this layout types no Latin letter here" case issue #1170 falls back
/// from to the physical key.
#[cfg(feature = "windowing")]
pub(super) fn winit_typed_letter(key: &winit::keyboard::Key) -> Option<char> {
    let winit::keyboard::Key::Character(s) = key else {
        return None;
    };
    let mut chars = s.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    c.is_ascii_alphabetic().then(|| c.to_ascii_lowercase())
}

/// Whether a keystroke belongs to a focused text field rather than to a menu
/// chord (issue #1169).
///
/// A chord with no Ctrl, Cmd or Alt is the same keystroke a text field types
/// or edits with: `"/"`, `"N"`, `"Shift+/"`, `"Space"`, `"Backspace"`,
/// `"ArrowLeft"`. Matched first, it took that key from every field while its
/// item was live — typing `/` into an `<input>` inserted nothing. So while a
/// text target holds the keyboard such a keystroke is the field's: both
/// backends ask this before matching, and the chord answers only when focus is
/// elsewhere. Shift does not change the answer (it types `?` or extends a
/// selection).
///
/// The keys that yield are the ones a field acts on: letters, digits,
/// punctuation, `Space`, and the editing keys `Enter`, `Backspace`, `Delete`,
/// `Home`, `End`, `PageUp`, `PageDown` and the arrows. `Escape`, `Tab` and
/// `F1`–`F12` do not: a field types nothing with them, so a bare `"F5"` or
/// `"Escape"` item still fires from inside one. A chord holding Ctrl, Cmd or
/// Alt never yields here; [`chord_yields_to`] adds the AltGr case.
///
/// `code` is the W3C `KeyboardEvent.code` name, as [`match_shortcut_code`]
/// takes it. The same as `chord_yields_to(KeyOwner::Text, …, false)`.
pub fn chord_yields_to_text_input(ctrl: bool, meta: bool, alt: bool, code: &str) -> bool {
    !(ctrl || meta || alt) && text_field_keeps(code)
}

/// The keys a focused text field acts on (see [`chord_yields_to_text_input`]).
pub(super) fn text_field_keeps(code: &str) -> bool {
    is_letter_or_digit(code)
        || matches!(
            code,
            "Space"
                | "Equal"
                | "Minus"
                | "Backquote"
                | "Backslash"
                | "BracketLeft"
                | "BracketRight"
                | "Comma"
                | "Period"
                | "Quote"
                | "Semicolon"
                | "Slash"
                | "IntlBackslash"
                | "Enter"
                | "Backspace"
                | "Delete"
                | "Home"
                | "End"
                | "PageUp"
                | "PageDown"
                | "ArrowUp"
                | "ArrowDown"
                | "ArrowLeft"
                | "ArrowRight"
        )
}

pub(super) fn is_letter_or_digit(code: &str) -> bool {
    code.strip_prefix("Key")
        .or_else(|| code.strip_prefix("Digit"))
        .is_some_and(|rest| rest.len() == 1)
}

/// What kind of control holds the keyboard when a menu chord is tried — the
/// input to [`chord_yields_to`] (issues #1169, #1290).
///
/// Each backend classifies its own focus: the desktop from its focus arbiter
/// (`FocusTarget`), the web from the keydown's target element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyOwner {
    /// Nothing that acts on keys holds the keyboard; every chord may fire.
    #[default]
    None,
    /// A widget that types text: a text `<input>`, `<textarea>`, the
    /// rich-text editor, `contenteditable`, a target registered for IME.
    Text,
    /// A closed `<select>`: it moves its selection with the arrows, `Home`,
    /// `End`, `PageUp`, `PageDown` and type-ahead letters and digits, and
    /// opens with `Space` and `Enter` — the keys Chrome gives it.
    Select,
    /// A control that activates: a button, a link, a checkbox or radio, a
    /// `tabindex` node — it keeps `Space` and `Enter`.
    Activator,
    /// A control that takes every key it is given: a focused `RenderSurface`
    /// (a game's W, Space, Escape), an open `<select>` popup. It keeps every
    /// key pressed without Ctrl, Cmd or Alt.
    AllKeys,
}

/// Which focused controls a modifier-less menu chord leaves its key to — the
/// app's choice, set with [`set_chord_yield`] (issue #1290).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChordYield {
    /// The default: every focused control keeps the keys it acts on (see
    /// [`KeyOwner`]) — a select its arrows and letters, a button Space and
    /// Enter, a game surface every bare key — as a browser and a native app
    /// leave them to it.
    #[default]
    FocusedControls,
    /// Only a text target keeps its keys (rinch before #1290): a bare chord
    /// fires from a focused select, button or surface. For an app whose bare
    /// shortcuts are meant to work from anywhere but a text field.
    TextOnly,
}

thread_local! {
    pub(super) static CHORD_YIELD: Cell<ChordYield> = const { Cell::new(ChordYield::FocusedControls) };
}

/// Set which focused controls a modifier-less chord yields to, for the rest
/// of the session. See [`ChordYield`]. Thread-local like the chord registry.
/// On the desktop, call it (or `App::chord_yield`) before the window menu is
/// built: whether a window-bar item gets a native accelerator reads it then
/// ([`native_accelerator_allowed`]).
pub fn set_chord_yield(mode: ChordYield) {
    CHORD_YIELD.with(|m| m.set(mode));
}

/// The active [`ChordYield`]. See [`set_chord_yield`].
pub fn chord_yield() -> ChordYield {
    CHORD_YIELD.with(Cell::get)
}

/// Whether a keystroke belongs to the focused control rather than to a menu
/// chord (issues #1169, #934/#1291, #1290). Both backends ask this before
/// matching; `true` means no chord runs and the key goes on to the control.
///
/// - A press holding Ctrl, Cmd or Alt is a chord — except when AltGr typed
///   text into a text target (`alt_graph_text`, from
///   [`rinch_platform::is_alt_graph_text`]): Windows reports AltGr as
///   Ctrl+Alt, and a `Ctrl+Alt+Q` item must not eat the `@` a German layout
///   types there.
/// - A bare press yields to the keys `owner` acts on (see [`KeyOwner`]),
///   under the active [`ChordYield`]: [`ChordYield::TextOnly`] treats every
///   owner but [`KeyOwner::Text`] as [`KeyOwner::None`].
///
/// A pure function of its arguments and the [`ChordYield`] setting.
pub fn chord_yields_to(
    owner: KeyOwner,
    ctrl: bool,
    meta: bool,
    alt: bool,
    code: &str,
    alt_graph_text: bool,
) -> bool {
    chord_yields_under(chord_yield(), owner, ctrl, meta, alt, code, alt_graph_text)
}

pub(super) fn chord_yields_under(
    mode: ChordYield,
    owner: KeyOwner,
    ctrl: bool,
    meta: bool,
    alt: bool,
    code: &str,
    alt_graph_text: bool,
) -> bool {
    let owner = match (mode, owner) {
        (ChordYield::TextOnly, KeyOwner::Text) => KeyOwner::Text,
        (ChordYield::TextOnly, _) => KeyOwner::None,
        (ChordYield::FocusedControls, owner) => owner,
    };
    if ctrl || meta || alt {
        return owner == KeyOwner::Text && alt_graph_text;
    }
    match owner {
        KeyOwner::None => false,
        KeyOwner::Text => text_field_keeps(code),
        KeyOwner::Select => {
            is_letter_or_digit(code)
                || matches!(
                    code,
                    "Space"
                        | "Enter"
                        | "Home"
                        | "End"
                        | "PageUp"
                        | "PageDown"
                        | "ArrowUp"
                        | "ArrowDown"
                        | "ArrowLeft"
                        | "ArrowRight"
                )
        }
        KeyOwner::Activator => matches!(code, "Space" | "Enter"),
        KeyOwner::AllKeys => true,
    }
}

/// Whether a window-bar item's chord may be handed to the OS as a native
/// accelerator (issues #1284, #1291).
///
/// On macOS and Windows the OS matches a menu bar's accelerators before the
/// window sees the key (`TranslateAccelerator` ahead of `WM_KEYDOWN`; AppKit's
/// key equivalents), so a native accelerator cannot yield to a focused
/// control. A chord that *could* yield to one is therefore given no native
/// accelerator and is matched by rinch's own registry, which asks
/// [`chord_yields_to`] first:
///
/// - a modifier-less chord that any [`KeyOwner`] keeps under the active
///   [`ChordYield`] (#1284);
/// - on Windows, a Ctrl+Alt chord on a key AltGr can type with (letters,
///   digits, punctuation): AltGr *is* Ctrl+Alt to the accelerator table, so a
///   native `Ctrl+Alt+Q` would eat a German layout's `@` (#1291).
///
/// Every other chord keeps its native accelerator, and its label.
pub fn native_accelerator_allowed(ctrl_or_cmd: bool, alt: bool, code: &str) -> bool {
    native_accelerator_allowed_under(
        chord_yield(),
        cfg!(target_os = "windows"),
        ctrl_or_cmd,
        alt,
        code,
    )
}

/// [`native_accelerator_allowed`] with the setting and the platform's fact
/// ("AltGr reaches the accelerator table as Ctrl+Alt": Windows) passed in, so
/// every platform's answer is testable on any host.
pub(super) fn native_accelerator_allowed_under(
    mode: ChordYield,
    alt_graph_is_ctrl_alt: bool,
    ctrl_or_cmd: bool,
    alt: bool,
    code: &str,
) -> bool {
    if alt_graph_is_ctrl_alt
        && ctrl_or_cmd
        && alt
        && text_field_keeps(code)
        && !matches!(
            code,
            "Enter" | "Backspace" | "Delete" | "Home" | "End" | "PageUp" | "PageDown"
        )
        && !code.starts_with("Arrow")
    {
        return false;
    }
    ![
        KeyOwner::Text,
        KeyOwner::Select,
        KeyOwner::Activator,
        KeyOwner::AllKeys,
    ]
    .into_iter()
    .any(|owner| chord_yields_under(mode, owner, ctrl_or_cmd, false, alt, code, false))
}

/// Whether an `<input>` of this `type` takes typed text — the half of "is a
/// text target focused" that [`chord_yields_to_text_input`]'s callers share
/// (#1169). Every type does but the ones with no text to type into:
/// `checkbox`, `radio`, `range`, `color`, `file`, `hidden`, `image` and the
/// three buttons. Case-insensitive, as HTML reads the attribute; an absent or
/// unknown type is `text`.
pub fn input_type_takes_text(ty: &str) -> bool {
    !matches!(
        ty.to_ascii_lowercase().as_str(),
        "checkbox"
            | "radio"
            | "range"
            | "color"
            | "file"
            | "hidden"
            | "image"
            | "button"
            | "submit"
            | "reset"
    )
}

/// Check whether a keyboard event matches a registered menu shortcut, keyed by
/// the W3C UI Events `code` name of the key (`"KeyK"`, `"Digit1"`, `"F5"`). If
/// so, dispatch the callback and return `true`.
///
/// The platform-independent half of the desktop's `match_shortcut`, and the
/// entry point a browser keydown uses directly: `KeyboardEvent.code` already
/// *is* this string.
/// `meta` is folded into `ctrl` exactly as it is on the desktop, so an app
/// declares `"Ctrl+K"` once and Cmd+K works on macOS.
///
/// `true` means a callback actually **ran**, which is the caller's cue to
/// swallow the keystroke (`preventDefault` in a browser). Every chord that
/// matches is tried, in registration order, until one fires: a chord whose
/// creating component has since unmounted must not shadow a live duplicate, and
/// a chord registered for an item with no callback at all must fall through to
/// the app instead of eating that key combination forever.
///
/// `typed_letter` is the single lowercase ASCII letter the layout types for
/// this physical key, ignoring Shift/Caps — a browser gives `event.key`
/// lowercased, desktop gives winit's `key_without_modifiers` through
/// `match_shortcut` — or `None` when the layout types no such letter there
/// (a digit, a punctuation mark, a non-Latin character, a dead key). See
/// `chord_key_matches` for how it is used.
pub fn match_shortcut_code(
    ctrl: bool,
    meta: bool,
    alt: bool,
    shift: bool,
    code: &str,
    typed_letter: Option<char>,
) -> bool {
    let ctrl_or_cmd = ctrl || meta;

    // `collect` on an empty iterator does not allocate, so the overwhelmingly
    // common "no chord matches" keystroke stays allocation-free.
    let matched: Vec<String> = MENU_SHORTCUTS.with(|shortcuts| {
        shortcuts
            .borrow()
            .iter()
            .filter(|entry| {
                entry.shortcut.ctrl_or_cmd == ctrl_or_cmd
                    && entry.shortcut.alt == alt
                    && entry.shortcut.shift == shift
                    && chord_key_matches(&entry.shortcut, code, typed_letter)
                    && !skips_rinch_chord(entry.native_bar, native_accelerator_attached())
            })
            .map(|entry| entry.menu_id.clone())
            .collect()
    });

    matched.iter().any(|menu_id| dispatch_menu_event(menu_id))
}

/// How a letter chord's key is matched against a keystroke (issue #1170).
///
/// `LayoutAware` (the default) is **A** from the issue: a letter chord
/// (`"Ctrl+Z"`) matches the character the active keyboard layout types for the
/// pressed key — so Ctrl+Z fires from the key labelled Z wherever the layout
/// put it (QWERTZ's Y/Z swap, AZERTY's A/Q) — falling back to the physical
/// key when the layout types no Latin letter there (Cyrillic, Thai, …), which
/// is what makes Ctrl+C/Ctrl+V reachable at all on those layouts. Punctuation
/// and digit chords are never affected by this setting; they always match the
/// physical key, as rinch has always done.
///
/// `Physical` forces every chord — letters included — back to matching the
/// physical key alone, exactly as rinch matched before #1170: the escape
/// hatch every framework that ships a user-facing override for this ships
/// (VS Code's `keyboard.dispatch`, JetBrains' "use national layout for
/// shortcuts") — for an app, or a user, who wants shortcut *positions* to stay
/// put under a remapped or non-Latin layout rather than follow the character.
///
/// Set with [`set_shortcut_matching`] — `App::shortcut_matching` on desktop,
/// or call it directly before mounting on the web.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShortcutMatching {
    #[default]
    LayoutAware,
    Physical,
}

thread_local! {
    /// The active [`ShortcutMatching`] mode. Thread-local like every other
    /// piece of this module's state: the reactive system and the chord
    /// registry are both per-thread, so the override is too.
    pub(super) static SHORTCUT_MATCHING: Cell<ShortcutMatching> = const { Cell::new(ShortcutMatching::LayoutAware) };
}

/// Set how letter chords are matched against a keystroke for the rest of the
/// session (or until the next call). See [`ShortcutMatching`].
///
/// Global and thread-local, like the registry it governs — one app, one
/// answer. Takes effect on the next keystroke; there is nothing to rebuild,
/// since matching reads this at dispatch time, not at registration time.
pub fn set_shortcut_matching(mode: ShortcutMatching) {
    SHORTCUT_MATCHING.with(|m| m.set(mode));
}

/// The active [`ShortcutMatching`] mode. See [`set_shortcut_matching`].
pub fn shortcut_matching() -> ShortcutMatching {
    SHORTCUT_MATCHING.with(Cell::get)
}

/// The lowercase letter a `"KeyX"` physical-code name stands for, or `None`
/// for anything else (`"Digit1"`, `"Slash"`, `"F5"`, …).
///
/// The one place that decides "is this chord's key a letter" — [`chord_key_matches`]
/// only takes the layout-character branch for a chord this answers `Some` for,
/// which is what keeps digit and punctuation chords on physical-only matching.
pub(super) fn letter_from_code(code: &str) -> Option<char> {
    let rest = code.strip_prefix("Key")?;
    let mut chars = rest.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(c.to_ascii_lowercase())
}

/// Whether `shortcut`'s key matches this keystroke's physical `code` and/or
/// its `typed_letter` — the matching rule issue #1170 adds.
///
/// [`ShortcutMatching::Physical`] (the override) short-circuits to the
/// pre-#1170 rule: physical code only, whatever the chord's key.
///
/// Otherwise: a **non-letter** chord (digit, punctuation, navigation, …)
/// still matches physical-only — Joe's decision keeps the existing,
/// already-correct behaviour there. A **letter** chord matches `typed_letter`
/// when the keystroke typed one (Latin a–z under the active layout,
/// regardless of *which* physical key produced it — the QWERTZ/AZERTY case),
/// and falls back to the physical code when it did not (the layout types no
/// Latin letter for the pressed key at all — Cyrillic, Thai, Armenian — which
/// is the GTK/GNOME bug class #1170's recon found: matching the physical
/// position there is the only way Ctrl+C is reachable).
pub(super) fn chord_key_matches(
    shortcut: &ParsedShortcut,
    code: &str,
    typed_letter: Option<char>,
) -> bool {
    if shortcut_matching() == ShortcutMatching::Physical {
        return shortcut.code == code;
    }
    match letter_from_code(shortcut.code) {
        Some(letter) => match typed_letter {
            Some(typed) => typed == letter,
            None => shortcut.code == code,
        },
        None => shortcut.code == code,
    }
}

/// Whether a window-bar item's chord should be left to the OS alone rather
/// than fire through [`MENU_SHORTCUTS`] too (issue #1170, "B").
///
/// A pure function of two facts, each already recorded for a reason of its
/// own — `native_bar` on the [`ShortcutEntry`] (is this item even a
/// candidate: a tray item and the DOM bar never are), and
/// [`native_accelerator_attached`] (did the OS *actually* end up matching
/// this window's accelerators: review of #1304 moved this off a `target_os`
/// guess, so a window whose native bar failed to attach — a non-Win32
/// handle, a failed `init_for_hwnd` — keeps rinch's own matching instead of
/// losing the chord to neither side). Exhaustively testable on any host: the
/// two bools are the whole input, and nothing about *why* either is true or
/// false matters to this function.
pub(super) fn skips_rinch_chord(native_bar: bool, accelerator_attached: bool) -> bool {
    native_bar && accelerator_attached
}
