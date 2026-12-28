//! Layer windows of the GPU renderer refused on an interface thread (#3893).
//!
//! winit commits a layer surface by itself, on the event thread, whenever the
//! compositor configures it, and nothing can order that against the GPU
//! driver's own commits on another thread: with explicit sync, one landing in
//! the middle of a present is a protocol error. So an app with an interface
//! thread and the GPU renderer gets none. It gets no toplevel in its place
//! either: a wallpaper or panel would cover the desktop.
//!
//! The software renderer's commit carries a shared-memory buffer and no sync
//! points: winit's may come before, after or between its requests.

use rinch_core::element::WindowProps;
use winit::event_loop::ActiveEventLoop;

use super::{uses_layer_shell, window_roles_of};
use crate::shell::event_host::is_interface_thread;
use crate::shell::overlay_window::Backend;
use crate::shell::renderer::windows_want_gpu;
use crate::window::WindowRoles;

/// Why a window with `props` is not made on this thread, for its error; `None`
/// when it may be. Reads the compositor's own list, not what
/// [`crate::window::window_roles`] answers.
pub(crate) fn refusal(props: &WindowProps, event_loop: &dyn ActiveEventLoop) -> Option<String> {
    let refused = is_interface_thread()
        && windows_want_gpu()
        && uses_layer_shell(props, Backend::of(event_loop))
        && window_roles_of(event_loop).layer_shell;
    refused.then(|| {
        let instead = if props.wayland_layer.is_some() {
            ""
        } else {
            ", WindowProps::wayland_layer_shell Some(false) (an ordinary window, which can take \
             the keyboard)"
        };
        format!(
            "the window \"{}\" would be a Wayland layer surface, which an app with an interface \
             thread cannot have on the GPU renderer; use App::renderer(Renderer::Software) (not \
             with gpu_config or external_gpu), App::run{instead} or App::prefer_x11(true)",
            props.title
        )
    })
}

/// The window roles an app on this thread can have, of the ones the display
/// offers.
pub(crate) fn roles_to_publish(event_loop: &dyn ActiveEventLoop) -> WindowRoles {
    let mut roles = window_roles_of(event_loop);
    if is_interface_thread() && windows_want_gpu() {
        roles.layer_shell = false;
    }
    roles
}
