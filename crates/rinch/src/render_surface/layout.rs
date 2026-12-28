//! Surface layout sizes and positions, as the runtime reports them.

use super::*;

/// Update a surface's layout size and, if it changed, fire its resize callback.
///
/// Central point so both the by-id (web `ResizeObserver`) and by-name (desktop
/// compositor) update paths deliver the same push resize notification.
fn set_and_notify_size(surface: &RenderSurfaceHandle, width: u32, height: u32) {
    let changed = {
        let mut sz = surface.layout_size.lock().unwrap();
        if *sz != (width, height) {
            *sz = (width, height);
            true
        } else {
            false
        }
    };
    if changed {
        #[cfg(all(surface_worker, feature = "gpu-renderer"))]
        surface.texture_slot.tell_watcher();
        if let Some(cb) = surface.resize_callback.borrow_mut().as_mut() {
            cb(width, height);
        }
        if width > 0 && height > 0 {
            // An on-demand surface draws once at each new size (#1768).
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            if surface.continuous.get() == Some(false) {
                surface.frame_requested.set(true);
            }
            // The web's loop stops while the surface has no size; a size
            // starts it again (a no-op while it runs).
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            {
                if surface.draws_on_demand() {
                    surface.frame_requested.set(true);
                }
                if surface.frame_callbacks() == Some(true) {
                    start_raf_loop(surface.id, surface.raf_running.clone());
                }
            }
        }
    }
}

/// Update the layout size for a render surface by ID.
pub fn update_layout_size_by_id(surface_id: usize, width: u32, height: u32) {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        if let Some(surface) = reg.iter().find(|s| s.id == surface_id) {
            set_and_notify_size(surface, width, height);
        }
    });
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    crate::raw_input::web::sync();
}

/// Update a surface's painted box by ID: its top-left in logical window pixels
/// and its size in physical pixels, as [`RenderSurfaceHandle::layout_rect`]
/// reports them. What the desktop paint and an embedded context's scene call
/// for every `RenderSurface` (#1768).
pub fn update_layout_rect_by_id(surface_id: usize, x: f32, y: f32, width: u32, height: u32) {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        if let Some(surface) = reg.iter().find(|s| s.id == surface_id) {
            *surface.layout_position.lock().unwrap() = (x, y);
            set_and_notify_size(surface, width, height);
        }
    });
}

/// Zero the layout size of the inline surfaces (`RenderSurface` components)
/// in `gone` — the ones that left a window's document since its last paint —
/// without calling their resize callback (#1768). A surface whose component is
/// still alive but whose node left the document (a captured handle hidden by
/// an `if`) kept its last size, so its render callback went on running for
/// nothing, and a continuous one asked for a paint every frame. Its size comes
/// back, with a resize callback, when it is shown again. Only what left *this*
/// window (#2416): another window's surfaces are not this paint's to forget.
#[cfg(any(feature = "windowing", feature = "embed"))]
pub fn forget_inline_surface_sizes(gone: &[usize]) {
    SURFACE_REGISTRY.with(|reg| {
        for surface in reg.borrow().iter() {
            if is_inline_surface(surface) && gone.contains(&surface.id) {
                *surface.layout_size.lock().unwrap() = (0, 0);
            }
        }
    });
}

/// Update the layout size for a render surface by viewport name.
///
/// Called by the compositor each frame after resolving layout. The size is in
/// physical pixels (logical × scale_factor).
pub fn update_layout_size(viewport_name: &str, width: u32, height: u32) {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        for surface in reg.iter() {
            if surface.viewport_name == viewport_name {
                set_and_notify_size(surface, width, height);
                return;
            }
        }
    });
}

/// Update the layout position for a render surface by viewport name.
///
/// Called by the compositor each frame. Position is in logical pixels
/// relative to the window.
pub fn update_layout_position(viewport_name: &str, x: f32, y: f32) {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        for surface in reg.iter() {
            if surface.viewport_name == viewport_name {
                *surface.layout_position.lock().unwrap() = (x, y);
                return;
            }
        }
    });
}
