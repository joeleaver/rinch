//! Platform-agnostic event types.

use std::path::PathBuf;

/// A platform-agnostic input event.
///
/// Platform backends translate their native events into these variants.
/// The rinch runtime processes these without any platform-specific knowledge.
///
/// # Coordinate space
///
/// **Every pointer coordinate on this enum is in logical (CSS) pixels, on every
/// host** — `MouseMove`/`MouseDown`/`MouseUp`/`MouseWheel`, the `position` on
/// the `File*` variants, and `MouseWheel`'s `delta_x`/`delta_y`. That is the
/// space the document is laid out in and the space `hit_test` probes, so a
/// backend whose windowing system reports physical pixels must divide before
/// constructing the event — [`crate::to_logical_point`] is the shared
/// conversion. (`Resized` carries the logical viewport for the same reason;
/// `RinchApp::handle_event`'s separate `window_size` argument is the one
/// genuinely physical quantity, and it exists for the shell's own surface
/// arithmetic.)
///
/// Forwarding physical coordinates instead displaces every click, hover,
/// drag and scroll by the scale factor times its distance from the window
/// origin — which is exactly what issue #299 was.
///
/// `#[non_exhaustive]`: a new variant can be added in a minor release without
/// that being a breaking change for downstream code. Any `match` on this enum
/// outside `rinch-platform` must carry a wildcard (`_`) arm.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub enum PlatformEvent {
    /// The application has been resumed (window ready for rendering).
    Resumed,
    /// The window close button was pressed.
    CloseRequested,
    /// The window was resized. `width`/`height` are the new **logical**
    /// (CSS-pixel) viewport — the size the document is laid out at — not the
    /// physical surface size. See [`crate::to_logical`].
    Resized { width: u32, height: u32 },
    /// A redraw was requested.
    RedrawRequested,
    /// Mouse cursor moved. `x`/`y` are **logical** pixels (see the type's
    /// *Coordinate space* note).
    MouseMove { x: f32, y: f32 },
    /// The mouse pointer left the window (winit's `PointerLeft` for the
    /// mouse). Nothing is under the pointer any more: `:hover` clears, the
    /// elements it was over hear `onmouseleave` (innermost first), a render
    /// surface under it hears `MouseLeave` and the `title` tooltip goes, as
    /// in a browser whose mouse leaves the page (#2672). The next
    /// [`MouseMove`](Self::MouseMove) enters again.
    MouseLeft,
    /// Mouse button pressed. `x`/`y` are **logical** pixels.
    MouseDown { x: f32, y: f32, button: MouseButton },
    /// Mouse button released. `x`/`y` are **logical** pixels.
    MouseUp { x: f32, y: f32, button: MouseButton },
    /// Mouse wheel scrolled. `x`/`y` are the **logical** pointer position and
    /// `delta_x`/`delta_y` are a **logical**-pixel scroll distance — a backend
    /// reporting a physical pixel delta must divide it too, or a HiDPI wheel
    /// scrolls `scale` times too far.
    MouseWheel {
        x: f32,
        y: f32,
        delta_x: f64,
        delta_y: f64,
    },
    /// A wheel that turned by whole *lines* — a mouse wheel's notches, winit's
    /// `MouseScrollDelta::LineDelta` — at the **logical** pointer position
    /// `x`/`y`. `lines_x`/`lines_y` have [`MouseWheel`](Self::MouseWheel)'s
    /// signs (winit's: positive scrolls content toward the start).
    ///
    /// It is a [`MouseWheel`](Self::MouseWheel) of
    /// [`WHEEL_LINE_PX`] logical pixels a line in every
    /// respect — `onwheel`, render surfaces, which container scrolls, scroll
    /// chaining — except that the default scroll it makes animates toward its
    /// target over a fraction of a second, as Chrome's does (#2287), where a
    /// `MouseWheel` scrolls its whole distance at once. A backend whose device
    /// reports pixels (a trackpad, a high-resolution wheel) sends
    /// `MouseWheel`.
    MouseWheelLines {
        x: f32,
        y: f32,
        lines_x: f64,
        lines_y: f64,
    },
    /// The pointer interaction in flight was taken away, and must not be
    /// completed.
    ///
    /// The native twin of the `pointercancel` the web backend already listens
    /// for (`rinch-web`'s `event_delegation`), and the event `Drag::cancel` was
    /// written for. Everything a press is holding — a pending click, an element
    /// drag, a pointer-capture drag, a scrollbar or text-selection drag, the
    /// `:active` style — is released *without* the click, drop or `on_end`
    /// commit that a [`MouseUp`](Self::MouseUp) would carry.
    ///
    /// Android's touch recogniser sends it when a press it had not yet resolved
    /// becomes a scroll: the finger is still down and still moving, but whatever
    /// the document thought was being pressed is not being pressed any more.
    ///
    /// It carries no position on purpose. A cancel is not a place — nothing it
    /// tears down is hit-tested, and the coordinates a browser puts on
    /// `pointercancel` would only invite treating it as a release.
    PointerCancel,
    /// Key pressed.
    KeyDown {
        /// The **physical** key (layout-independent position).
        key: KeyCode,
        /// The **logical** key value this key produces in the active layout,
        /// spelled exactly as a browser spells [`KeyboardEvent.key`] — so the
        /// desktop shell reports the same strings `rinch-web` forwards from the
        /// browser, and a press and its release spell alike (issue #337):
        ///
        /// - a printable key is the string it produces, **case-accurate**
        ///   (`"a"`, `"A"` under Shift, `"!"` where the layout puts one, `"é"`)
        ///   and layout-mapped (`"b"` for the Dvorak/AZERTY key labelled B) —
        ///   unlike [`text`](Self::KeyDown::text), it survives a `Ctrl`/`Cmd`
        ///   chord, which is why `Mod`+letter shortcuts read it;
        /// - a named key is its W3C [key-values] name (`"Enter"`, `"ArrowLeft"`,
        ///   `"Shift"`, `"Meta"` for the OS key) — bar the spacebar, which the
        ///   spec deliberately spells as its character, `" "`;
        /// - a dead key is `"Dead"`, as in a browser;
        /// - `None` when the backend cannot tell (the debug channel's named
        ///   keys, Android's hardware-key path outside what its character map
        ///   resolves, a key winit itself reports as unidentified). The
        ///   consumer then falls back to `key`.
        ///
        /// **Case is identity here**: consumers wanting a case-insensitive
        /// match (`Mod+B` on `"B"` or `"b"`) must fold at the comparison site,
        /// as `editor_key_binding` does — a lowercased source made a `Shift`
        /// chord's release disagree with its own press, which defeats pairing
        /// them, the thing `KeyUp` exists for.
        ///
        /// [`KeyboardEvent.key`]: https://developer.mozilla.org/docs/Web/API/KeyboardEvent/key
        /// [key-values]: https://w3c.github.io/uievents-key/
        logical_key: Option<String>,
        /// The text this keypress would insert, or `None`. Under Ctrl/Cmd the
        /// runtime inserts nothing; under Ctrl+Alt a backend puts text here only
        /// when AltGr typed it ([`alt_graph_filtered_text`], #934), and the
        /// runtime then inserts it.
        text: Option<String>,
        modifiers: Modifiers,
        /// Whether the OS says this press is a fresh one, an auto-repeat of a
        /// key still held, or something it cannot tell apart (issue #463).
        ///
        /// See [`KeyRepeat`]. A backend that does not know says so with
        /// [`KeyRepeat::Unknown`], which is also the type's `Default` — the
        /// safe answer, because it is the one that keeps the runtime's
        /// auto-repeat latch in play.
        repeat: KeyRepeat,
    },
    /// Key released.
    ///
    /// Carries `logical_key` for the same reason [`KeyDown`](Self::KeyDown)
    /// does, and it is load-bearing rather than cosmetic (issue #337): a
    /// consumer pairs a press with its release by comparing the key string, so
    /// if a release resolved the *physical* letter while its press resolved the
    /// *layout* letter, the pairing would silently never match — on AZERTY a
    /// press of `"a"` would release as `"q"`, and the key would look held for
    /// ever. winit's `KeyEvent` is one struct for both states and populates
    /// `logical_key` on each; only `text` is press-gated. Android's hardware
    /// keys report the string the key's press was reported with
    /// (`rinch::shell::android_key`, issue #479).
    KeyUp {
        /// The **physical** key (layout-independent position).
        key: KeyCode,
        /// The **logical** key value this key produces in the active layout,
        /// spelled like the browser's `KeyboardEvent.key` — see
        /// [`KeyDown::logical_key`](Self::KeyDown).
        logical_key: Option<String>,
        modifiers: Modifiers,
    },
    /// Modifier keys changed.
    ModifiersChanged(Modifiers),
    /// The window gained (`true`) or lost (`false`) **OS** focus.
    ///
    /// Distinct from the in-document focus arbiter: the focused widget **keeps**
    /// its claim across a window blur (browser semantics — alt-tabbing away and
    /// back must not fire `data-onchange` on every field, issue #226). It is
    /// only *notified*, and re-notified when the window comes back. While the
    /// window is blurred the runtime reports IME disabled, so the OS candidate
    /// window follows the window that actually has the keyboard.
    ///
    /// Backends: winit's `WindowEvent::Focused` on desktop, android-activity's
    /// `MainEvent::GainedFocus`/`LostFocus` on Android. The browser backend
    /// (`rinch-web`) has no `PlatformEvent` pump at all — the browser is the
    /// arbiter there and fires its own `focus`/`blur` — so nothing translates
    /// into this variant on web.
    WindowFocus(bool),
    /// Display scale factor changed.
    ScaleFactorChanged(f64),
    /// A user-defined event from the application.
    UserEvent(UserEvent),
    /// The event loop is about to wait for new events.
    AboutToWait,
    /// A file drag entered the window from the OS. `position` is in **logical**
    /// pixels, like every other pointer coordinate here. One per path, once
    /// the drag's URI list has been read (a moment after it entered; the
    /// desktop shell's `os_file_drag`).
    FileHoverEnter { path: PathBuf, position: (f64, f64) },
    /// A file drag is moving over the window. `position` is **logical**.
    FileDragMoved { position: (f64, f64) },
    /// The OS file drag left the window without dropping.
    FileHoverCancelled,
    /// Files were dropped onto the window from the OS. `position` is
    /// **logical**.
    FileDropped {
        paths: Vec<PathBuf>,
        position: (f64, f64),
    },
    /// An IME (input method editor) composition event for the focused text
    /// target. Desktop (winit `WindowEvent::Ime`) and Android (the
    /// `InputConnection` drain loop) both translate their native composition
    /// events into this single portable variant, so IME rides the same
    /// focus-arbiter routing as [`PlatformEvent::KeyDown`] — it is not an
    /// editor-specific path.
    Ime(ImeEvent),
    /// Raw relative motion of the mouse (issue #2092): one step, unclamped
    /// at the window's or the screen's edge, in the platform's own units (not
    /// logical pixels — unaccelerated device counts on X11 and Windows,
    /// surface units on Wayland, points on macOS). What a pointer lock
    /// delivers: `RinchApp` hands it to the `RenderSurface` holding the lock
    /// and to `rinch::window::on_pointer_motion` handlers.
    ///
    /// Desktop: winit's `DeviceEvent::PointerMotion`, summed over a turn of
    /// the event loop. A native embed host forwards its own (winit's device
    /// event, SDL's relative motion); nothing else produces it.
    PointerMotion { dx: f64, dy: f64 },
}

