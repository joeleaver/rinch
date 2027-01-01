//! Every cast of a winit object to a platform's own interface, and every use
//! of a raw handle.
//!
//! winit's `…Ext…` traits work by casting `&dyn Window` or `&dyn
//! ActiveEventLoop` to the backend's own type, and a raw handle may only be
//! used while the real window lives, on its own thread on some systems. Both
//! fail on the interface thread's stand-ins. So each function here takes the
//! object the caller has, real or stand-in, and either answers from the
//! stand-in's facts or runs on the event thread with the real one.
//!
//! The one exception outside is `softbuffer`, which takes the window itself
//! as its handle (`softbuffer_renderer`): it draws only where the real window
//! is, and is given raw handles taken on the event thread otherwise (#3893).

use peniko::kurbo::Rect;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::error::{CreateWindowError, EventLoopError, RequestError};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::monitor::MonitorHandle;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowAttributes, WindowPositioner};

use super::ask_window;
use super::facts::HostMonitor;
#[cfg(freedesktop)]
use super::on_window;
use super::{HostLoop, HostWindow, resize_window};
use crate::shell::activation::ActivationPolicy;
use crate::shell::layer_shell::{LayerTurn, WindowSurfaceKind};
use crate::shell::overlay_window::Backend;

#[cfg(freedesktop)]
pub(crate) mod x11;

#[cfg(any(target_os = "macos", test))]
mod late_drag;
#[cfg(target_os = "macos")]
pub(crate) mod macos;

#[cfg(target_os = "ios")]
pub(crate) mod ios;
#[cfg(any(target_os = "ios", test))]
mod keyboard_cover;

#[cfg(target_os = "windows")]
pub(crate) mod win32;

// ── The event loop ──────────────────────────────────────────────────────────

