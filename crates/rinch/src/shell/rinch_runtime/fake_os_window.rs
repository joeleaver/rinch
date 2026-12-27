//! A winit window for the shell's tests (#3296 moved it out of
//! `zoom_tests`, which it was written for): only a display scale and a
//! surface size, recording what is asked of it.

use winit::dpi::PhysicalSize;

/// A winit window that is a display scale and a surface size, recording the
/// sizes asked of it: the zoom's real-window paths (`WinitWindow`'s scale,
/// a layer surface's `Moved` and gesture) driven without a compositor.
#[derive(Debug)]
pub(super) struct FakeOsWindow {
    pub(super) scale: f64,
    pub(super) size: PhysicalSize<u32>,
    pub(super) requested: std::sync::Mutex<Vec<winit::dpi::Size>>,
    pub(super) ime: std::sync::Mutex<Vec<winit::window::ImeRequest>>,
    /// Each `set_min_surface_size` / `set_max_surface_size`, in order.
    pub(super) min_sizes: std::sync::Mutex<Vec<Option<winit::dpi::Size>>>,
    pub(super) max_sizes: std::sync::Mutex<Vec<Option<winit::dpi::Size>>>,
    /// Where the window is on the desktop, shared so a test can move it
    /// after the window is boxed.
    pub(super) place: std::sync::Arc<std::sync::Mutex<FakePlace>>,
}

/// A [`FakeOsWindow`]'s place on the desktop, in physical px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct FakePlace {
    /// `outer_position`: `None` answers `NotSupported`, as Wayland does.
    pub(super) outer: Option<(i32, i32)>,
    pub(super) outer_size: (u32, u32),
    /// `surface_position`: the surface's corner relative to the window's.
    pub(super) surface: (i32, i32),
    pub(super) window_type: winit::window::WindowType,
    /// A surface size the window was resized to since it was made, which
    /// `surface_size` answers in place of the first.
    pub(super) resized: Option<(u32, u32)>,
}

impl Default for FakePlace {
    fn default() -> Self {
        FakePlace {
            outer: None,
            outer_size: (0, 0),
            surface: (0, 0),
            window_type: winit::window::WindowType::Window,
            resized: None,
        }
    }
}

impl FakeOsWindow {
    /// The fake as the shell's window: itself, or a stand-in for it when the
    /// test runs over two threads (`event_host::test_host`).
    pub(super) fn into_window(self) -> crate::shell::window::WinitWindow {
        crate::shell::window::WinitWindow::new(crate::shell::event_host::test_host::os_window(
            Box::new(self),
        ))
    }

    pub(super) fn new(scale: f64, size: (u32, u32)) -> Self {
        FakeOsWindow {
            scale,
            size: PhysicalSize::new(size.0, size.1),
            requested: Default::default(),
            ime: Default::default(),
            min_sizes: Default::default(),
            max_sizes: Default::default(),
            place: Default::default(),
        }
    }
}

#[allow(unused_variables)]
mod window_impl {
    use super::FakeOsWindow;
    use winit::cursor::Cursor;
    use winit::dpi::{PhysicalInsets, PhysicalPosition, PhysicalSize, Position, Size};
    use winit::error::RequestError;
    use winit::icon::Icon;
    use winit::monitor::{Fullscreen, MonitorHandle};
    use winit::raw_window_handle as rwh_06;
    use winit::window::*;

