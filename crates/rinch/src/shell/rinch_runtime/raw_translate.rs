//! winit's window events as raw input events (#3893): pure functions of the
//! event and a few facts about its window, for whichever thread routes them.

use super::*;
use crate::app::raw_host::{self, RawEvent};
use crate::raw_input::RawButton;
use crate::raw_input::route::KeyInput;

/// What a pointer event does not say itself.
pub(in crate::shell) struct PointerFacts<'a> {
    /// Physical pixels to a logical one, the app's zoom included.
    pub(in crate::shell) scale: f64,
    /// Where the mouse's last move put it, in logical pixels.
    pub(in crate::shell) cursor: (f32, f32),
    /// Whether the pointer of this id has a button down.
    pub(in crate::shell) is_down: &'a dyn Fn(u64) -> bool,
}

/// The raw spelling of the button winit names.
fn raw_button(button: &winit::event::ButtonSource) -> RawButton {
    match button.clone().mouse_button() {
        Some(MouseButton::Left) => RawButton::Left,
        Some(MouseButton::Right) => RawButton::Right,
        Some(MouseButton::Middle) => RawButton::Middle,
        Some(MouseButton::Back) => RawButton::Back,
        Some(MouseButton::Forward) => RawButton::Forward,
        Some(other) => RawButton::Other(other as u16),
        None => match button {
            winit::event::ButtonSource::Unknown(n) => RawButton::Other(*n),
            _ => RawButton::Other(u16::MAX),
        },
    }
}

/// A key with a place on the keyboard, as the router takes it. `None` for one
/// that only types text (an injected character), which has no release.
fn raw_key(event: &winit::event::KeyEvent, mods: Modifiers) -> Option<KeyInput> {
    use winit::keyboard::PhysicalKey;
    if RinchRuntime::is_text_only_key(event) {
        return None;
    }
    let PhysicalKey::Code(code) = event.physical_key else {
        return None;
    };
    let pressed = event.state == ElementState::Pressed;
    let logical = RinchRuntime::winit_logical_key_str(&event.logical_key);
    let unmodified = match &event.key_without_modifiers {
        winit::keyboard::Key::Character(s) => Some(s.as_str()),
        _ => None,
    };
    let text = event.text.as_deref().filter(|_| pressed);
    let text = rinch_platform::alt_graph_filtered_text(
        rinch_platform::alt_graph_is_ctrl_alt(),
        mods,
        text,
        unmodified,
    );
    Some(KeyInput {
        code: RinchRuntime::code_name(code),
        key: raw_host::key_str(RinchRuntime::translate_key(code), text, logical.as_deref()),
        text: raw_host::typed_text(text),
        pressed,
        repeat: Some(event.repeat),
        modifiers: mods.into(),
    })
}

/// What `event` types: a key, or text without one, which is pressed and
/// released at once (the second).
pub(in crate::shell) fn raw_keys(
    event: &winit::event::KeyEvent,
    mods: Modifiers,
) -> Option<(KeyInput, Option<KeyInput>)> {
    if let Some(key) = raw_key(event, mods) {
        return Some((key, None));
    }
    let Some(PlatformEvent::KeyDown { text, .. }) = RinchRuntime::text_only_key_down(event) else {
        return None;
    };
    let key = KeyInput {
        code: String::new(),
        key: text.clone().unwrap_or_default(),
        text,
        pressed: true,
        repeat: Some(false),
        modifiers: mods.into(),
    };
    let release = KeyInput {
        text: None,
        pressed: false,
        ..key.clone()
    };
    Some((key, Some(release)))
}

pub(in crate::shell) fn raw_modifiers(m: &winit::event::Modifiers) -> Modifiers {
    let mods = m.state();
    Modifiers {
        shift: mods.shift_key(),
        ctrl: mods.control_key(),
        alt: mods.alt_key(),
        meta: mods.meta_key(),
    }
}

/// The raw event a pointer or focus event is.
pub(in crate::shell) fn raw_pointer_event(
    event: &WindowEvent,
    facts: &PointerFacts<'_>,
) -> Option<RawEvent> {
    let scale = facts.scale;
    let logical = |p: &winit::dpi::PhysicalPosition<f64>| {
        let (x, y) = to_logical_point((p.x, p.y), scale);
        (x as f32, y as f32)
    };
    Some(match event {
        WindowEvent::PointerMoved {
            position,
            primary,
            source,
            ..
        } => {
            let down = (facts.is_down)(pointer_id_of(source));
            RawEvent::Moved(
                surface_pointer_of(source, *primary, down),
                logical(position),
            )
        }
        WindowEvent::PointerEntered {
            position,
            primary,
            kind: winit::event::PointerKind::Mouse,
            ..
        } => {
            let id = SurfacePointer::mouse(false).id;
            let pointer = SurfacePointer {
                primary: *primary,
                ..SurfacePointer::mouse((facts.is_down)(id))
            };
            RawEvent::Moved(pointer, logical(position))
        }
        WindowEvent::PointerLeft {
            kind: winit::event::PointerKind::Mouse,
            ..
        } => RawEvent::Left,
        WindowEvent::PointerLeft {
            kind: winit::event::PointerKind::Touch(finger),
            ..
        } => RawEvent::Cancelled(Some(SurfacePointer {
            id: TOUCH_POINTER_BASE + finger.into_raw() as u64,
            kind: SurfacePointerKind::Touch,
            pressure: 0.0,
            primary: false,
        })),
        WindowEvent::PointerButton {
            state,
            position,
            primary,
            button,
            ..
        } => {
            let pressed = *state == ElementState::Pressed;
            // Judged where the interface judges it: a mouse's where its
            // last move put it.
            let at = match button {
                winit::event::ButtonSource::Mouse(_) => facts.cursor,
                _ => logical(position),
            };
            let button_name = raw_button(button);
            RawEvent::Button {
                pointer: surface_pointer_of_button(button, *primary, pressed),
                button: button_name,
                pressed,
                at,
            }
        }
        WindowEvent::MouseWheel { delta, .. } => {
            let at = facts.cursor;
            raw_host::raw_wheel_of(&wheel_platform_event(*delta, at, scale)?)?
        }
        WindowEvent::Focused(focused) => RawEvent::WindowFocus(*focused),
        _ => return None,
    })
}