/// The windowing system `event_loop` runs on.
pub(crate) fn backend_of(event_loop: &dyn ActiveEventLoop) -> Backend {
    if let Some(stand_in) = event_loop.cast_ref::<HostLoop>() {
        return stand_in.backend();
    }
    #[cfg(target_os = "windows")]
    {
        Backend::Windows
    }
    #[cfg(target_os = "macos")]
    {
        Backend::MacOs
    }
    #[cfg(freedesktop)]
    {
        use winit::platform::wayland::ActiveEventLoopExtWayland;
        if event_loop.is_wayland() {
            Backend::Wayland
        } else {
            Backend::X11
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", freedesktop)))]
    {
        Backend::Other
    }
}

/// The interfaces the Wayland compositor's registry offers; none on any other
/// backend.
pub(crate) fn wayland_interfaces(event_loop: &dyn ActiveEventLoop) -> Vec<String> {
    if let Some(stand_in) = event_loop.cast_ref::<HostLoop>() {
        return stand_in.wayland_interfaces();
    }
    #[cfg(freedesktop)]
    if backend_of(event_loop) == Backend::Wayland {
        use winit::platform::wayland::ActiveEventLoopExtWayland;
        return event_loop
            .wayland_globals()
            .into_iter()
            .map(|g| g.interface)
            .collect();
    }
    Vec::new()
}

/// Make a window on `parent`, a popup's or a child's, which must outlive it:
/// the shell closes every popup above a window before that window goes.
pub(crate) fn create_child_window(
    event_loop: &dyn ActiveEventLoop,
    parent: &dyn Window,
    attrs: WindowAttributes,
) -> Result<Box<dyn Window>, CreateWindowError> {
    if let Some(stand_in) = event_loop.cast_ref::<HostLoop>() {
        return stand_in.create(Some(parent.id()), attrs);
    }
    let raw = parent
        .rwh_06_window_handle()
        .window_handle()
        .map_err(|e| CreateWindowError::Os(winit::error::OsError::new(line!(), file!(), e)))?
        .as_raw();
    // SAFETY: a live window's handle, and the parent outlives the child (see
    // above).
    let attrs = unsafe { attrs.with_parent_window(Some(raw)) };
    event_loop.create_window(attrs)
}

/// The X11 event loop, whatever winit would pick.
#[cfg(freedesktop)]
pub(crate) fn new_x11_event_loop() -> Result<EventLoop, EventLoopError> {
    use winit::platform::x11::EventLoopBuilderExtX11;
    EventLoop::builder().with_x11().build()
}

/// Start dragging `window`, the real one, for an interface that asked from its
/// own thread: later than the press it answers.
pub(super) fn drag_window_late(window: &dyn Window) -> Result<(), RequestError> {
    #[cfg(target_os = "macos")]
    return macos::drag_window(window);
    #[cfg(not(target_os = "macos"))]
    window.drag_window()
}

/// `window`'s raw handles, taken on the event thread for a library that
/// draws on it from the interface's.
#[derive(Clone, Copy)]
pub(crate) struct RawHandles {
    display: winit::raw_window_handle::RawDisplayHandle,
    window: RawWindowHandle,
}

impl RawHandles {
    /// # Safety
    ///
    /// Whoever draws with them must be done before the window is dropped.
    pub(crate) unsafe fn take(window: &dyn Window) -> Result<Self, String> {
        struct Sent(RawHandles);
        // SAFETY: numbers and pointers; where another thread may use them
        // is the caller's promise. An X11 or Wayland window and an `HWND`
        // may be drawn on from any; an `NSView` is the event thread's, where
        // `softbuffer_hosted` draws on it.
        unsafe impl Send for Sent {}
        ask_window(window, |window| {
            use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
            Ok(Sent(Self {
                display: window.display_handle().map_err(|e| e.to_string())?.as_raw(),
                window: window.window_handle().map_err(|e| e.to_string())?.as_raw(),
            }))
        })
        .unwrap_or_else(|gone| Err(gone.to_string()))
        .map(|sent| sent.0)
    }
}

impl winit::raw_window_handle::HasDisplayHandle for RawHandles {
    fn display_handle(
        &self,
    ) -> Result<winit::raw_window_handle::DisplayHandle<'_>, winit::raw_window_handle::HandleError>
    {
        // SAFETY: `take`'s contract.
        Ok(unsafe { winit::raw_window_handle::DisplayHandle::borrow_raw(self.display) })
    }
}

impl winit::raw_window_handle::HasWindowHandle for RawHandles {
    fn window_handle(
        &self,
    ) -> Result<winit::raw_window_handle::WindowHandle<'_>, winit::raw_window_handle::HandleError>
    {
        // SAFETY: `take`'s contract.
        Ok(unsafe { winit::raw_window_handle::WindowHandle::borrow_raw(self.window) })
    }
}

/// The platform's own event loop, with macOS's activation `policy` when the
/// app asked for one (elsewhere it is not read).
pub(crate) fn new_event_loop(
    policy: Option<ActivationPolicy>,
) -> Result<EventLoop, EventLoopError> {
    #[allow(unused_mut)]
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "macos")]
    if let Some(policy) = policy {
        use winit::platform::macos::{ActivationPolicy as Mac, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(match policy {
            ActivationPolicy::Regular => Mac::Regular,
            ActivationPolicy::Accessory => Mac::Accessory,
            ActivationPolicy::Prohibited => Mac::Prohibited,
        });
    }
    let _ = policy;
    builder.build()
}

/// Wayland: `xdg_output`'s logical position and size (the winit fork's
/// `MonitorHandleExtWayland`). `None` elsewhere, and on a compositor with no
/// `zxdg_output_manager_v1`.
pub(crate) fn monitor_logical_rect(
    monitor: &MonitorHandle,
) -> Option<(LogicalPosition<i32>, LogicalSize<i32>)> {
    if let Some(snapshot) = monitor.cast_ref::<HostMonitor>() {
        return snapshot.logical;
    }
    #[cfg(freedesktop)]
    {
        use winit::platform::wayland::MonitorHandleExtWayland;
        Some((monitor.logical_position()?, monitor.logical_size()?))
    }
    #[cfg(not(freedesktop))]
    None
}

// ── What a window is ────────────────────────────────────────────────────────

/// Which windowing system a window belongs to, by its raw handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowSystem {
    X11,
    Wayland,
    Win32,
    AppKit,
    /// Another one, or a window with no handle to ask.
    Other,
}