/// A platform-agnostic IME (input method editor) composition event.
///
/// This is the **portable IME contract**: every text target (the rich-text
/// editor, a single-line `<input>`, …) consumes the same five variants through
/// the runtime's [`FocusTarget`](https://docs.rs) routing, so IME behaves
/// uniformly everywhere rather than being re-implemented per widget.
///
/// Backends translate into this:
/// - **Desktop:** winit `WindowEvent::Ime(Ime)` → one of these variants.
/// - **Android:** the `InputConnection` call stream, through
///   `rinch::shell::android_ime`: `setComposingText` → [`ImeEvent::Preedit`],
///   `deleteSurroundingText` → [`ImeEvent::DeleteSurrounding`]. The two calls
///   that *end* a composition (`commitText`, `finishComposingText`) clear the
///   preedit through [`ImeEvent::Preedit`] and then apply their text as key
///   input rather than as [`ImeEvent::Commit`] — see that module for why.
#[derive(Debug, Clone, PartialEq)]
pub enum ImeEvent {
    /// Composition became available for the focused target. The target may
    /// start receiving [`Preedit`](ImeEvent::Preedit)/[`Commit`](ImeEvent::Commit)
    /// events.
    Enabled,
    /// Set (or clear) the current composition string shown inline at the caret.
    ///
    /// `text` is the in-progress composition (an empty string clears it).
    /// `cursor` is an optional `(begin, end)` **byte** range within `text` for
    /// candidate-box placement; `None` hides the candidate cursor. The preedit
    /// is **never** part of the document — it is rendered as a transient overlay
    /// and discarded on the next [`Commit`](ImeEvent::Commit) or clear.
    Preedit {
        text: String,
        cursor: Option<(usize, usize)>,
    },
    /// Commit composed text into the focused target. The target clears any
    /// pending preedit and inserts `text` at the selection in one edit.
    Commit(String),
    /// Delete `before`/`after` units around the cursor (surrounding-text edit
    /// some IMEs use to recompose). Units are characters in rinch's char-based
    /// model; the platform boundary converts as needed. Only delivered once a
    /// backend advertises surrounding-text support.
    ///
    /// **Android does not convert yet**: `deleteSurroundingText` counts UTF-16
    /// code units and the shell passes them through, so an astral character in
    /// the deleted run costs one deletion too many. The conversion needs the
    /// field's text, which the `InputConnection` does not report.
    DeleteSurrounding { before: usize, after: usize },
    /// Composition ended for the focused target; any pending preedit is cleared.
    Disabled,
}

