//! What an Android key code is to rinch: its [`KeyCode`], the W3C
//! `KeyboardEvent.code` name of the physical key (#3876), so a hardware key
//! reports the `code` the desktop and the web report for it, and the
//! `KeyboardEvent.key` name of a media key (#3985).
//!
//! By number (`AKEYCODE_*`), which `ndk` and `android_activity` share, so host
//! tests compile it.

use rinch_platform::KeyCode;

/// The rinch [`KeyCode`] of the Android key `keycode`; `None` for one it has
/// none for. Back is Escape (#3062).
pub(crate) fn key_code(keycode: u32) -> Option<KeyCode> {
    use KeyCode::*;
    const LETTERS: [KeyCode; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    const DIGITS: [KeyCode; 10] = [
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    const FUNCTION: [KeyCode; 12] = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
    Some(match keycode {
        4 | 111 => Escape,
        7..=16 => DIGITS[(keycode - 7) as usize],
        19 => ArrowUp,
        20 => ArrowDown,
        21 => ArrowLeft,
        22 => ArrowRight,
        29..=54 => LETTERS[(keycode - 29) as usize],
        57 => AltLeft,
        58 => AltRight,
        59 => ShiftLeft,
        60 => ShiftRight,
        61 => Tab,
        62 => Space,
        66 | 160 => Enter,
        67 => Backspace,
        92 => PageUp,
        93 => PageDown,
        112 => Delete,
        113 => ControlLeft,
        114 => ControlRight,
        122 => Home,
        123 => End,
        131..=142 => FUNCTION[(keycode - 131) as usize],
        _ => return None,
    })
}

/// The `KeyboardEvent.key` of a media key, which has no [`KeyCode`] and types
/// nothing: the W3C's name for it (the Android column of UI Events' key
/// table). Not the volume keys or the headset's button, which Chrome on
/// Android leaves to the system.
pub(crate) fn media_key(keycode: u32) -> Option<&'static str> {
    Some(match keycode {
        85 => "MediaPlayPause",
        86 => "MediaStop",
        87 => "MediaTrackNext",
        88 => "MediaTrackPrevious",
        89 => "MediaRewind",
        90 => "MediaFastForward",
        126 => "MediaPlay",
        127 => "MediaPause",
        128 => "MediaClose",
        129 => "Eject",
        130 => "MediaRecord",
        222 => "MediaAudioTrack",
        226 => "MediaTopMenu",
        272 => "MediaSkipForward",
        273 => "MediaSkipBackward",
        274 => "MediaStepForward",
        275 => "MediaStepBackward",
        _ => return None,
    })
}

/// Whether a press the app did not use goes back to the system
/// (`android_key_status`): Back, and the function and media keys, which the
/// media session or a launcher may be waiting for.
pub(crate) fn unused_is_the_systems(keycode: u32) -> bool {
    matches!(keycode, 4 | 131..=142) || media_key(keycode).is_some()
}

/// The `code` of the Android key `keycode`, for the keys `android_key` hands
/// the app; `None` for the rest, which keep their `KeyCode`'s own name (Back
/// arrives as Escape and is `"Escape"`).
pub(crate) fn code_name(keycode: u32) -> Option<&'static str> {
    const LETTERS: [&str; 26] = [
        "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK",
        "KeyL", "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV",
        "KeyW", "KeyX", "KeyY", "KeyZ",
    ];
    const DIGITS: [&str; 10] = [
        "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8",
        "Digit9",
    ];
    const NUMPAD: [&str; 20] = [
        "Numpad0",
        "Numpad1",
        "Numpad2",
        "Numpad3",
        "Numpad4",
        "Numpad5",
        "Numpad6",
        "Numpad7",
        "Numpad8",
        "Numpad9",
        "NumpadDivide",
        "NumpadMultiply",
        "NumpadSubtract",
        "NumpadAdd",
        "NumpadDecimal",
        "NumpadComma",
        "NumpadEnter",
        "NumpadEqual",
        "NumpadParenLeft",
        "NumpadParenRight",
    ];
    Some(match keycode {
        7..=16 => DIGITS[(keycode - 7) as usize],
        17 => "NumpadStar",
        18 => "NumpadHash",
        29..=54 => LETTERS[(keycode - 29) as usize],
        55 => "Comma",
        56 => "Period",
        68 => "Backquote",
        69 => "Minus",
        70 => "Equal",
        71 => "BracketLeft",
        72 => "BracketRight",
        73 => "Backslash",
        74 => "Semicolon",
        75 => "Quote",
        76 => "Slash",
        // The media keys whose place on a keyboard has the name of what they
        // do; the others have no `code`.
        85..=90 | 126 | 127 | 129 | 130 => return media_key(keycode),
        144..=163 => NUMPAD[(keycode - 144) as usize],
        216 => "IntlYen",
        217 => "IntlRo",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{code_name, key_code, media_key, unused_is_the_systems};
    use rinch_platform::KeyCode;

    /// The ends of each run of numbers (`AKEYCODE_*`) and the keys between.
    #[test]
    fn android_keys_have_the_w3c_names() {
        for (keycode, name) in [
            (4, None), // Back
            (7, Some("Digit0")),
            (16, Some("Digit9")),
            (29, Some("KeyA")),
            (54, Some("KeyZ")),
            (55, Some("Comma")),
            (68, Some("Backquote")),
            (76, Some("Slash")),
            (85, Some("MediaPlayPause")),
            (128, None), // MediaClose has a `key` only
            (129, Some("Eject")),
            (131, None), // F1 has its `KeyCode`'s name
            (144, Some("Numpad0")),
            (153, Some("Numpad9")),
            (154, Some("NumpadDivide")),
            (160, Some("NumpadEnter")),
            (163, Some("NumpadParenRight")),
            (164, None), // the volume keys are the system's
        ] {
            assert_eq!(code_name(keycode), name, "{keycode}");
        }
    }

    /// Every single key and the ends of each run, against `AKEYCODE_*`.
    #[test]
    fn android_keys_have_their_key_codes() {
        use KeyCode::*;
        for (keycode, key) in [
            (4, Some(Escape)), // Back
            (7, Some(Digit0)),
            (16, Some(Digit9)),
            (19, Some(ArrowUp)),
            (20, Some(ArrowDown)),
            (21, Some(ArrowLeft)),
            (22, Some(ArrowRight)),
            (24, None), // volume up
            (29, Some(KeyA)),
            (54, Some(KeyZ)),
            (55, None), // comma: named by its character
            (57, Some(AltLeft)),
            (58, Some(AltRight)),
            (59, Some(ShiftLeft)),
            (60, Some(ShiftRight)),
            (61, Some(Tab)),
            (62, Some(Space)),
            (66, Some(Enter)),
            (67, Some(Backspace)),
            (85, None), // a media key
            (92, Some(PageUp)),
            (93, Some(PageDown)),
            (111, Some(Escape)),
            (112, Some(Delete)),
            (113, Some(ControlLeft)),
            (114, Some(ControlRight)),
            (122, Some(Home)),
            (123, Some(End)),
            (130, None),
            (131, Some(F1)),
            (140, Some(F10)),
            (142, Some(F12)),
            (143, None), // NumLock
            (160, Some(Enter)),
        ] {
            assert_eq!(key_code(keycode), key, "{keycode}");
        }
    }

    /// What an app hears of a function or media key, press and release, and
    /// that the system gets it when the app has no use for it (#3985).
    #[test]
    fn function_and_media_keys_reach_the_app_by_their_browser_names() {
        use crate::app::RinchApp;
        use crate::shell::android_key::{KeyPhase, KeyTranslator, MapChar, RawKey};
        use rinch_platform::Modifiers;
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        let heard: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
        let take = Rc::new(Cell::new(false));
        let mut app =
            RinchApp::new(|scope: &mut rinch_core::dom::RenderScope| scope.create_element("div"));
        app.mount_component(800.0, 600.0);
        let listener = rinch_core::on_app_key({
            let (heard, take) = (heard.clone(), take.clone());
            move |k| {
                heard.borrow_mut().push((k.key.clone(), k.code.clone()));
                take.get()
            }
        });
        let mut keys = KeyTranslator::new();
        let mut send = |keycode: u32, phase| {
            let raw = RawKey {
                id: (1, keycode),
                phase,
                key: key_code(keycode),
                ch: MapChar::None,
                modifiers: Modifiers::default(),
            };
            let event = keys.translate(raw, |_, _| None)?;
            let event = match code_name(keycode) {
                Some(code) => event.with_code(code),
                None => event,
            };
            app.handle_event(event, (800, 600), 1.0);
            Some(app.key_down_unused())
        };
        for (keycode, key, code) in [
            (131, "F1", "F1"),
            (142, "F12", "F12"),
            (85, "MediaPlayPause", "MediaPlayPause"),
            (86, "MediaStop", "MediaStop"),
            (87, "MediaTrackNext", "MediaTrackNext"),
            (88, "MediaTrackPrevious", "MediaTrackPrevious"),
            (89, "MediaRewind", "MediaRewind"),
            (90, "MediaFastForward", "MediaFastForward"),
            (126, "MediaPlay", "MediaPlay"),
            (127, "MediaPause", "MediaPause"),
            (128, "MediaClose", ""),
            (129, "Eject", "Eject"),
            (130, "MediaRecord", "MediaRecord"),
            (222, "MediaAudioTrack", ""),
            (226, "MediaTopMenu", ""),
            (272, "MediaSkipForward", ""),
            (273, "MediaSkipBackward", ""),
            (274, "MediaStepForward", ""),
            (275, "MediaStepBackward", ""),
        ] {
            assert!(unused_is_the_systems(keycode), "{keycode}");
            for taken in [false, true] {
                take.set(taken);
                heard.borrow_mut().clear();
                let down = KeyPhase::Down { repeat_count: 0 };
                // F12 alone has a default of rinch's, the DevTools of a debug
                // build.
                if keycode != 142 || taken {
                    assert_eq!(send(keycode, down), Some(!taken), "{key}");
                } else {
                    send(keycode, down);
                }
                assert!(send(keycode, KeyPhase::Up).is_some(), "{key}");
                let name = (key.to_string(), code.to_string());
                assert_eq!(*heard.borrow(), [name.clone(), name], "{key}");
            }
        }
        // The volume keys and the headset's button stay the system's.
        for keycode in [24, 25, 79, 164] {
            assert_eq!(media_key(keycode), None);
            assert_eq!(send(keycode, KeyPhase::Down { repeat_count: 0 }), None);
        }
        for keycode in [29, 66, 111] {
            assert!(!unused_is_the_systems(keycode), "{keycode}");
        }
        listener.remove();
    }
}
