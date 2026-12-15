//! The debug channel's keyboard commands — `type_text`, `key_press`,
//! `key_down`, `key_up` and `ime` — each synthesizing the platform events a
//! physical keyboard or IME delivers and routing them through `handle_event`.

use super::debug_commands::{DebugCx, unknown_modifier};
use super::key_names::*;
use super::*;

/// The key name and flat/array modifiers a debug `key_press`/`key_down`
/// command carries, bundled so [`RinchApp::dispatch_debug_key_down`] takes a
/// window-size/scale-factor pair plus one struct rather than nine loose
/// arguments (clippy's `too_many_arguments`, issue #485).
struct DebugKeyDownRequest<'a> {
    key: &'a str,
    shift: bool,
    ctrl: bool,
    alt: bool,
    modifiers: &'a [String],
}

impl RinchApp {
    /// The press half shared by `key_press` and `key_down` (issue #485):
    /// fold `modifiers`, resolve the key name, check menu shortcuts first
    /// (issue #533, same as a real `WindowEvent::KeyboardInput`) and dispatch
    /// a `PlatformEvent::KeyDown` through `handle_event`.
    ///
    /// `Ok(Some((key_code, logical_key, modifiers)))` is what the caller owes
    /// a release — `key_press` uses it to synthesize the matching `KeyUp`
    /// right away; `key_down` keeps it implicit and leaves the release to a
    /// later `key_up`. `Ok(None)` means a menu shortcut consumed the press
    /// outright: no `PlatformEvent::KeyDown` was ever dispatched, so nothing
    /// was armed and nothing needs releasing — exactly as a real keystroke a
    /// menu owns outright never reaches the app either. `Err` is a
    /// `DebugResult::Error` for the caller to return verbatim.
    fn dispatch_debug_key_down(
        &mut self,
        req: DebugKeyDownRequest<'_>,
        actions: &mut Vec<AppAction>,
        scale_factor: f64,
        window_size: (u32, u32),
    ) -> Result<Option<(KeyCode, Option<String>, Modifiers)>, DebugResult> {
        let DebugKeyDownRequest {
            key,
            mut shift,
            mut ctrl,
            mut alt,
            modifiers,
        } = req;
        // Fold the optional `modifiers` name array into the flat booleans
        // (issue #152) — the only path that can request `meta`. An unknown
        // name fails loud instead of silently altering the simulated input.
        let mut meta = false;
        if let Err(name) =
            rinch_debug::fold_modifier_names(modifiers, &mut shift, &mut ctrl, &mut alt, &mut meta)
        {
            return Err(unknown_modifier(&name));
        }
        // The rest — the key name, the menu shortcuts first (issue #533),
        // the `KeyDown` — is the press the test harness makes too
        // (`key_names.rs`).
        let modifiers = rinch_platform::Modifiers {
            shift,
            ctrl,
            alt,
            meta,
        };
        match self.dispatch_named_key_down(key, modifiers, actions, window_size, scale_factor) {
            NamedKeyDown::Dispatched {
                key,
                logical_key,
                modifiers,
            } => Ok(Some((key, logical_key, modifiers))),
            NamedKeyDown::MenuShortcut => Ok(None),
            NamedKeyDown::UnknownKey => Err(DebugResult::Error {
                message: format!("Unknown key name: {key:?}"),
            }),
        }
    }

    /// `type_text`: one real `KeyDown` per character.
    pub(super) fn debug_type_text(&mut self, text: String, cx: DebugCx<'_>) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // Synthesize a real KeyDown per character and route through
        // `handle_event`, so MCP `type_text` drives the exact same path as
        // physical keystrokes.
        for ch in text.chars() {
            let (key, txt) = match ch {
                '\n' => (KeyCode::Enter, None),
                '\t' => (KeyCode::Tab, None),
                '\x08' => (KeyCode::Backspace, None),
                c => (char_to_keycode(c), Some(c.to_string())),
            };
            // The typed character is its own key value (MCP has no
            // layout to consult) — case-accurate, like the field asks.
            // The '\n'/'\t'/'\x08' branches fall out as `None` via the
            // control-character test, and their named `KeyCode`s spell
            // them instead.
            let logical_key = (!ch.is_control()).then(|| ch.to_string());
            actions.extend(self.handle_event(
                PlatformEvent::KeyDown {
                    key,
                    logical_key,
                    text: txt,
                    modifiers: rinch_platform::Modifiers::default(),
                    // One synthesized press per character, and the
                    // channel sends no `KeyUp` at all — so `Unknown`
                    // would leave the activation latch armed after the
                    // first Enter and swallow every later one (#463).
                    repeat: rinch_platform::KeyRepeat::Fresh,
                },
                window_size,
                scale_factor,
            ));
        }
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }

