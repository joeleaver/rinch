//! The physical key of the key event being dispatched (#3876), and whether a
//! held key's press was rinch's (`RinchApp::key_down_unused`, #3075).

use super::*;

/// What the app keeps about the keys it is given.
#[derive(Default)]
pub(crate) struct KeyCodes {
    /// The W3C `code` its host gave the key event being dispatched, if any.
    current: Option<String>,
    /// The `code` of the last key whose press rinch used and whose release has
    /// not come.
    used: Option<String>,
}

impl RinchApp {
    /// Process a platform event and return a list of actions for the shell.
    ///
    /// `window_size` is in **physical** pixels; the logical layout viewport is
    /// derived from it by `Self::layout_viewport`. The pointer coordinates
    /// carried by the mouse and file-drag events are **logical**, on every host
    /// — see [`rinch_platform::PlatformEvent`]'s *Coordinate space* note — so
    /// they compare directly against the layout tree `hit_test` probes.
    ///
    /// A key event may carry its physical key's name
    /// ([`PlatformEvent::with_code`]), which is then the `code` every handler
    /// hears.
    pub fn handle_event(
        &mut self,
        event: PlatformEvent,
        window_size: (u32, u32),
        scale_factor: f64,
    ) -> Vec<AppAction> {
        let (event, code) = event.split_code();
        // A handler may dispatch another event from inside this one.
        let outer = std::mem::replace(&mut self.key_codes.current, code);
        let key = match event {
            PlatformEvent::KeyDown { key, repeat, .. } => Some((key, Some(repeat))),
            PlatformEvent::KeyUp { key, .. } => Some((key, None)),
            _ => None,
        };
        // Each press answers `key_down_unused` afresh; only the places where
        // a key ends with nothing done set it (#3062).
        if matches!(key, Some((_, Some(_)))) {
            self.key_down_unused = false;
        }
        let actions = self.handle_unwrapped_event(event, window_size, scale_factor);
        if let Some((key, press)) = key {
            self.note_key_use(key, press);
        }
        self.key_codes.current = outer;
        actions
    }

    /// The `KeyboardEvent.code` of the key event being dispatched, whose key
    /// is `key`: the name its host gave, else `key`'s own.
    pub(super) fn code_of(&self, key: KeyCode) -> String {
        self.key_codes
            .current
            .clone()
            .unwrap_or_else(|| key.code_name())
    }

    /// The auto-repeats of a press rinch used are its too, though they do
    /// nothing: a host that passes unused keys on must not hand its game a key
    /// that has just pressed a button here, or closed a dialog. `press` is
    /// what the host says of a press, `None` for a release.
    fn note_key_use(&mut self, key: KeyCode, press: Option<KeyRepeat>) {
        let code = self.code_of(key);
        let held = self.key_codes.used.as_ref() == Some(&code);
        match press {
            Some(KeyRepeat::Repeat) if held => self.key_down_unused = false,
            Some(_) if !self.key_down_unused => self.key_codes.used = Some(code),
            Some(_) | None if held => self.key_codes.used = None,
            _ => {}
        }
    }
}

/// The `KeyboardEvent.key` of a key event that names no key: `"Unidentified"`,
/// as in a browser, when its place on the keyboard is known, so the app's
/// hooks hear it; `None` when nothing about it is.
pub(super) fn unidentified_key(code: &str) -> Option<String> {
    (!code.is_empty()).then(|| "Unidentified".to_string())
}
