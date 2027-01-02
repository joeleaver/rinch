//! Which touch the iOS gesture follows, and when it asks the loop to wake.

use std::time::{Duration, Instant};

use winit::dpi::PhysicalPosition;
use winit::event::{ButtonSource, ElementState, FingerId, PointerKind, PointerSource, WindowEvent};

use super::touch_input::{Contact, TouchInput, contact_event};
use crate::shell::touch_gesture::TouchAction;

const FIRST: Contact = Contact::Finger(1);
const SECOND: Contact = Contact::Finger(2);

fn button(state: ElementState, button: ButtonSource) -> WindowEvent {
    WindowEvent::PointerButton {
        device_id: None,
        primary: true,
        state,
        position: PhysicalPosition::new(30.0, 60.0),
        button,
        is_macos_activation_click: false,
    }
}

fn finger() -> ButtonSource {
    ButtonSource::Touch {
        finger_id: FingerId::from_raw(1),
        force: None,
    }
}

#[test]
fn a_finger_is_read_from_every_event_it_sends() {
    let at = (30.0, 60.0);
    let read = |event| contact_event(&event);
    assert_eq!(
        read(button(ElementState::Pressed, finger())),
        Some((FIRST, TouchAction::Down, at))
    );
    assert_eq!(
        read(button(ElementState::Released, finger())),
        Some((FIRST, TouchAction::Up, at))
    );
    assert_eq!(
        read(WindowEvent::PointerMoved {
            device_id: None,
            primary: true,
            position: PhysicalPosition::new(30.0, 60.0),
            source: PointerSource::Touch {
                finger_id: FingerId::from_raw(1),
                force: None,
            },
        }),
        Some((FIRST, TouchAction::Move, at))
    );
    assert_eq!(
        read(WindowEvent::PointerLeft {
            device_id: None,
            primary: true,
            position: Some(PhysicalPosition::new(30.0, 60.0)),
            kind: PointerKind::Touch(FingerId::from_raw(1)),
        }),
        Some((FIRST, TouchAction::Cancel, at))
    );
}

/// A mouse on an iPad stays a mouse.
#[test]
fn a_mouse_is_not_a_touch() {
    let press = button(
        ElementState::Pressed,
        ButtonSource::Mouse(winit::event::MouseButton::Left),
    );
    assert_eq!(contact_event(&press), None);
}

#[test]
fn a_second_finger_is_not_followed() {
    let mut touch = TouchInput::default();
    assert!(touch.follows(FIRST, TouchAction::Down));
    assert!(!touch.follows(SECOND, TouchAction::Down));
    assert!(!touch.follows(SECOND, TouchAction::Move));
    assert!(!touch.follows(SECOND, TouchAction::Up));
    assert!(touch.follows(FIRST, TouchAction::Move));
    assert!(touch.follows(FIRST, TouchAction::Up));
    // The next press starts over, whichever finger makes it.
    assert!(touch.follows(SECOND, TouchAction::Down));
}

/// winit sends `PointerLeft` after a lift too; it must not cancel the fling.
#[test]
fn leaving_after_a_lift_is_not_a_cancel() {
    let mut touch = TouchInput::default();
    assert!(touch.follows(FIRST, TouchAction::Down));
    assert!(touch.follows(FIRST, TouchAction::Up));
    assert!(!touch.follows(FIRST, TouchAction::Cancel));
}

#[test]
fn the_loop_is_woken_for_a_long_press_and_a_fling_only() {
    let mut touch = TouchInput::default();
    let start = Instant::now();
    let ms = |n| start + Duration::from_millis(n);
    let mut events = Vec::new();
    assert_eq!(touch.due(start), None);

    touch
        .gesture
        .process(TouchAction::Down, 100.0, 400.0, start, &mut events);
    let long_press = touch.due(ms(100)).expect("a still press is waited for");
    assert!(long_press > ms(100));
    assert_eq!(touch.due(ms(200)), Some(long_press));

    for step in 1..=6u16 {
        let y = 400.0 - 30.0 * f32::from(step);
        let at = ms(u64::from(step) * 10);
        touch
            .gesture
            .process(TouchAction::Move, 100.0, y, at, &mut events);
    }
    assert_eq!(touch.due(ms(60)), None, "a drag brings its own events");

    touch
        .gesture
        .process(TouchAction::Up, 100.0, 220.0, ms(60), &mut events);
    assert!(touch.due(ms(60)).is_some_and(|at| at > ms(60)));
}
