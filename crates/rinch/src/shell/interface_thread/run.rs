//! The interface thread's event loop: it hands [`RinchRuntime`] what winit
//! would, in winit's order, with a [`HostLoop`] in place of winit's own.
//!
//! One turn: the messages in the order they came, a wake (`proxy_wake_up`),
//! the windows that asked for a redraw, `about_to_wait`. A redraw asked for
//! in `about_to_wait` starts the next turn at once.

use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};

use super::Started;
use super::mail::{ToInterface, Turn};
use crate::RunError;
use crate::shell::event_host::HostLoop;
use crate::shell::rinch_runtime::RinchRuntime;

/// Run `runtime` until it asks to exit or the event loop ends. It is dropped
/// here: its windows close, its documents go, while the event thread still
/// answers.
pub(crate) fn run(started: &Started, mut runtime: RinchRuntime) -> Result<(), RunError> {
    let mut event_loop: Option<HostLoop> = None;
    loop {
        let turn = started.mail.take(
            deadline(event_loop.as_ref()),
            event_loop.as_ref().map(HostLoop::redraws),
        );
        if turn.over {
            return Ok(());
        }
        turn_of(started, &mut runtime, &mut event_loop, turn);
        if event_loop.as_ref().is_some_and(HostLoop::exiting) {
            return runtime.take_refused().map_or(Ok(()), Err);
        }
    }
}

/// When the next turn begins without a message.
fn deadline(event_loop: Option<&HostLoop>) -> Option<Instant> {
    // Nothing runs before the loop's facts have come.
    let event_loop = event_loop?;
    match event_loop.control_flow() {
        ControlFlow::Wait => None,
        ControlFlow::Poll => Some(Instant::now()),
        ControlFlow::WaitUntil(at) => Some(at),
    }
}

fn turn_of(
    started: &Started,
    runtime: &mut RinchRuntime,
    event_loop: &mut Option<HostLoop>,
    turn: Turn,
) {
    if let Some(event_loop) = event_loop {
        runtime.new_events(event_loop, StartCause::Poll);
    }
    for message in turn.messages {
        match (message, &mut *event_loop) {
            (ToInterface::SurfacesReady(facts), slot) => {
                if let Some(event_loop) = slot {
                    event_loop.update(*facts);
                } else {
                    let made = HostLoop::new(started.queue, *facts);
                    let mail = started.mail.clone();
                    made.redraws().wake_with(move || mail.look_again());
                    *slot = Some(made);
                }
                let event_loop = slot.as_ref().expect("made above");
                runtime.can_create_surfaces(event_loop);
                // The main window was refused: nothing may make another.
                if event_loop.exiting() {
                    return;
                }
            }
            (ToInterface::Outputs(facts), Some(event_loop)) => {
                event_loop.update(*facts);
                runtime.monitors_changed(event_loop);
            }
            (ToInterface::Window(id, event, facts), Some(event_loop)) => {
                if let WindowEvent::DragEntered { id, .. } = &event {
                    event_loop.drag_entered(*id);
                }
                if !runtime.window_news(id, facts.map(|facts| *facts), &event) {
                    continue;
                }
                match event {
                    WindowEvent::RedrawRequested => event_loop.redraws().ask(id),
                    WindowEvent::CloseRequested => {
                        runtime.window_event(event_loop, id, WindowEvent::CloseRequested);
                        started.watch.closes.answered(id);
                    }
                    event => runtime.window_event(event_loop, id, event),
                }
            }
            (ToInterface::Device(device, event), Some(event_loop)) => {
                runtime.device_event(event_loop, device, event);
            }
            (ToInterface::Raw(told), Some(event_loop)) => runtime.raw_told(event_loop, told),
            // winit sends nothing before `can_create_surfaces` but wakes.
            (_, None) => {}
        }
    }
    let Some(event_loop) = event_loop else {
        return;
    };
    if turn.woken {
        runtime.proxy_wake_up(event_loop);
    }
    for id in event_loop.redraws().take() {
        runtime.window_event(event_loop, id, WindowEvent::RedrawRequested);
    }
    runtime.about_to_wait(event_loop);
    runtime.publish_raw_input();
}