    impl Window for FakeOsWindow {
        fn window_type(&self) -> WindowType {
            self.place.lock().unwrap().window_type
        }
        fn id(&self) -> WindowId {
            // Its address: unique among the windows alive, as winit's are.
            WindowId::from_raw(std::ptr::from_ref(self).addr())
        }
        fn scale_factor(&self) -> f64 {
            self.scale
        }
        fn request_redraw(&self) {}
        fn pre_present_notify(&self) {
            unimplemented!("FakeOsWindow::pre_present_notify")
        }
        fn reset_dead_keys(&self) {
            unimplemented!("FakeOsWindow::reset_dead_keys")
        }
        fn surface_position(&self) -> PhysicalPosition<i32> {
            self.place.lock().unwrap().surface.into()
        }
        fn outer_position(&self) -> Result<PhysicalPosition<i32>, RequestError> {
            match self.place.lock().unwrap().outer {
                Some(p) => Ok(p.into()),
                None => Err(winit::error::NotSupportedError::new("no position").into()),
            }
        }
        fn set_outer_position(&self, position: Position) {
            unimplemented!("FakeOsWindow::set_outer_position")
        }
        fn surface_size(&self) -> PhysicalSize<u32> {
            match self.place.lock().unwrap().resized {
                Some(size) => size.into(),
                None => self.size,
            }
        }
        fn request_surface_size(&self, size: Size) -> Option<PhysicalSize<u32>> {
            self.requested.lock().unwrap().push(size);
            None
        }
        fn outer_size(&self) -> PhysicalSize<u32> {
            self.place.lock().unwrap().outer_size.into()
        }
        fn safe_area(&self) -> PhysicalInsets<u32> {
            PhysicalInsets::new(0, 0, 0, 0)
        }
        fn set_min_surface_size(&self, min_size: Option<Size>) {
            self.min_sizes.lock().unwrap().push(min_size);
        }
        fn set_max_surface_size(&self, max_size: Option<Size>) {
            self.max_sizes.lock().unwrap().push(max_size);
        }
        fn surface_resize_increments(&self) -> Option<PhysicalSize<u32>> {
            None
        }
        fn set_surface_resize_increments(&self, increments: Option<Size>) {
            unimplemented!("FakeOsWindow::set_surface_resize_increments")
        }
        fn set_title(&self, title: &str) {
            unimplemented!("FakeOsWindow::set_title")
        }
        fn set_transparent(&self, transparent: bool) {
            unimplemented!("FakeOsWindow::set_transparent")
        }
        fn set_blur(&self, blur: bool) {
            unimplemented!("FakeOsWindow::set_blur")
        }
        fn set_visible(&self, visible: bool) {
            unimplemented!("FakeOsWindow::set_visible")
        }
        fn is_visible(&self) -> Option<bool> {
            Some(true)
        }
        fn set_resizable(&self, resizable: bool) {
            unimplemented!("FakeOsWindow::set_resizable")
        }
        fn is_resizable(&self) -> bool {
            true
        }
        fn set_enabled_buttons(&self, buttons: WindowButtons) {
            unimplemented!("FakeOsWindow::set_enabled_buttons")
        }
        fn enabled_buttons(&self) -> WindowButtons {
            WindowButtons::all()
        }
        fn set_minimized(&self, minimized: bool) {
            unimplemented!("FakeOsWindow::set_minimized")
        }
        fn is_minimized(&self) -> Option<bool> {
            Some(false)
        }
        fn set_maximized(&self, maximized: bool) {
            unimplemented!("FakeOsWindow::set_maximized")
        }
        fn is_maximized(&self) -> bool {
            false
        }
        fn set_fullscreen(&self, fullscreen: Option<Fullscreen>) {
            unimplemented!("FakeOsWindow::set_fullscreen")
        }
        fn fullscreen(&self) -> Option<Fullscreen> {
            None
        }
        fn set_decorations(&self, decorations: bool) {
            unimplemented!("FakeOsWindow::set_decorations")
        }
        fn is_decorated(&self) -> bool {
            true
        }
        fn set_window_level(&self, level: WindowLevel) {
            unimplemented!("FakeOsWindow::set_window_level")
        }
        fn set_window_icon(&self, window_icon: Option<Icon>) {
            unimplemented!("FakeOsWindow::set_window_icon")
        }
        fn request_ime_update(&self, request: ImeRequest) -> Result<(), ImeRequestError> {
            self.ime.lock().unwrap().push(request);
            Ok(())
        }
        fn ime_capabilities(&self) -> Option<ImeCapabilities> {
            None
        }
        fn focus_window(&self) {
            unimplemented!("FakeOsWindow::focus_window")
        }
        fn has_focus(&self) -> bool {
            false
        }
        fn request_user_attention(&self, request_type: Option<UserAttentionType>) {
            unimplemented!("FakeOsWindow::request_user_attention")
        }
        fn set_theme(&self, theme: Option<Theme>) {
            unimplemented!("FakeOsWindow::set_theme")
        }
        fn theme(&self) -> Option<Theme> {
            None
        }
        fn set_content_protected(&self, protected: bool) {
            unimplemented!("FakeOsWindow::set_content_protected")
        }
        fn title(&self) -> String {
            String::new()
        }
        fn set_cursor(&self, cursor: Cursor) {
            unimplemented!("FakeOsWindow::set_cursor")
        }
        fn set_cursor_position(&self, position: Position) -> Result<(), RequestError> {
            unimplemented!("FakeOsWindow::set_cursor_position")
        }
        fn set_cursor_grab(&self, mode: CursorGrabMode) -> Result<(), RequestError> {
            unimplemented!("FakeOsWindow::set_cursor_grab")
        }
        fn set_cursor_visible(&self, visible: bool) {
            unimplemented!("FakeOsWindow::set_cursor_visible")
        }
        fn drag_window(&self) -> Result<(), RequestError> {
            unimplemented!("FakeOsWindow::drag_window")
        }
        fn drag_resize_window(&self, direction: ResizeDirection) -> Result<(), RequestError> {
            unimplemented!("FakeOsWindow::drag_resize_window")
        }
        fn show_window_menu(&self, position: Position) {
            unimplemented!("FakeOsWindow::show_window_menu")
        }
        fn set_cursor_hittest(&self, hittest: bool) -> Result<(), RequestError> {
            unimplemented!("FakeOsWindow::set_cursor_hittest")
        }
        fn current_monitor(&self) -> Option<MonitorHandle> {
            None
        }
        fn available_monitors(&self) -> Box<dyn Iterator<Item = MonitorHandle>> {
            Box::new(std::iter::empty())
        }
        fn primary_monitor(&self) -> Option<MonitorHandle> {
            None
        }
        fn rwh_06_display_handle(&self) -> &dyn rwh_06::HasDisplayHandle {
            self
        }
        fn rwh_06_window_handle(&self) -> &dyn rwh_06::HasWindowHandle {
            self
        }
    }

    impl rwh_06::HasDisplayHandle for FakeOsWindow {
        fn display_handle(&self) -> Result<rwh_06::DisplayHandle<'_>, rwh_06::HandleError> {
            Err(rwh_06::HandleError::Unavailable)
        }
    }

    impl rwh_06::HasWindowHandle for FakeOsWindow {
        fn window_handle(&self) -> Result<rwh_06::WindowHandle<'_>, rwh_06::HandleError> {
            Err(rwh_06::HandleError::Unavailable)
        }
    }
}

/// Run `f` with the fake behind `window` and answer what it answers: the fake
/// itself, or the one its stand-in ([`HostWindow`]) stands for, after
/// everything the test had asked of it so far.
///
/// [`HostWindow`]: crate::shell::event_host::HostWindow
pub(super) fn with_fake<R: Send + 'static>(
    window: &dyn winit::window::Window,
    f: impl FnOnce(&FakeOsWindow) -> R + Send + 'static,
) -> R {
    crate::shell::event_host::ask_window(window, |w| {
        f(w.cast_ref::<FakeOsWindow>().expect("the fake"))
    })
    .expect("the fake's thread runs")
}
