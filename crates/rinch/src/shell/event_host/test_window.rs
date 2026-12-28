//! A winit window that writes down each call it gets, and on which thread.

use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use winit::cursor::Cursor;
use winit::dpi::{PhysicalInsets, PhysicalPosition, PhysicalSize, Position, Size};
use winit::error::{NotSupportedError, RequestError};
use winit::icon::Icon;
use winit::monitor::{Fullscreen, MonitorHandle};
use winit::raw_window_handle as rwh_06;
use winit::window::*;

/// The calls a [`TestWindow`] got, in order; its drop is the last.
pub(super) type Calls = Arc<Mutex<Vec<(&'static str, ThreadId)>>>;

/// The names in `calls`, taken.
pub(super) fn take(calls: &Calls) -> Vec<&'static str> {
    let calls = std::mem::take(&mut *calls.lock().unwrap());
    calls.into_iter().map(|(name, _)| name).collect()
}

#[derive(Debug, Default)]
pub(crate) struct TestWindow {
    pub(super) calls: Calls,
    /// What the calls with arguments were given, as `Debug` prints it.
    pub(super) given: Arc<Mutex<Vec<String>>>,
    /// It grabs the pointer when asked, and counts it.
    pub(super) grabs: Option<Arc<Mutex<Grabs>>>,
    pub(super) kind: WindowType,
    /// Its handle is a Wayland surface's, not a Windows window's.
    pub(super) wayland: bool,
    /// The size it granted last.
    pub(super) granted: Mutex<Option<PhysicalSize<u32>>>,
}

/// How often a [`TestWindow::that_grabs`] took the pointer and gave it back.
#[derive(Debug, Default)]
pub(crate) struct Grabs {
    pub(crate) locks: usize,
    pub(crate) unlocks: usize,
}

impl TestWindow {
    /// A window that can grab the pointer.
    pub(crate) fn that_grabs(grabs: Arc<Mutex<Grabs>>) -> Self {
        let mut window = Self::default();
        window.grabs = Some(grabs);
        window
    }

    fn asked(&self, name: &'static str) {
        self.calls
            .lock()
            .unwrap()
            .push((name, std::thread::current().id()));
    }

    fn given(&self, arguments: &dyn std::fmt::Debug) {
        self.given.lock().unwrap().push(format!("{arguments:?}"));
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        self.asked("drop");
    }
}

fn refused() -> Result<(), RequestError> {
    Err(NotSupportedError::new("the window refuses").into())
}

