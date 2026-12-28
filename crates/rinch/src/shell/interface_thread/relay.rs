//! The event thread's `ApplicationHandler` when the interface has a thread
//! of its own: it owns the real windows, runs what the interface posts, and
//! passes winit's events on. It never waits for the interface.

use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::WindowId;

use super::ending::{Ending, Watch};
use super::mail::{Mail, ToInterface};
use crate::shell::event_host::{EventHost, EventSide, LoopFacts, Queue, raw::RawTold};

pub(super) struct Relay {
    pub(super) host: EventHost,
    pub(super) queue: &'static Queue,
    pub(super) mail: Arc<Mail>,
    pub(super) ending: Arc<Ending>,
    pub(super) watch: Arc<Watch>,
}

/// Whether `event` can come with a change of the window's facts. Reading them
/// is several round trips to an X server, so input does not.
fn changes_facts(event: &WindowEvent) -> bool {
    !matches!(
        event,
        WindowEvent::PointerMoved { .. }
            | WindowEvent::PointerEntered { .. }
            | WindowEvent::PointerLeft { .. }
            | WindowEvent::PointerButton { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::KeyboardInput { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Ime(_)
            | WindowEvent::RedrawRequested
            | WindowEvent::ActivationTokenDone { .. }
            | WindowEvent::Destroyed
    )
}

impl Relay {
    fn send_window_event(&mut self, id: WindowId, event: WindowEvent) {
        self.host.tell_presenter(id, &event);
        let facts = changes_facts(&event)
            .then(|| self.host.facts(id))
            .flatten()
            .map(Box::new);
        self.mail.send(ToInterface::Window(id, event, facts));
    }

    /// The raw surfaces hear `event` here, then the interface gets it, however
    /// late.
    fn route_window_event(&mut self, id: WindowId, event: WindowEvent) {
        let told = self.host.raw_window_event(id, &event);
        self.tell_raw(told);
        self.send_window_event(id, event);
        self.settle_raw();
    }

    /// `events` came outside winit, for windows that may be gone since.
    fn route_late(&mut self, events: Vec<(WindowId, WindowEvent)>) {
        for (id, event) in events {
            if self.host.window(id).is_some() {
                self.route_window_event(id, event);
            }
        }
    }

    fn tell_raw(&self, told: Vec<RawTold>) {
        for told in told {
            self.mail.send(ToInterface::Raw(told));
        }
    }

    fn settle_raw(&mut self) {
        let told = self.host.raw_settle();
        self.tell_raw(told);
    }

    /// Answers whether all of it ran; what did not is run at the next wake,
    /// which is on its way.
    fn run_queue(&mut self, event_loop: &dyn ActiveEventLoop) -> bool {
        let all = self
            .queue
            .run(&mut EventSide::new(&mut self.host, Some(event_loop)));
        for (id, size) in self.host.take_resized() {
            self.send_window_event(id, WindowEvent::SurfaceResized(size));
        }
        self.settle_raw();
        all
    }
}

/// The window events the platform kept until the end of the loop's turn: a
/// Windows touchpad's gestures, which DirectManipulation reports on this
/// thread.
fn late_events() -> Vec<(WindowId, WindowEvent)> {
    #[cfg(target_os = "windows")]
    return crate::shell::rinch_runtime::windows_touchpad::take_events();
    #[cfg(not(target_os = "windows"))]
    Vec::new()
}

impl ApplicationHandler for Relay {
    fn about_to_wait(&mut self, _event_loop: &dyn ActiveEventLoop) {
        self.route_late(late_events());
    }

    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
        let facts = Box::new(LoopFacts::read(event_loop));
        self.mail.send(ToInterface::SurfacesReady(facts));
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        let all = self.run_queue(event_loop);
        // The interface's thread is over, its thread-locals dropped, and
        // what they posted has run.
        if all && self.ending.is_over() && self.run_queue(event_loop) {
            event_loop.exit();
        }
    }

    fn monitors_changed(&mut self, event_loop: &dyn ActiveEventLoop) {
        let facts = Box::new(LoopFacts::read(event_loop));
        self.mail.send(ToInterface::Outputs(facts));
    }

    fn window_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        #[cfg(target_os = "windows")]
        if let Some(window) = self.host.window(window_id) {
            crate::shell::rinch_runtime::windows_touchpad::ensure(window);
        }
        match &event {
            WindowEvent::CloseRequested => {
                let dialogs = self.host.dialogs();
                self.watch
                    .close_requested(window_id, Instant::now(), dialogs);
            }
            // The desktop's theme is one of the loop's facts too.
            WindowEvent::ThemeChanged(_) => self.monitors_changed(event_loop),
            _ => self.host.file_drag_event(event_loop, window_id, &event),
        }
        self.route_window_event(window_id, event);
    }

    fn device_event(
        &mut self,
        _event_loop: &dyn ActiveEventLoop,
        device_id: Option<DeviceId>,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::PointerMotion { delta: (dx, dy) } = event {
            self.host.raw_motion(dx, dy);
        }
        self.mail.send(ToInterface::Device(device_id, event));
        self.settle_raw();
    }
}

impl Drop for Relay {
    /// The event loop is over, on its own or because the interface ended.
    /// The real windows go only once nothing of the interface can draw on
    /// them any more.
    fn drop(&mut self) {
        self.queue.close();
        self.mail.end();
        if !self.ending.wait_over(super::ending::LATE) {
            tracing::error!(
                "rinch: the interface thread did not end after the event loop had; its \
                 windows are left as they are"
            );
            std::mem::forget(std::mem::take(&mut self.host));
        }
    }
}

#[cfg(test)]
#[path = "relay_tests.rs"]
mod tests;
