//! Tests: an event loop with no OS behind it.

/// An event loop for `window_event_for` with no OS behind it: it records
/// `exit` and when it is to wake, and anything else it is asked for is a test failure.
#[derive(Debug, Default)]
pub(super) struct RecordingLoop {
    pub(super) exited: std::cell::Cell<bool>,
    pub(super) control_flow: std::cell::Cell<winit::event_loop::ControlFlow>,
}

impl winit::event_loop::ActiveEventLoop for RecordingLoop {
    fn create_proxy(&self) -> winit::event_loop::EventLoopProxy {
        unimplemented!("not asked by a Destroyed")
    }
    fn create_window(
        &self,
        _: winit::window::WindowAttributes,
    ) -> Result<Box<dyn winit::window::Window>, winit::error::CreateWindowError> {
        unimplemented!("not asked by a Destroyed")
    }
    fn create_custom_cursor(
        &self,
        _: winit::cursor::CustomCursorSource,
    ) -> Result<winit::cursor::CustomCursor, winit::error::CustomCursorError> {
        unimplemented!("not asked by a Destroyed")
    }
    fn available_monitors(&self) -> Box<dyn Iterator<Item = winit::monitor::MonitorHandle>> {
        Box::new(std::iter::empty())
    }
    fn primary_monitor(&self) -> Option<winit::monitor::MonitorHandle> {
        None
    }
    fn listen_device_events(&self, _: winit::event_loop::DeviceEvents) {}
    fn system_theme(&self) -> Option<winit::window::Theme> {
        None
    }
    fn set_control_flow(&self, control_flow: winit::event_loop::ControlFlow) {
        self.control_flow.set(control_flow);
    }
    fn control_flow(&self) -> winit::event_loop::ControlFlow {
        self.control_flow.get()
    }
    fn exit(&self) {
        self.exited.set(true);
    }
    fn exiting(&self) -> bool {
        self.exited.get()
    }
    fn owned_display_handle(&self) -> winit::event_loop::OwnedDisplayHandle {
        unimplemented!("not asked by a Destroyed")
    }
    fn rwh_06_handle(&self) -> &dyn winit::raw_window_handle::HasDisplayHandle {
        unimplemented!("not asked by a Destroyed")
    }
}
