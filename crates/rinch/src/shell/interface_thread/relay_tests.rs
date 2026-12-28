//! What the relay does with events that do not come from winit.

use winit::event::{MouseScrollDelta, ScrollSource, TouchPhase};

use super::*;
use crate::shell::event_host::test_host::host_with;
use crate::shell::event_host::test_window::TestWindow;

fn scroll(x: f32) -> WindowEvent {
    WindowEvent::MouseWheel {
        device_id: None,
        delta: MouseScrollDelta::LineDelta(x, 0.0),
        phase: TouchPhase::Moved,
        source: ScrollSource::Finger,
    }
}

/// A touchpad's gestures reach the interface in order, and one for a window
/// that has closed since does not.
#[test]
fn late_events_reach_the_interface() {
    let window: Box<dyn winit::window::Window> = Box::new(TestWindow::default());
    let id = window.id();
    let gone = WindowId::from_raw(id.into_raw() + 1);
    let mail = Arc::new(Mail::default());
    let ending = Arc::new(Ending::default());
    ending.watch(std::thread::spawn(|| Ok(())), || {});
    let mut relay = Relay {
        host: host_with(window),
        queue: Queue::new(|| {}),
        mail: mail.clone(),
        ending,
        watch: Watch::new(None, || {}),
    };
    relay.route_late(vec![
        (id, scroll(1.0)),
        (gone, scroll(2.0)),
        (id, scroll(3.0)),
    ]);
    drop(relay);
    let came: Vec<_> = mail
        .take(None, None)
        .messages
        .into_iter()
        .map(|message| match message {
            ToInterface::Window(to, event, None) => (to, event),
            _ => panic!("not a scroll"),
        })
        .collect();
    assert_eq!(came, [(id, scroll(1.0)), (id, scroll(3.0))]);
}