/// Application-level events sent to the event loop.
#[derive(Debug, Clone)]
pub enum UserEvent {
    /// A signal changed -- re-resolve layout and repaint.
    ReRender,
    /// Minimize the window.
    MinimizeWindow,
    /// Toggle maximize state.
    ToggleMaximizeWindow,
    /// Close the window.
    CloseWindow,
    /// Show the window.
    ShowWindow,
    /// Hide the window.
    HideWindow,
    /// A debug command is ready (debug feature only).
    DebugCommand,
}

/// Direction for window resize drag operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeDirection {
    North,
    South,
    East,
    West,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

/// Actions the runtime requests from the platform backend.
#[derive(Debug, Clone, PartialEq)]
pub enum AppAction {
    /// Request a window redraw.
    RequestRedraw,
    /// Exit the application.
    Exit,
    /// Set minimized state.
    SetMinimized(bool),
    /// Set maximized state.
    SetMaximized(bool),
    /// Set window visibility.
    SetVisible(bool),
    /// Initiate a window drag (for custom titlebars).
    DragWindow,
    /// A context-menu gesture landed on a text target — an `<input>`,
    /// `<textarea>` or the rich-text editor — its caret and selection are
    /// prepared, and the shell asked to present the Cut / Copy / Paste /
    /// Select all choice itself (issue #813). Emitted only under
    /// `TextContextMenuPresentation::Shell`; the default presentation is the
    /// runtime's own DOM menu, which emits nothing. The shell reads
    /// `RinchApp::text_edit_state` for the enabled states, the anchor and, on
    /// a misspelled word, its suggestions (`spelling`, #2862), and runs a
    /// chosen item through `RinchApp::perform_text_edit`.
    ShowTextContextMenu,
    /// Initiate a window resize drag from an edge or corner.
    DragResizeWindow(ResizeDirection),
    /// Set the mouse cursor icon. Values match CSS cursor keywords.
    SetCursor(CursorStyle),
    /// Toggle the DevTools window.
    ToggleDevTools,
}

