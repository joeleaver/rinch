//! Key and modifier translation from winit to rinch-platform.

use rinch_platform::{KeyCode as PlatformKeyCode, Modifiers as PlatformModifiers};

pub(crate) fn translate_key(key: winit::keyboard::KeyCode) -> PlatformKeyCode {
    use winit::keyboard::KeyCode as WK;
    match key {
        WK::ArrowLeft => PlatformKeyCode::ArrowLeft,
        WK::ArrowRight => PlatformKeyCode::ArrowRight,
        WK::ArrowUp => PlatformKeyCode::ArrowUp,
        WK::ArrowDown => PlatformKeyCode::ArrowDown,
        WK::Home => PlatformKeyCode::Home,
        WK::End => PlatformKeyCode::End,
        WK::PageUp => PlatformKeyCode::PageUp,
        WK::PageDown => PlatformKeyCode::PageDown,
        WK::Enter | WK::NumpadEnter => PlatformKeyCode::Enter,
        WK::Backspace => PlatformKeyCode::Backspace,
        WK::Delete => PlatformKeyCode::Delete,
        WK::Tab => PlatformKeyCode::Tab,
        WK::Escape => PlatformKeyCode::Escape,
        WK::Space => PlatformKeyCode::Space,
        WK::KeyA => PlatformKeyCode::KeyA,
        WK::KeyB => PlatformKeyCode::KeyB,
        WK::KeyC => PlatformKeyCode::KeyC,
        WK::KeyD => PlatformKeyCode::KeyD,
        WK::KeyE => PlatformKeyCode::KeyE,
        WK::KeyF => PlatformKeyCode::KeyF,
        WK::KeyG => PlatformKeyCode::KeyG,
        WK::KeyH => PlatformKeyCode::KeyH,
        WK::KeyI => PlatformKeyCode::KeyI,
        WK::KeyJ => PlatformKeyCode::KeyJ,
        WK::KeyK => PlatformKeyCode::KeyK,
        WK::KeyL => PlatformKeyCode::KeyL,
        WK::KeyM => PlatformKeyCode::KeyM,
        WK::KeyN => PlatformKeyCode::KeyN,
        WK::KeyO => PlatformKeyCode::KeyO,
        WK::KeyP => PlatformKeyCode::KeyP,
        WK::KeyQ => PlatformKeyCode::KeyQ,
        WK::KeyR => PlatformKeyCode::KeyR,
        WK::KeyS => PlatformKeyCode::KeyS,
        WK::KeyT => PlatformKeyCode::KeyT,
        WK::KeyU => PlatformKeyCode::KeyU,
        WK::KeyV => PlatformKeyCode::KeyV,
        WK::KeyW => PlatformKeyCode::KeyW,
        WK::KeyX => PlatformKeyCode::KeyX,
        WK::KeyY => PlatformKeyCode::KeyY,
        WK::KeyZ => PlatformKeyCode::KeyZ,
        WK::Digit0 => PlatformKeyCode::Digit0,
        WK::Digit1 => PlatformKeyCode::Digit1,
        WK::Digit2 => PlatformKeyCode::Digit2,
        WK::Digit3 => PlatformKeyCode::Digit3,
        WK::Digit4 => PlatformKeyCode::Digit4,
        WK::Digit5 => PlatformKeyCode::Digit5,
        WK::Digit6 => PlatformKeyCode::Digit6,
        WK::Digit7 => PlatformKeyCode::Digit7,
        WK::Digit8 => PlatformKeyCode::Digit8,
        WK::Digit9 => PlatformKeyCode::Digit9,
        WK::F1 => PlatformKeyCode::F1,
        WK::F2 => PlatformKeyCode::F2,
        WK::F3 => PlatformKeyCode::F3,
        WK::F4 => PlatformKeyCode::F4,
        WK::F5 => PlatformKeyCode::F5,
        WK::F6 => PlatformKeyCode::F6,
        WK::F7 => PlatformKeyCode::F7,
        WK::F8 => PlatformKeyCode::F8,
        WK::F9 => PlatformKeyCode::F9,
        WK::F10 => PlatformKeyCode::F10,
        WK::F11 => PlatformKeyCode::F11,
        WK::F12 => PlatformKeyCode::F12,
        WK::Equal => PlatformKeyCode::Equal,
        WK::Minus => PlatformKeyCode::Minus,
        _ => PlatformKeyCode::Other,
    }
}

/// The physical key as a browser spells `KeyboardEvent.code`: this winit's
/// `KeyCode` displays as it. `""` for a key it cannot identify.
pub(crate) fn code_name(key: winit::keyboard::KeyCode) -> String {
    match key {
        winit::keyboard::KeyCode::Unidentified => String::new(),
        key => key.to_string(),
    }
}

pub(crate) fn translate_modifiers(m: winit::keyboard::ModifiersState) -> PlatformModifiers {
    PlatformModifiers {
        shift: m.shift_key(),
        ctrl: m.control_key(),
        alt: m.alt_key(),
        meta: m.meta_key(),
    }
}
