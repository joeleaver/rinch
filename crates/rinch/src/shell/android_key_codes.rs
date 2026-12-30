//! Android's key codes as the W3C `KeyboardEvent.code` names (#3876), so a
//! hardware key reports the `code` the desktop and the web report for it.
//!
//! By number (`AKEYCODE_*`), which `ndk` and `android_activity` share, so host
//! tests compile it.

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
        144..=163 => NUMPAD[(keycode - 144) as usize],
        216 => "IntlYen",
        217 => "IntlRo",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::code_name;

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
}
