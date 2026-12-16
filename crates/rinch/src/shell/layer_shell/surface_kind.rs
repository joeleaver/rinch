//! Each window's published surface kind and roles, and stale output ids.

use super::*;

/// Each window's surface kind, published for
/// [`current_window_surface_kind`](crate::windows::current_window_surface_kind),
/// by window (`WindowOf`, #2416). Kept while the window is hidden; a window
/// has none until it first exists.
static SURFACE_KIND: std::sync::Mutex<Vec<(WindowOf, WindowSurfaceKind)>> =
    std::sync::Mutex::new(Vec::new());

pub(crate) fn publish_surface_kind(of: WindowOf, kind: WindowSurfaceKind) {
    let mut kinds = SURFACE_KIND.lock().unwrap_or_else(|p| p.into_inner());
    match kinds.iter_mut().find(|(w, _)| *w == of) {
        Some((_, old)) => *old = kind,
        None => kinds.push((of, kind)),
    }
}

/// Window `of`'s surface kind.
pub(crate) fn published_surface_kind_of(of: WindowOf) -> Option<WindowSurfaceKind> {
    SURFACE_KIND
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .find(|(w, _)| *w == of)
        .map(|(_, k)| *k)
}

/// The current window's surface kind (`window_geometry::current_window`).
pub(crate) fn published_surface_kind() -> Option<WindowSurfaceKind> {
    published_surface_kind_of(crate::shell::window_geometry::current_window(|of| {
        published_surface_kind_of(of).is_some()
    }))
}

/// Forget window `of`'s surface kind: the window is gone.
pub(crate) fn forget_surface_kind(of: WindowOf) {
    SURFACE_KIND
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .retain(|(w, _)| *w != of);
}

/// The output id a window with `props` is to be placed by on `backend`, when
/// no output in `connected` (each `MonitorHandle::native_id`) has it: the
/// output went away between the app reading `outputs()` and the surface
/// being made (#2658). An id only ever comes from `outputs()`, so an unknown
/// one is always such a stale one, and the shell then makes no surface: the
/// compositor's choice would put a second wallpaper or panel on an output
/// that already has its own. `None` for a window not placed by id, on any
/// backend but Wayland (where the id places nothing), and for an id that is
/// connected. A name is not checked: an unknown name stays the compositor's
/// choice.
pub(crate) fn stale_output_id(
    props: &WindowProps,
    backend: Backend,
    connected: &[u64],
) -> Option<rinch_core::element::OutputId> {
    if !uses_layer_shell(props, backend) {
        return None;
    }
    let id = props.wayland_layer.as_ref()?.output_id?;
    (!connected.contains(&id.raw())).then_some(id)
}

/// Which window roles the display offers (`crate::window_roles`, #2659): on
/// Wayland from the registry's globals (the winit fork's
/// `ActiveEventLoopExtWayland::wayland_globals`); nothing beyond an ordinary
/// window anywhere else.
pub(crate) fn window_roles_of(
    event_loop: &dyn winit::event_loop::ActiveEventLoop,
) -> crate::window::WindowRoles {
    #[cfg(freedesktop)]
    if Backend::of(event_loop) == Backend::Wayland {
        use winit::platform::wayland::ActiveEventLoopExtWayland;
        let globals = event_loop.wayland_globals();
        return crate::window::WindowRoles::of_wayland_interfaces(
            globals.iter().map(|g| g.interface.as_str()),
        );
    }
    let _ = event_loop;
    crate::window_roles::WindowRoles::NONE
}

/// The surface kind `window` got.
pub(crate) fn surface_kind_of(window: &dyn winit::window::Window) -> WindowSurfaceKind {
    #[cfg(freedesktop)]
    {
        use winit::platform::wayland::{WaylandSurfaceRole, WindowExtWayland};
        if window.wayland_surface_role() == Some(WaylandSurfaceRole::LayerShell) {
            return WindowSurfaceKind::LayerShell;
        }
    }
    let _ = window;
    WindowSurfaceKind::Toplevel
}
