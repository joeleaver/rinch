//! Running the surfaces' render callbacks, and how often (#1768).

use super::*;

/// Invoke render callbacks on all registered surfaces that have one set.
///
/// Called once per frame by the desktop window (before it collects frames),
/// which draws GPU frames in its scene. On web, each surface with a callback
/// drives its own `requestAnimationFrame` loop instead.
pub fn invoke_render_callbacks() {
    invoke_render_callbacks_where(|_| true, true);
}

/// [`invoke_render_callbacks`] for the surfaces `ids` only — one embedded
/// context's own, so a context sharing the thread does not run another's
/// callbacks from its `scene()` (issue #331). An embedded context's host
/// renders the scene with its own renderer, so no GPU frame is drawn there:
/// the CPU render callback runs instead (#1768).
pub fn invoke_render_callbacks_for(ids: &[usize]) {
    if !ids.is_empty() {
        invoke_render_callbacks_where(|id| ids.contains(&id), false);
    }
}

/// [`invoke_render_callbacks`] for one desktop window's surfaces `ids` (its
/// paint's [`RinchApp::window_surface_ids`](crate::app::RinchApp::window_surface_ids),
/// #2416): a GPU window draws their GPU frames in its scene; another window's
/// surfaces are its own paint's.
#[cfg(feature = "windowing")]
pub(crate) fn invoke_window_render_callbacks(ids: &[usize]) {
    if !ids.is_empty() {
        invoke_render_callbacks_where(|id| ids.contains(&id), true);
    }
}

fn invoke_render_callbacks_where(wanted: impl Fn(usize) -> bool, gpu_images: bool) {
    // Set guard so submit_frame() inside callbacks won't call request_repaint()
    // — we're already inside a paint cycle.
    #[cfg(feature = "windowing")]
    IN_RENDER_CALLBACK.with(|f| f.set(true));

    // The first surface that wants the next frame: its window is the one
    // painting, and the one to paint again.
    let mut next_frame: Option<usize> = None;
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        // Every GPU frame of the paint shares Vello's image atlas: one scale
        // for all of them keeps the total inside it (#1768).
        #[cfg(feature = "gpu-renderer")]
        let atlas_scale =
            gpu_atlas_scale(reg.iter().filter(|s| wanted(s.id)).filter_map(
                |s| match surface_route(s, gpu_images) {
                    SurfaceRoute::GpuImage(gpu) => Some(gpu_target_size(
                        *s.layout_size.lock().unwrap(),
                        gpu.device.limits().max_texture_dimension_2d,
                    )),
                    SurfaceRoute::Pixels => None,
                },
            ));
        for surface in reg.iter() {
            if !wanted(surface.id) {
                continue;
            }
            let route = surface_route(surface, gpu_images);
            if matches!(route, SurfaceRoute::Pixels) && surface.render_callback.borrow().is_none() {
                continue;
            }
            let (w, h) = *surface.layout_size.lock().unwrap();
            if w == 0 || h == 0 {
                continue; // not yet measured; a request waits for the size
            }
            // A GPU surface's unset pacing is on demand (#1768 review): it
            // draws when its target size changes and when asked, so a paint
            // for something else (a caret blink) neither runs it nor damages
            // its box. A CPU surface keeps its original pacing, under which
            // the callback runs and damages only by submitting a frame.
            let continuous = match route {
                #[cfg(feature = "gpu-renderer")]
                SurfaceRoute::GpuImage(_) => Some(surface.continuous.get().unwrap_or(false)),
                SurfaceRoute::Pixels => surface.continuous.get(),
            };
            let requested = surface.frame_requested.replace(false);
            match route {
                #[cfg(feature = "gpu-renderer")]
                SurfaceRoute::GpuImage(gpu) => {
                    let (tw, th) =
                        gpu_target_size((w, h), gpu.device.limits().max_texture_dimension_2d);
                    let scaled = |v: u32| ((v as f64 * atlas_scale).floor() as u32).max(1);
                    let target = (scaled(tw), scaled(th));
                    // A target of another size — a new layout size, or the
                    // atlas share moving either way — is a resize: the frame
                    // is drawn again at the new size, idle or not, so the
                    // share holds for every surface in the atlas and a surface
                    // shrunk under pressure is sharp again once there is room.
                    // A target made on a replaced device (#1788; the surface
                    // may have been unmounted while it was replaced) is no
                    // target: the frame is drawn again on a new one.
                    let resized = surface.gpu_target.borrow().as_ref().is_none_or(|t| {
                        (t.texture.width(), t.texture.height()) != target
                            || t.generation != gpu.generation()
                    });
                    if !resized && !draws_this_frame(continuous, requested) {
                        continue;
                    }
                    draw_gpu_frame(surface, &gpu, target.0, target.1);
                }
                SurfaceRoute::Pixels => {
                    if !draws_this_frame(continuous, requested) {
                        continue;
                    }
                    let mut cb = surface.render_callback.borrow_mut();
                    if let Some(ref mut callback) = *cb {
                        let writer = SurfaceWriter {
                            buffer: surface.buffer.clone(),
                            needs_redraw: surface.needs_redraw.clone(),
                            surface_id: surface.id,
                            home: surface.home,
                            shared: surface.shared.clone(),
                        };
                        callback(&writer, w, h);
                    }
                }
            }
            if next_frame.is_none() && wants_next_frame(continuous, surface.frame_requested.get()) {
                next_frame = Some(surface.id);
            }
        }
    });

    #[cfg(feature = "windowing")]
    IN_RENDER_CALLBACK.with(|f| f.set(false));
    // Asked for after the guard is down: a continuous surface, or a callback
    // that called `request_frame`, gets the window's next paint (#1768).
    #[cfg(feature = "windowing")]
    if let Some(asker) = next_frame {
        request_repaint(asker, rinch_core::HostThread::current());
    }
    #[cfg(not(feature = "windowing"))]
    let _ = next_frame;
}
