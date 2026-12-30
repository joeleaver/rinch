//! The physical key a real keystroke reports as `code` (#3876): the W3C
//! `KeyboardEvent.code` name, from winit's `KeyEvent` through the shell to the
//! keyboard hook, and the same name on the release.

use super::*;
use rinch_core::events::{KeyEventData, set_keyboard_interceptor};
use std::{cell::RefCell, rc::Rc};
use winit::event::KeyEvent;
use winit::keyboard::{Key, KeyCode as WK, KeyLocation, NativeKey, PhysicalKey, SmolStr};

fn key(physical: PhysicalKey, logical: Key, text: Option<&str>, state: ElementState) -> KeyEvent {
    let text = text.map(SmolStr::new);
    KeyEvent {
        physical_key: physical,
        logical_key: logical.clone(),
        text: text.clone(),
        location: KeyLocation::Standard,
        state,
        repeat: false,
        text_with_all_modifiers: text,
        key_without_modifiers: logical,
    }
}

/// What the keyboard hook hears of `events`, each through the shell.
fn heard(events: Vec<KeyEvent>) -> Vec<KeyEventData> {
    let mut app = RinchApp::new(|scope: &mut RenderScope| scope.create_element("div"));
    app.mount_component(800.0, 600.0);
    let seen: Rc<RefCell<Vec<KeyEventData>>> = Rc::default();
    let sink = seen.clone();
    set_keyboard_interceptor(move |k| {
        sink.borrow_mut().push(k.clone());
        false
    });
    for event in events {
        if let KeyRoute::Event(event) =
            RinchRuntime::route_key_event(&app, &event, Modifiers::default(), false)
        {
            app.handle_event(event, (800, 600), 1.0);
        }
    }
    seen.take()
}

/// Every group of keys: those rinch has a `KeyCode` for, whose own name must
/// agree, and those it has none for, which used to be `"Other"`.
#[test]
fn a_key_reports_its_w3c_code_on_press_and_release() {
    let table = [
        (WK::KeyA, "KeyA"),
        (WK::Digit7, "Digit7"),
        (WK::ArrowLeft, "ArrowLeft"),
        (WK::Space, "Space"),
        (WK::Escape, "Escape"),
        (WK::Enter, "Enter"),
        (WK::Equal, "Equal"),
        (WK::Comma, "Comma"),
        (WK::Period, "Period"),
        (WK::Slash, "Slash"),
        (WK::Semicolon, "Semicolon"),
        (WK::Quote, "Quote"),
        (WK::BracketLeft, "BracketLeft"),
        (WK::BracketRight, "BracketRight"),
        (WK::Backslash, "Backslash"),
        (WK::Backquote, "Backquote"),
        (WK::IntlBackslash, "IntlBackslash"),
        (WK::IntlYen, "IntlYen"),
        (WK::Numpad0, "Numpad0"),
        (WK::Numpad9, "Numpad9"),
        (WK::NumpadAdd, "NumpadAdd"),
        (WK::NumpadDecimal, "NumpadDecimal"),
        (WK::NumpadEnter, "NumpadEnter"),
        (WK::NumLock, "NumLock"),
        (WK::ShiftLeft, "ShiftLeft"),
        (WK::ShiftRight, "ShiftRight"),
        (WK::ControlLeft, "ControlLeft"),
        (WK::ControlRight, "ControlRight"),
        (WK::AltLeft, "AltLeft"),
        (WK::AltRight, "AltRight"),
        (WK::MetaLeft, "MetaLeft"),
        (WK::MetaRight, "MetaRight"),
        (WK::CapsLock, "CapsLock"),
        (WK::Insert, "Insert"),
        (WK::PrintScreen, "PrintScreen"),
        (WK::ContextMenu, "ContextMenu"),
        (WK::F1, "F1"),
        (WK::F13, "F13"),
        (WK::F24, "F24"),
        (WK::MediaPlayPause, "MediaPlayPause"),
        (WK::AudioVolumeMute, "AudioVolumeMute"),
        (WK::BrowserBack, "BrowserBack"),
        (WK::Unidentified, ""),
    ];
    for (code, name) in table {
        let at = PhysicalKey::Code(code);
        // Named by nothing but its place, the least a platform can say.
        let logical = Key::Unidentified(NativeKey::Unidentified);
        let own = RinchRuntime::translate_key(code);
        let seen = heard(vec![
            key(at, logical.clone(), None, ElementState::Pressed),
            key(at, logical, None, ElementState::Released),
        ]);
        let codes: Vec<&str> = seen.iter().map(|k| k.code.as_str()).collect();
        if name.is_empty() {
            assert!(codes.is_empty(), "nothing is known of it: {seen:?}");
        } else {
            assert_eq!(codes, [name, name], "{code:?}");
            assert_eq!(seen[0].key, seen[1].key, "{code:?}");
            if own == KeyCode::Other {
                assert_eq!(seen[0].key, "Unidentified", "{code:?}");
            }
        }
        if own != KeyCode::Other && code != WK::NumpadEnter {
            assert_eq!(own.code_name(), name, "a bare event says the same");
        }
    }
}

/// `,` pressed, Shift, then released: the release is `"<"`, so only `code`
/// pairs them.
#[test]
fn a_release_under_another_modifier_pairs_by_code() {
    let at = PhysicalKey::Code(WK::Comma);
    let typed = |s: &str| Key::Character(SmolStr::new(s));
    let seen = heard(vec![
        key(at, typed(","), Some(","), ElementState::Pressed),
        key(at, typed("<"), None, ElementState::Released),
    ]);
    let seen: Vec<_> = seen.iter().map(|k| (&*k.key, &*k.code)).collect();
    assert_eq!(seen, [(",", "Comma"), ("<", "Comma")]);
}

/// Text no key typed (an injected character) has no physical key: `""`, as a
/// browser reports it.
#[test]
fn text_without_a_key_has_an_empty_code() {
    let at = PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Windows(0));
    let packet = Key::Unidentified(NativeKey::Windows(0xE7));
    let seen = heard(vec![key(at, packet, Some("é"), ElementState::Pressed)]);
    let seen: Vec<_> = seen.iter().map(|k| (&*k.key, &*k.code)).collect();
    assert_eq!(seen, [("é", "")]);
}
