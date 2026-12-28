//! A raw surface among what the interface puts over it and drags onto it, and
//! under a host that hands the app its events itself (#3893).

use super::*;

crate::shell::event_host::test_host::over_host_window!(
    a_press_repeated_past_an_overlay_is_heard_once,
    the_press_that_closes_a_select_list_is_the_surfaces,
    the_press_that_closes_a_select_list_under_a_lock_is_heard_once,
    the_touch_that_closes_a_select_list_under_a_lock_is_heard,
    a_drag_onto_the_surface_is_the_ordinary_handlers,
    events_handed_to_the_app_itself_are_routed,
    injected_text_keeps_the_modifiers,
);

/// Where the `<select>` and the draggable box of the page are.
const SELECT: (f64, f64) = (60.0, 420.0);
const DRAGGED: (f64, f64) = (220.0, 420.0);

pub(super) fn append_neighbours(scope: &mut RenderScope, root: &NodeHandle) {
    let place = |el: &NodeHandle, left: u32| {
        let style =
            format!("position: absolute; left: {left}px; top: 400px; width: 120px; height: 40px");
        el.set_attribute("style", &style);
        root.append_child(el);
    };
    let select = scope.create_element("select");
    for name in ["one", "two"] {
        let option = scope.create_element("option");
        option.set_attribute("value", name);
        option.append_child(&scope.create_text(name));
        select.append_child(&option);
    }
    place(&select, 20);
    let dragged = scope.create_element("div");
    dragged.set_attribute("draggable", "true");
    place(&dragged, 180);
}

/// A right press that closes an overlay and is delivered again is the
/// surface's under it, release and all.
#[test]
fn a_press_repeated_past_an_overlay_is_heard_once() {
    let mut p = page();
    p.listen(RawInputOptions::default());
    p.moved(BUTTON);
    p.button_of(WinitButton::Right, Pressed, BUTTON);
    let heard = p.heard();
    let downs = heard.iter().filter(|l| l.starts_with("down")).count();
    assert_eq!(downs, 1, "{heard:?}");
    assert!(heard.contains(&"down Right 220,170".into()), "{heard:?}");
    p.button_of(WinitButton::Right, Released, BUTTON);
    p.expect(&["up Right 220,170"]);
}

/// The press that closes an open `<select>` list goes on to the surface under
/// its backdrop (#3457).
#[test]
fn the_press_that_closes_a_select_list_is_the_surfaces() {
    let mut p = page();
    p.listen(RawInputOptions::default());
    p.click(SELECT);
    assert!(p.rt.main.app.open_select.is_some());
    p.heard();
    p.click(ON);
    assert!(p.rt.main.app.open_select.is_none());
    p.expect(&[
        "Entered",
        "KeyboardGained",
        "down Left 10,20",
        "up Left 10,20",
    ]);
    p.ordinary_heard_nothing();
}

/// Under a lock that press is the surface's from the start, so it is not told
/// again when the list has closed.
#[test]
fn the_press_that_closes_a_select_list_under_a_lock_is_heard_once() {
    let mut p = page();
    p.lock_host();
    let control = p.listen(RawInputOptions::default());
    p.click(SELECT);
    assert!(p.rt.main.app.open_select.is_some());
    control.request_lock();
    p.turn();
    assert!(crate::window::pointer_lock().is_some());
    p.heard();
    p.button(Pressed, ON);
    assert!(p.rt.main.app.open_select.is_none());
    let heard = p.heard();
    let buttons: Vec<_> = heard
        .iter()
        .filter(|l| l.starts_with("down") || l.starts_with("up"))
        .collect();
    assert_eq!(buttons.len(), 1, "{heard:?}");
    crate::window::set_pointer_lock_host(None);
}