pub(crate) fn window_system_of(window: &dyn Window) -> WindowSystem {
    if let Some(stand_in) = window.cast_ref::<HostWindow>() {
        return stand_in.system();
    }
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => WindowSystem::X11,
        Ok(RawWindowHandle::Wayland(_)) => WindowSystem::Wayland,
        Ok(RawWindowHandle::Win32(_)) => WindowSystem::Win32,
        Ok(RawWindowHandle::AppKit(_)) => WindowSystem::AppKit,
        _ => WindowSystem::Other,
    }
}

/// The surface kind `window` got.
pub(crate) fn surface_kind_of(window: &dyn Window) -> WindowSurfaceKind {
    if let Some(stand_in) = window.cast_ref::<HostWindow>() {
        return stand_in.surface_kind();
    }
    #[cfg(freedesktop)]
    {
        use winit::platform::wayland::{WaylandSurfaceRole, WindowExtWayland};
        if window.wayland_surface_role() == Some(WaylandSurfaceRole::LayerShell) {
            return WindowSurfaceKind::LayerShell;
        }
    }
    WindowSurfaceKind::Toplevel
}

/// `window`'s HWND, as the number any thread may hold; `None` off Windows.
pub(crate) fn win32_hwnd(window: &dyn Window) -> Option<isize> {
    if let Some(stand_in) = window.cast_ref::<HostWindow>() {
        return stand_in.hwnd();
    }
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// The window's outer (frame) top-left, in desktop pixels: where a window
/// created `with_position` at it would be placed (issue #1546).
///
/// On X11 rinch reads it itself: winit's `outer_position` subtracts frame
/// extents it cached when the window was created, before the window manager
/// wrote `_NET_FRAME_EXTENTS`, so under KWin it answered the client's own
/// top-left and every hide/show moved the window down by its title bar
/// (measured on a private headless KWin + Xwayland). A window manager that
/// publishes no `_NET_FRAME_EXTENTS` (none at all, or a twm-class one) gets
/// winit's answer, which walks the parent windows. Elsewhere winit's answer;
/// `None` where there is none (Wayland).
pub(crate) fn outer_position(window: &dyn Window) -> Option<PhysicalPosition<i32>> {
    if let Some(stand_in) = window.cast_ref::<HostWindow>() {
        return stand_in.frame_position();
    }
    #[cfg(freedesktop)]
    match x11::frame_origin(window) {
        Ok(Some((x, y))) => return Some(PhysicalPosition::new(x, y)),
        Ok(None) => {} // not an X11 window, or no frame extents published
        Err(e) => tracing::debug!("Could not read the X11 frame position: {e}"),
    }
    window.outer_position().ok()
}

// ── What is asked of a window ───────────────────────────────────────────────

/// `overlay_window::set_input_region`, with the rectangles in both units
/// already: `physical` px for X11, `logical` ones of the display for Wayland.
///
/// A stand-in does not wait for the answer, which the caller needs only to know
/// whether presses outside the region still arrive; the window's system says
/// that. With `commit: false` on Wayland it does wait until the region is
/// staged: the caller's present follows, and would otherwise go first and leave
/// the region to a later commit (#2741).
pub(crate) fn set_input_region(
    window: &dyn Window,
    physical: Option<Vec<PixelRect>>,
    logical: Option<Vec<PixelRect>>,
    commit: bool,
) -> bool {
    if let Some(stand_in) = window.cast_ref::<HostWindow>() {
        let taken = match stand_in.system() {
            WindowSystem::X11 | WindowSystem::Wayland => true,
            _ => physical.as_ref().is_none_or(Vec::is_empty),
        };
        let staged = !commit && stand_in.system() == WindowSystem::Wayland;
        let set = move |w: &dyn Window| {
            set_input_region_here(w, physical.as_deref(), logical.as_deref(), commit);
        };
        if staged {
            // An error is a window or a loop that is gone.
            let _ = ask_window(window, set);
        } else {
            stand_in.post(set);
        }
        return taken;
    }
    set_input_region_here(window, physical.as_deref(), logical.as_deref(), commit)
}

/// x, y, width, height.
pub(crate) type PixelRect = (i32, i32, i32, i32);

fn set_input_region_here(
    window: &dyn Window,
    physical: Option<&[PixelRect]>,
    logical: Option<&[PixelRect]>,
    commit: bool,
) -> bool {
    #[cfg(freedesktop)]
    {
        match x11::set_input_shape(window, physical) {
            Ok(true) => return true,
            Ok(false) => {} // not an X11 window
            Err(e) => {
                tracing::warn!("Could not set the X11 input shape: {e}");
                return false;
            }
        }
        use winit::platform::wayland::WindowExtWayland;
        match window.set_input_region(logical, commit) {
            Ok(()) => return true,
            Err(winit::error::RequestError::NotSupported(_)) => {} // not Wayland
            Err(e) => {
                tracing::warn!("Could not set the Wayland input region: {e}");
                return false;
            }
        }
    }
    let _ = (logical, commit);
    let hittest = physical.is_none_or(|r| !r.is_empty());
    if let Err(e) = window.set_cursor_hittest(hittest) {
        if !hittest {
            tracing::warn!("Click-through is not supported here: {e}");
        }
        return false;
    }
    physical.is_none_or(<[PixelRect]>::is_empty)
}

/// Send a layer surface's turn ([`LayerTurn`]) in its one request. Answers
/// what `request_surface_size` answers: the new physical size when the size
/// was applied at once (winit sends no `SurfaceResized` for it), `None` when
/// there was none to apply, or it is held behind a request in flight (its
/// `SurfaceResized` comes then).
pub(crate) fn send_layer_turn(turn: LayerTurn, window: &dyn Window) -> Option<PhysicalSize<u32>> {
    if turn == LayerTurn::Nothing {
        return None;
    }
    resize_window(window, move |window| match turn {
        LayerTurn::Nothing => None,
        LayerTurn::Size(size) => window.request_surface_size(size),
        #[cfg(freedesktop)]
        LayerTurn::Changes(sets, size) => {
            use winit::platform::wayland::WindowExtWayland;
            window.set_layer_shell_changes_and_size(
                crate::shell::layer_shell::winit_changes(&sets),
                size,
            )
        }
        // No layer shell: only the size means anything.
        #[cfg(not(freedesktop))]
        LayerTurn::Changes(_, size) => size.and_then(|size| window.request_surface_size(size)),
    })
}

/// Anchor a layer surface top-left at `position` (logical, on its output),
/// confirmed by a `WindowEvent::Moved`.
#[cfg(freedesktop)]
pub(crate) fn place_layer(window: &dyn Window, position: (f64, f64)) {
    on_window(window, move |window| {
        use winit::platform::wayland::{LayerShellAnchor, WindowExtWayland};
        window.set_layer_shell_anchor(LayerShellAnchor::TOP_LEFT);
        window.set_layer_shell_margins(crate::shell::layer_shell::margins(position));
    });
}

/// Set a layer surface's keyboard interactivity.
#[cfg(freedesktop)]
pub(crate) fn set_layer_keyboard(
    window: &dyn Window,
    keyboard: rinch_core::element::LayerKeyboard,
) {
    on_window(window, move |window| {
        use winit::platform::wayland::WindowExtWayland;
        window.set_layer_shell_keyboard_interactivity(crate::shell::layer_shell::winit_keyboard(
            keyboard,
        ));
    });
}

/// Re-place the popup `window` with `positioner`. Answers whether it was
/// asked; a stand-in, which cannot wait at each layout of the anchor, answers
/// by its windowing system.
pub(crate) fn reposition_popup(window: &dyn Window, positioner: WindowPositioner) -> bool {
    #[cfg(freedesktop)]
    {
        if let Some(stand_in) = window.cast_ref::<HostWindow>() {
            stand_in.reposition(positioner, move |w| {
                reposition_here(w, positioner);
            });
            return stand_in.system() == WindowSystem::Wayland;
        }
        reposition_here(window, positioner)
    }
    #[cfg(not(freedesktop))]
    {
        let _ = (window, positioner);
        false
    }
}

#[cfg(freedesktop)]
fn reposition_here(window: &dyn Window, positioner: WindowPositioner) -> bool {
    use winit::platform::wayland::WindowExtWayland;
    match window.request_popup_reposition(Some(positioner), None) {
        Ok(_) => true,
        Err(e) => {
            tracing::debug!("a popup could not be placed again: {e}");
            false
        }
    }
}

/// Activate `window` with an xdg-activation `token` (the winit fork's
/// `WindowExtWayland::activate_with_token`). False when it could not be
/// sent: not a Wayland window, or a compositor without `xdg_activation_v1`.
/// A round trip: the caller asks for attention instead when it fails.
pub(crate) fn activate_with_token(window: &dyn Window, token: &str) -> bool {
    #[cfg(freedesktop)]
    {
        let token = winit::window::ActivationToken::from_raw(token.to_string());
        ask_window(window, move |window| {
            use winit::platform::wayland::WindowExtWayland;
            match window.activate_with_token(token) {
                Ok(()) => true,
                Err(e) => {
                    tracing::debug!("Could not activate the window with a token: {e}");
                    false
                }
            }
        })
        .unwrap_or(false)
    }
    #[cfg(not(freedesktop))]
    {
        let _ = (window, token);
        false
    }
}

/// Ask winit for an xdg-activation token (Linux and the BSDs; winit's
/// startup-notify extension exists only there). A round trip for the serial
/// the answer will name.
#[cfg(freedesktop)]
pub(crate) fn request_activation_token(
    window: &dyn Window,
) -> Result<winit::event_loop::AsyncRequestSerial, String> {
    ask_window(window, |window| {
        use winit::platform::startup_notify::WindowExtStartupNotify;
        window.request_activation_token().map_err(|e| e.to_string())
    })
    .unwrap_or_else(|gone| Err(gone.to_string()))
}

/// A GPU surface on `window`, made from `instance`.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn gpu_surface(
    instance: &wgpu::Instance,
    window: &dyn Window,
) -> Result<wgpu::Surface<'static>, String> {
    // An instance is a counted handle.
    let instance = instance.clone();
    ask_window(window, move |window| {
        use winit::raw_window_handle::HasDisplayHandle;
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(
                window
                    .display_handle()
                    .map_err(|e| format!("no display handle for a GPU surface: {e}"))?
                    .as_raw(),
            ),
            raw_window_handle: window
                .window_handle()
                .map_err(|e| format!("no window handle for a GPU surface: {e}"))?
                .as_raw(),
        };
        // SAFETY: The window outlives the surface — the renderer that holds its
        // presenter is dropped first, and a hide drops the surface before
        // the window it was made on (`WindowPresenter::detach`).
        unsafe { instance.create_surface_unsafe(target) }
            .map_err(|e| format!("Failed to create surface: {e}"))
    })
    .unwrap_or_else(|gone| Err(gone.to_string()))
}