impl Window for TestWindow {
    fn window_type(&self) -> WindowType {
        self.asked("window_type");
        self.kind
    }
    fn positioner(&self) -> WindowPositioner {
        self.asked("positioner");
        WindowPositioner::default()
    }
    fn set_positioner(&self, positioner: WindowPositioner) {
        self.asked("set_positioner");
        self.given(&positioner);
    }
    fn id(&self) -> WindowId {
        self.asked("id");
        WindowId::from_raw(std::ptr::from_ref(self).addr())
    }
    fn scale_factor(&self) -> f64 {
        self.asked("scale_factor");
        2.0
    }
    fn request_redraw(&self) {
        self.asked("request_redraw");
    }
    fn pre_present_notify(&self) {
        self.asked("pre_present_notify");
    }
    fn reset_dead_keys(&self) {
        self.asked("reset_dead_keys");
    }
    fn surface_position(&self) -> PhysicalPosition<i32> {
        self.asked("surface_position");
        PhysicalPosition::new(3, 4)
    }
    fn outer_position(&self) -> Result<PhysicalPosition<i32>, RequestError> {
        self.asked("outer_position");
        Ok(PhysicalPosition::new(5, 6))
    }
    fn set_outer_position(&self, position: Position) {
        self.asked("set_outer_position");
        self.given(&position);
    }
    fn surface_size(&self) -> PhysicalSize<u32> {
        self.asked("surface_size");
        let granted = *self.granted.lock().unwrap();
        granted.unwrap_or(PhysicalSize::new(640, 480))
    }
    fn request_surface_size(&self, size: Size) -> Option<PhysicalSize<u32>> {
        self.asked("request_surface_size");
        self.given(&size);
        let size = PhysicalSize::new(700, 500);
        *self.granted.lock().unwrap() = Some(size);
        Some(size)
    }
    fn outer_size(&self) -> PhysicalSize<u32> {
        self.asked("outer_size");
        PhysicalSize::new(660, 520)
    }
    fn safe_area(&self) -> PhysicalInsets<u32> {
        self.asked("safe_area");
        PhysicalInsets::new(1, 2, 3, 4)
    }
    fn set_min_surface_size(&self, min_size: Option<Size>) {
        self.asked("set_min_surface_size");
        self.given(&min_size);
    }
    fn set_max_surface_size(&self, max_size: Option<Size>) {
        self.asked("set_max_surface_size");
        self.given(&max_size);
    }
    fn surface_resize_increments(&self) -> Option<PhysicalSize<u32>> {
        self.asked("surface_resize_increments");
        None
    }
    fn set_surface_resize_increments(&self, increments: Option<Size>) {
        self.asked("set_surface_resize_increments");
        self.given(&increments);
    }
    fn set_title(&self, title: &str) {
        self.asked("set_title");
        self.given(&title);
    }
    fn set_transparent(&self, transparent: bool) {
        self.asked("set_transparent");
        self.given(&transparent);
    }
    fn set_blur(&self, blur: bool) {
        self.asked("set_blur");
        self.given(&blur);
    }
    fn set_visible(&self, visible: bool) {
        self.asked("set_visible");
        self.given(&visible);
    }
    fn is_visible(&self) -> Option<bool> {
        self.asked("is_visible");
        Some(true)
    }
    fn set_resizable(&self, resizable: bool) {
        self.asked("set_resizable");
        self.given(&resizable);
    }
    fn is_resizable(&self) -> bool {
        self.asked("is_resizable");
        true
    }
    fn set_enabled_buttons(&self, buttons: WindowButtons) {
        self.asked("set_enabled_buttons");
        self.given(&buttons);
    }
    fn enabled_buttons(&self) -> WindowButtons {
        self.asked("enabled_buttons");
        WindowButtons::CLOSE
    }
    fn set_minimized(&self, minimized: bool) {
        self.asked("set_minimized");
        self.given(&minimized);
    }
    fn is_minimized(&self) -> Option<bool> {
        self.asked("is_minimized");
        Some(false)
    }
    fn set_maximized(&self, maximized: bool) {
        self.asked("set_maximized");
        self.given(&maximized);
    }
    fn is_maximized(&self) -> bool {
        self.asked("is_maximized");
        true
    }
    fn set_fullscreen(&self, fullscreen: Option<Fullscreen>) {
        self.asked("set_fullscreen");
        self.given(&fullscreen);
    }
    fn fullscreen(&self) -> Option<Fullscreen> {
        self.asked("fullscreen");
        None
    }
    fn set_decorations(&self, decorations: bool) {
        self.asked("set_decorations");
        self.given(&decorations);
    }
    fn is_decorated(&self) -> bool {
        self.asked("is_decorated");
        true
    }
    fn set_window_level(&self, level: WindowLevel) {
        self.asked("set_window_level");
        self.given(&level);
    }
    fn set_window_icon(&self, window_icon: Option<Icon>) {
        self.asked("set_window_icon");
        self.given(&window_icon);
    }
    fn request_ime_update(&self, request: ImeRequest) -> Result<(), ImeRequestError> {
        self.asked("request_ime_update");
        self.given(&request);
        Ok(())
    }
    fn ime_capabilities(&self) -> Option<ImeCapabilities> {
        self.asked("ime_capabilities");
        None
    }
    fn focus_window(&self) {
        self.asked("focus_window");
    }
    fn has_focus(&self) -> bool {
        self.asked("has_focus");
        true
    }
    fn request_user_attention(&self, request_type: Option<UserAttentionType>) {
        self.asked("request_user_attention");
        self.given(&request_type);
    }
    fn set_theme(&self, theme: Option<Theme>) {
        self.asked("set_theme");
        self.given(&theme);
    }
    fn theme(&self) -> Option<Theme> {
        self.asked("theme");
        Some(Theme::Dark)
    }
    fn set_content_protected(&self, protected: bool) {
        self.asked("set_content_protected");
        self.given(&protected);
    }
    fn title(&self) -> String {
        self.asked("title");
        "made".into()
    }
    fn set_cursor(&self, cursor: Cursor) {
        self.asked("set_cursor");
        self.given(&cursor);
    }
    fn set_cursor_position(&self, position: Position) -> Result<(), RequestError> {
        self.asked("set_cursor_position");
        self.given(&position);
        refused()
    }
    fn set_cursor_grab(&self, mode: CursorGrabMode) -> Result<(), RequestError> {
        self.asked("set_cursor_grab");
        self.given(&mode);
        let Some(grabs) = &self.grabs else {
            return refused();
        };
        let mut grabs = grabs.lock().unwrap();
        match mode {
            CursorGrabMode::None => grabs.unlocks += 1,
            _ => grabs.locks += 1,
        }
        Ok(())
    }
    fn set_cursor_visible(&self, visible: bool) {
        self.asked("set_cursor_visible");
        self.given(&visible);
    }
    fn drag_window(&self) -> Result<(), RequestError> {
        self.asked("drag_window");
        refused()
    }
    fn drag_resize_window(&self, direction: ResizeDirection) -> Result<(), RequestError> {
        self.asked("drag_resize_window");
        self.given(&direction);
        refused()
    }
    fn show_window_menu(&self, position: Position) {
        self.asked("show_window_menu");
        self.given(&position);
    }
    fn set_cursor_hittest(&self, hittest: bool) -> Result<(), RequestError> {
        self.asked("set_cursor_hittest");
        self.given(&hittest);
        refused()
    }
    fn current_monitor(&self) -> Option<MonitorHandle> {
        self.asked("current_monitor");
        None
    }
    fn available_monitors(&self) -> Box<dyn Iterator<Item = MonitorHandle>> {
        self.asked("available_monitors");
        Box::new(std::iter::empty())
    }
    fn primary_monitor(&self) -> Option<MonitorHandle> {
        self.asked("primary_monitor");
        None
    }
    fn rwh_06_display_handle(&self) -> &dyn rwh_06::HasDisplayHandle {
        self.asked("rwh_06_display_handle");
        self
    }
    fn rwh_06_window_handle(&self) -> &dyn rwh_06::HasWindowHandle {
        self.asked("rwh_06_window_handle");
        self
    }
}

impl rwh_06::HasDisplayHandle for TestWindow {
    fn display_handle(&self) -> Result<rwh_06::DisplayHandle<'_>, rwh_06::HandleError> {
        Err(rwh_06::HandleError::Unavailable)
    }
}

impl rwh_06::HasWindowHandle for TestWindow {
    fn window_handle(&self) -> Result<rwh_06::WindowHandle<'_>, rwh_06::HandleError> {
        // An HWND that is only a number here: what `win32_hwnd` reads.
        let hwnd = rwh_06::Win32WindowHandle::new(std::num::NonZeroIsize::new(77).unwrap());
        let surface = rwh_06::WaylandWindowHandle::new(std::ptr::NonNull::dangling());
        let raw = if self.wayland {
            surface.into()
        } else {
            hwnd.into()
        };
        // SAFETY: nothing in these tests uses it as a window.
        Ok(unsafe { rwh_06::WindowHandle::borrow_raw(raw) })
    }
}