/// A finger's is not: a lock is the mouse's, and the backdrop had the touch.
#[test]
fn the_touch_that_closes_a_select_list_under_a_lock_is_heard() {
    let mut p = page();
    p.lock_host();
    let control = p.listen(RawInputOptions::default());
    p.click(SELECT);
    control.request_lock();
    p.turn();
    p.heard();
    p.event(WindowEvent::PointerButton {
        device_id: None,
        state: Pressed,
        position: ON.into(),
        primary: true,
        is_macos_activation_click: false,
        button: ButtonSource::Touch {
            finger_id: FingerId::from_raw(7),
            force: None,
        },
    });
    assert!(p.rt.main.app.open_select.is_none());
    let heard = p.heard();
    assert!(heard.iter().any(|l| l.contains("Started")), "{heard:?}");
    crate::window::set_pointer_lock_host(None);
}

/// Drags are not in the stream, so the ordinary handler still has them.
#[test]
fn a_drag_onto_the_surface_is_the_ordinary_handlers() {
    let mut p = page();
    p.listen(RawInputOptions::default());
    p.moved(DRAGGED);
    p.button(Pressed, DRAGGED);
    for at in [(230.0, 410.0), (220.0, 300.0), (200.0, 200.0)] {
        p.moved(at);
        p.turn();
    }
    p.button(Released, (200.0, 200.0));
    p.turn();
    let ordinary = p.ordinary.borrow();
    let kinds: Vec<_> = ordinary.iter().map(|e| format!("{e:?}")).collect();
    for want in ["DragEnter", "Drop"] {
        assert!(
            kinds.iter().any(|k| k.starts_with(want)),
            "{want}: {kinds:?}"
        );
    }
    let heard = p.raw.lock().unwrap().clone();
    assert!(!heard.iter().any(|l| l.starts_with("down")), "{heard:?}");
}

/// An embed host's event, straight to the app: routed once, before the
/// dispatch.
#[test]
fn events_handed_to_the_app_itself_are_routed() {
    let mut p = page();
    p.listen(exclusive());
    let at = (ON.0 as f32, ON.1 as f32);
    for event in [
        PlatformEvent::MouseMove { x: at.0, y: at.1 },
        PlatformEvent::MouseDown {
            x: at.0,
            y: at.1,
            button: rinch_platform::MouseButton::Left,
        },
        PlatformEvent::KeyDown {
            key: KeyCode::KeyA,
            logical_key: None,
            text: Some("a".into()),
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Unknown,
        },
        PlatformEvent::MouseUp {
            x: at.0,
            y: at.1,
            button: rinch_platform::MouseButton::Left,
        },
    ] {
        p.rt.main.app.handle_event(event, (800, 600), 1.0);
    }
    assert_eq!(
        p.heard()[1..],
        [
            "Entered",
            "move 10,20",
            "KeyboardGained",
            "down Left 10,20",
            "keydown KeyA",
            "up Left 10,20"
        ]
    );
    // A line wheel, which the app hands itself again in pixels.
    let lines = PlatformEvent::MouseWheelLines {
        x: at.0,
        y: at.1,
        lines_x: 0.0,
        lines_y: 1.0,
    };
    p.rt.main.app.handle_event(lines, (800, 600), 1.0);
    p.expect(&["wheel 0,-40 at 10,20"]);
    p.ordinary_heard_nothing();
}

/// Text without a key (an on-screen keyboard's) leaves the modifiers as they
/// are.
#[test]
fn injected_text_keeps_the_modifiers() {
    let mut p = page();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    p.surface
        .set_raw_input_handler(RawInputOptions::default(), move |input| match input {
            RawInput::Key { modifiers, .. } | RawInput::Button { modifiers, .. } => {
                log.lock().unwrap().push(modifiers.ctrl);
            }
            _ => {}
        });
    p.click(ON);
    p.ctrl(true);
    seen.lock().unwrap().clear();
    let packet = Key::Unidentified(winit::keyboard::NativeKey::Windows(0xE7));
    p.event(WindowEvent::KeyboardInput {
        device_id: None,
        event: KeyEvent {
            physical_key: PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Windows(0)),
            logical_key: packet.clone(),
            text: Some("x".into()),
            location: KeyLocation::Standard,
            state: Pressed,
            repeat: false,
            text_with_all_modifiers: Some("x".into()),
            key_without_modifiers: packet,
        },
        is_synthetic: false,
    });
    p.button(Pressed, ON);
    assert_eq!(*seen.lock().unwrap(), [true, true, true]);
}