/// A Wayland window's display and surface, for the presenter thread's own
/// queue on the connection (#3894): see [`super::super::presenter`].
#[cfg(all(freedesktop, feature = "gpu-renderer"))]
#[derive(Clone, Copy)]
pub(crate) struct WaylandSurface {
    pub(crate) display: std::ptr::NonNull<std::ffi::c_void>,
    pub(crate) surface: std::ptr::NonNull<std::ffi::c_void>,
}

// SAFETY: Two pointers to objects of libwayland, which locks its connection:
// any thread may use them while the window lives.
#[cfg(all(freedesktop, feature = "gpu-renderer"))]
unsafe impl Send for WaylandSurface {}

/// `window`'s [`WaylandSurface`]; `None` for an X11 one.
#[cfg(all(freedesktop, feature = "gpu-renderer"))]
pub(crate) fn wayland_surface(window: &dyn Window) -> Option<WaylandSurface> {
    ask_window(window, |window| {
        use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
        let display = window.display_handle().ok()?.as_raw();
        let surface = window.window_handle().ok()?.as_raw();
        match (display, surface) {
            (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(s)) => Some(WaylandSurface {
                display: d.display,
                surface: s.surface,
            }),
            _ => None,
        }
    })
    .ok()
    .flatten()
}

/// `rects` in the two units [`set_input_region`] takes, at the window's
/// `scale` and the thread's zoom (which the event thread's is not).
pub(crate) fn region_px(
    rects: Option<&[Rect]>,
    scale: f64,
) -> (Option<Vec<PixelRect>>, Option<Vec<PixelRect>>) {
    let at = |scale| rects.map(|r| crate::app::input_region::to_pixels(r, scale));
    (at(scale), at(crate::zoom::current()))
}
