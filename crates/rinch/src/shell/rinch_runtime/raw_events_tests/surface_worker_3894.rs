//! The script a browser runs too (`tests/support/surface_worker_script.rs`),
//! played through winit's events to a worker's thread.

use super::*;
use crate::surface_worker::tests::{Desk, script::*};

#[test]
fn a_surface_worker_hears_input_and_messages_in_the_one_order() {
    let desk = Desk::new();
    let mut p = page_with(desk.worker.surface());
    let at = |x: f32, y: f32| (f64::from(x) + 100.0, f64::from(y) + 50.0);
    for does in SCRIPT {
        match *does {
            Does::Send(message) => desk.worker.send(message.into()),
            Does::Move(x, y) => p.moved(at(x, y)),
            Does::Press(x, y) => p.button(Pressed, at(x, y)),
            Does::Release(x, y) => p.button(Released, at(x, y)),
            Does::Wheel(x, y) => {
                assert_eq!((x, y), (10.0, 20.0), "winit's wheel is at the pointer");
                p.event(WindowEvent::MouseWheel {
                    device_id: None,
                    delta: winit::event::MouseScrollDelta::LineDelta(0.0, -1.0),
                    phase: winit::event::TouchPhase::Moved,
                    source: winit::event::ScrollSource::Unknown,
                });
            }
            Does::KeyDown => p.w(Pressed, false),
            Does::KeyUp => p.w(Released, false),
        }
        p.turn();
    }
    desk.wait("the last message", |d| d.has("message 4 four"));
    assert_eq!(desk.heard(), HEARD);
}
