//! iOS's keyboard and the focused field: what it typed goes to the app as the
//! events any other shell sends, and the field as the app left it goes back.
//!
//! The keyboard's side is `event_host::platform::ios::text_input`. winit's own
//! `request_ime_update` is not used there: it makes winit's view the first
//! responder, which takes letters and a backspace only.

use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, KeyCode, KeyLocation, NamedKey, NativeKeyCode, PhysicalKey, SmolStr};
#[cfg(target_os = "ios")]
use {
    super::{GLOBAL_PROXY, RinchRuntime, ShellWindow},
    crate::shell::event_host::platform::ios::text_input::{self, Ask},
    crate::shell::typing_mirror::TypingEdit,
    rinch_platform::{ImeEvent, PlatformEvent},
    winit::event_loop::ActiveEventLoop,
};

/// A key as winit reports it on the other platforms.
fn key(code: KeyCode, named: NamedKey, text: Option<&str>, state: ElementState) -> KeyEvent {
    let text = text
        .filter(|_| state == ElementState::Pressed)
        .map(SmolStr::new);
    KeyEvent {
        physical_key: PhysicalKey::Code(code),
        logical_key: Key::Named(named),
        text: text.clone(),
        location: KeyLocation::Standard,
        state,
        repeat: false,
        text_with_all_modifiers: text,
        key_without_modifiers: Key::Named(named),
    }
}

/// Text no key typed (`RinchRuntime::is_text_only_key`), which has no release.
fn typed(text: &str) -> KeyEvent {
    let text = SmolStr::new(text);
    KeyEvent {
        physical_key: PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
        logical_key: Key::Character(text.clone()),
        text: Some(text.clone()),
        location: KeyLocation::Standard,
        state: ElementState::Pressed,
        repeat: false,
        text_with_all_modifiers: Some(text.clone()),
        key_without_modifiers: Key::Character(text),
    }
}

/// The keys `text` is typed with. A line break inside it, which a dictation
/// may have, is Return.
fn keys_of(text: &str) -> Vec<KeyEvent> {
    let mut keys = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            keys.extend(return_key());
        }
        if !line.is_empty() {
            keys.push(typed(line));
        }
    }
    keys
}

fn return_key() -> [KeyEvent; 2] {
    press(KeyCode::Enter, NamedKey::Enter, Some("\r"))
}

pub(super) fn press(code: KeyCode, named: NamedKey, text: Option<&str>) -> [KeyEvent; 2] {
    [ElementState::Pressed, ElementState::Released].map(|state| key(code, named, text, state))
}

#[cfg(target_os = "ios")]
impl RinchRuntime {
    /// Do what the keyboard did since the last turn, in the window it is up
    /// for.
    pub(super) fn apply_typing(&mut self, event_loop: &dyn ActiveEventLoop) {
        for ask in text_input::take_asks() {
            // Each time: an edit's handler may have closed the window.
            let Some(role) = self.roles().find(|&r| self.w(r).ime_applied.enabled) else {
                return;
            };
            let edit = match ask {
                Ask::Type(edit) => edit,
                other => {
                    self.apply_text_ask(role, other, event_loop);
                    continue;
                }
            };
            let keys = match edit {
                TypingEdit::Insert(text) => keys_of(&text),
                TypingEdit::Return => return_key().into(),
                TypingEdit::Tab => press(KeyCode::Tab, NamedKey::Tab, Some("\t")).into(),
                TypingEdit::Backspace => {
                    press(KeyCode::Backspace, NamedKey::Backspace, None).into()
                }
                TypingEdit::Select(range) => {
                    let w = self.w(role);
                    w.app.select_for_typing(range);
                    w.request_frame();
                    continue;
                }
                TypingEdit::Preedit(text, cursor) => {
                    let ime = ImeEvent::Preedit { text, cursor };
                    self.dispatch_event(role, PlatformEvent::Ime(ime), event_loop);
                    continue;
                }
                TypingEdit::Commit(text) => {
                    let ime = ImeEvent::Commit(text);
                    self.dispatch_event(role, PlatformEvent::Ime(ime), event_loop);
                    continue;
                }
            };
            for event in keys {
                self.key(role, event, event_loop);
            }
        }
    }
}

#[cfg(target_os = "ios")]
impl ShellWindow {
    /// Keep the keyboard with the focused field: up while there is one that
    /// takes text, and told of its text, its caret and the keyboard it asks
    /// for.
    pub(super) fn sync_ime(&mut self) {
        let Some(window) = self.window.as_ref().map(|w| w.window.clone()) else {
            return;
        };
        let mut wanted = self.app.ime_state();
        // A composition the app ended itself is seen in the text below.
        self.app.take_ime_restart();
        // Left up for a field that is gone, the keyboard has nothing to type
        // into.
        let field = (wanted.enabled && !self.app.typing_field_is_gone())
            .then(|| self.app.typing_state())
            .flatten();
        wanted.enabled = field.is_some();
        let was = std::mem::replace(&mut self.ime_applied, wanted);
        let Some(field) = field else {
            if was.enabled {
                text_input::stop_typing();
                self.sync_text_touch(None);
            }
            return;
        };
        // The caret is in CSS pixels; the zoom makes those of several points.
        let zoom = crate::zoom::current() as f32;
        let caret = wanted.cursor_area.map(|a| rinch_core::ElementBounds {
            x: a.x * zoom,
            y: a.y * zoom,
            width: a.width * zoom,
            height: a.height * zoom,
        });
        text_input::type_into(&*window, &field, caret, !was.enabled, || {
            if let Some(proxy) = GLOBAL_PROXY.get() {
                proxy.wake_up();
            }
        });
        self.sync_text_touch(Some(&field));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_typed_whole_and_its_line_breaks_are_return() {
        let keys = keys_of("two words\n\nmore");
        let [enter, up] = return_key();
        assert_eq!(enter.text.as_deref(), Some("\r"));
        assert_eq!(
            (up.text.as_deref(), up.state),
            (None, ElementState::Released)
        );
        let enter = [enter, up];
        let want = [&[typed("two words")][..], &enter, &enter, &[typed("more")]];
        assert_eq!(keys, want.concat());
    }
}