/// Platform-agnostic cursor style matching CSS cursor property values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CursorStyle {
    Auto,
    Default,
    Pointer,
    Text,
    Move,
    NotAllowed,
    Crosshair,
    Grab,
    Grabbing,
    ColResize,
    RowResize,
    NResize,
    SResize,
    EResize,
    WResize,
    NeResize,
    NwResize,
    SeResize,
    SwResize,
    EwResize,
    NsResize,
    NeswResize,
    NwseResize,
    ZoomIn,
    ZoomOut,
    Wait,
    Progress,
    Help,
    ContextMenu,
    Cell,
    Copy,
    Alias,
    NoDrop,
    AllScroll,
    None,
}

/// Platform-agnostic mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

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
        if cfg!(target_os = "macos") {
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
/// taken at its word. That is what [`PlatformEvent::KeyDown`]'s consumers do:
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

/// The `text` a backend puts on a [`PlatformEvent::KeyDown`]: what the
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

/// Whether a [`PlatformEvent::KeyDown`] is a fresh physical press or an OS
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

/// How far one line of a [`PlatformEvent::MouseWheelLines`] wheel scrolls, in
/// logical pixels: the desktop shell's long-standing `LineDelta` convention.
pub const WHEEL_LINE_PX: f64 = 40.0;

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