    /// `key_press`: a press and its matching release (issue #485).
    pub(super) fn debug_key_press(
        &mut self,
        key: String,
        shift: bool,
        ctrl: bool,
        alt: bool,
        modifiers: Vec<String>,
        cx: DebugCx<'_>,
    ) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // A real keystroke is always a press followed by a release —
        // issue #485. Before this, `key_press` synthesized only the
        // `KeyDown` half, so Enter/Space's activation latch
        // (`node_activation_held`, armed on the way down and cleared
        // only by a matching `KeyUp`) stayed armed for the rest of the
        // session: a second `key_press` of the same focused node
        // silently did nothing, and no release-keyed app behaviour
        // ("is W still held", a chord that ends on release) could be
        // driven over MCP at all. `key_down`/`key_up` below are the
        // two halves for a caller that wants to hold a key across
        // other commands, mirroring `mouse_down`/`mouse_up`.
        let resolved = match self.dispatch_debug_key_down(
            DebugKeyDownRequest {
                key: &key,
                shift,
                ctrl,
                alt,
                modifiers: &modifiers,
            },
            actions,
            scale_factor,
            window_size,
        ) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if let Some((key_code, logical_key, resolved_modifiers)) = resolved {
            // Nothing to release when a menu shortcut consumed the
            // press (`resolved` is `None`): no `PlatformEvent::KeyDown`
            // was ever dispatched, so nothing was armed either —
            // exactly like a real keystroke a menu owns outright.
            actions.extend(self.handle_event(
                PlatformEvent::KeyUp {
                    key: key_code,
                    logical_key,
                    modifiers: resolved_modifiers,
                },
                window_size,
                scale_factor,
            ));
        }
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }

    /// `key_down`: the press alone, released by a later `key_up`.
    pub(super) fn debug_key_down(
        &mut self,
        key: String,
        shift: bool,
        ctrl: bool,
        alt: bool,
        modifiers: Vec<String>,
        cx: DebugCx<'_>,
    ) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // The held half of #485's pair: synthesizes only the press,
        // so a caller can drive other commands (or just wait) before
        // releasing with `key_up`.
        if let Err(e) = self.dispatch_debug_key_down(
            DebugKeyDownRequest {
                key: &key,
                shift,
                ctrl,
                alt,
                modifiers: &modifiers,
            },
            actions,
            scale_factor,
            window_size,
        ) {
            return e;
        }
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }

    /// `key_up`: the release alone.
    pub(super) fn debug_key_up(
        &mut self,
        key: String,
        mut shift: bool,
        mut ctrl: bool,
        mut alt: bool,
        modifiers: Vec<String>,
        cx: DebugCx<'_>,
    ) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // The release half of #485's pair. No menu-shortcut check —
        // a real release never fires one either — and the same
        // `logical_key` resolution `key_down`/`key_press` use, so a
        // consumer pairing a press with its release by that string
        // (issue #337) sees them match.
        let mut meta = false;
        if let Err(name) =
            rinch_debug::fold_modifier_names(&modifiers, &mut shift, &mut ctrl, &mut alt, &mut meta)
        {
            return unknown_modifier(&name);
        }
        let Some(key_code) = keyname_to_keycode(&key) else {
            return DebugResult::Error {
                message: format!("Unknown key name: {key:?}"),
            };
        };
        actions.extend(self.handle_event(
            PlatformEvent::KeyUp {
                key: key_code,
                logical_key: named_logical_key(&key, shift),
                modifiers: rinch_platform::Modifiers {
                    shift,
                    ctrl,
                    alt,
                    meta,
                },
            },
            window_size,
            scale_factor,
        ));
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }

    /// `ime`: one IME event (`enable`, `preedit`, `commit`, `disable`).
    pub(super) fn debug_ime(
        &mut self,
        action: String,
        text: String,
        cursor: Option<(usize, usize)>,
        cx: DebugCx<'_>,
    ) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // Synthesize a real `PlatformEvent::Ime` and route it through
        // `handle_event` — exactly the path winit's `WindowEvent::Ime` takes
        // — so a debug-injected composition drives the focus arbiter and the
        // focused target's preedit/commit identically to a physical IME.
        let ime_event = match action.as_str() {
            "enable" => Some(rinch_platform::ImeEvent::Enabled),
            "preedit" => Some(rinch_platform::ImeEvent::Preedit { text, cursor }),
            "commit" => Some(rinch_platform::ImeEvent::Commit(text)),
            "disable" => Some(rinch_platform::ImeEvent::Disabled),
            other => {
                return DebugResult::Error {
                    message: format!("Unknown ime action: {other}"),
                };
            }
        };
        if let Some(ev) = ime_event {
            actions.extend(self.handle_event(PlatformEvent::Ime(ev), window_size, scale_factor));
        }
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }
}
