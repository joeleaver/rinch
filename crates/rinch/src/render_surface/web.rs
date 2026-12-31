//! The browser canvas path: the frame loop, canvas renewal and blitting.

use super::*;

// ── Web-specific support ─────────────────────────────────────────────────────

/// Owns the canvas event listeners and `ResizeObserver` for a mounted web
/// surface so they can be torn down cleanly on unmount.
///
/// The `Closure`s are kept alive here (not `forget()`-leaked) — dropping this
/// struct after removing the listeners frees them and their captures.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) struct WebSurfaceCleanup {
    canvas: web_sys::HtmlCanvasElement,
    observer: web_sys::ResizeObserver,
    #[allow(clippy::type_complexity)]
    pointer_listeners: Vec<(
        &'static str,
        wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    )>,
    wheel_listener: (
        &'static str,
        wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    ),
    // Kept alive so the observer's callback stays valid until we disconnect it.
    _resize_closure:
        wasm_bindgen::closure::Closure<dyn FnMut(js_sys::Array, wasm_bindgen::JsValue)>,
    /// The presses this canvas holds, for a renewal to end (#2813).
    held: HeldPresses,
}

/// A pointer pressed on a surface's canvas and not yet released (web). The
/// browser sends one `pointerdown` and one `pointerup` per pointer, however
/// many of its buttons go down in between.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(super) struct HeldPress {
    /// `PointerEvent.pointerId`.
    pub id: i32,
    pub pointer: SurfacePointer,
    /// The button the surface heard go down.
    pub button: SurfaceMouseButton,
    /// The last surface-local position delivered.
    pub at: (f32, f32),
}

/// The presses a surface's canvas holds: each is owed one release or cancel,
/// and a release with none here is another element's press (#3951). A canvas renewal
/// (`renew_canvas`) ends them: the old canvas's pointer capture and listeners
/// go with it, so their releases would never reach the surface (#2813).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(super) type HeldPresses = std::rc::Rc<RefCell<Vec<HeldPress>>>;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl WebSurfaceCleanup {
    /// Disconnect the observer and remove every canvas listener, then drop the
    /// closures (freeing their captures).
    fn teardown(self) {
        use wasm_bindgen::JsCast;
        self.observer.disconnect();
        let target: &web_sys::EventTarget = self.canvas.as_ref();
        for (ty, cb) in &self.pointer_listeners {
            let _ = target.remove_event_listener_with_callback(ty, cb.as_ref().unchecked_ref());
        }
        let _ = target.remove_event_listener_with_callback(
            self.wheel_listener.0,
            self.wheel_listener.1.as_ref().unchecked_ref(),
        );
    }
}

/// Tear down a web surface's listeners/observer and drop its canvas refs.
///
/// Called from the [`RenderSurface`] component's cleanup when the scope is
/// disposed. Idempotent — safe to call even if the canvas never initialized.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(super) fn teardown_web_surface(surface: &RenderSurfaceHandle) {
    if let Some(cleanup) = surface.web_cleanup.borrow_mut().take() {
        cleanup.teardown();
    }
    *surface.canvas.borrow_mut() = None;
    *surface.canvas_ctx.borrow_mut() = None;
    #[cfg(web_gpu)]
    {
        surface.web_gpu_canvas.borrow_mut().take();
        if gpu_surfaces().is_empty() {
            crate::web_gpu::surfaces_gone();
        }
    }
    #[cfg(all(surface_worker, web_gpu))]
    if let Some(taker) = canvas_taker(surface) {
        taker.unmounted();
    }
}

/// Takes a surface's canvas from the page, to draw into it from elsewhere (a
/// surface worker).
#[cfg(all(surface_worker, web_gpu))]
pub(crate) trait CanvasTaker {
    /// The surface has a new canvas in the page, of the last known size.
    fn mounted(&self, canvas: &web_sys::HtmlCanvasElement, size: (u32, u32));
    /// The canvas has another size in device pixels, or none (`display: none`).
    fn resized(&self, size: (u32, u32));
    /// The canvas is gone.
    fn unmounted(&self);
    /// Whether the canvas is not the page's to size and draw into.
    fn has_taken(&self) -> bool;
}

/// The surface's [`CanvasTaker`], if it has one.
#[cfg(all(surface_worker, web_gpu))]
pub(super) fn canvas_taker(surface: &RenderSurfaceHandle) -> Option<std::rc::Rc<dyn CanvasTaker>> {
    surface.canvas_taker.borrow().clone()
}

/// Start a `requestAnimationFrame` loop that invokes the render callback for
/// the given surface each frame. The loop self-terminates when the surface is
/// unregistered or its callback is removed.
///
/// `running` guards against two loops for the same surface: it's set here and
/// cleared when the loop stops, so `set_render_callback` and a remount can both
/// call this safely and only one loop exists at a time. After an unmount stops
/// the loop, a remount (via [`schedule_canvas_init`]) restarts it — otherwise a
/// render-callback surface would stay blank after a hide→show cycle.
/// A `requestAnimationFrame` callback that has to reference itself in order to
/// re-schedule, so it can only be built as a cell filled in after construction.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
type RafClosure = std::rc::Rc<RefCell<Option<wasm_bindgen::prelude::Closure<dyn FnMut()>>>>;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(super) fn start_raf_loop(surface_id: usize, running: std::rc::Rc<Cell<bool>>) {
    use std::rc::Rc;
    use wasm_bindgen::prelude::*;

    if running.get() {
        return; // a loop is already driving this surface
    }
    running.set(true);

    let closure: RafClosure = Rc::new(RefCell::new(None));
    let closure_clone = closure.clone();

    *closure.borrow_mut() = Some(Closure::wrap(Box::new(move || {
        let should_continue = SURFACE_REGISTRY.with(|reg| {
            let reg = reg.borrow();
            reg.iter()
                .find(|s| s.id == surface_id)
                // Unregistered: stop.
                .is_some_and(run_web_frame)
        });

        if should_continue {
            let window = web_sys::window().unwrap();
            let cb_ref = closure_clone.borrow();
            if let Some(ref cb) = *cb_ref {
                let _ = window.request_animation_frame(cb.as_ref().unchecked_ref());
            }
        } else {
            // Allow a future remount to start a fresh loop.
            running.set(false);
        }
    }) as Box<dyn FnMut()>));

    // Kick off the first frame
    {
        let window = web_sys::window().unwrap();
        let cb_ref = closure.borrow();
        if let Some(ref cb) = *cb_ref {
            let _ = window.request_animation_frame(cb.as_ref().unchecked_ref());
        }
    }

    // Keep the closure alive — it self-references via Rc and stops when done
    std::mem::forget(closure);
}

/// Which of a surface's callbacks are known to be `Fn`: those run again after a panic
/// in them, as what they own was lent to them by `&` only (`rinch_core::leftovers`).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[derive(Default)]
pub(crate) struct RunsAgain {
    render: Cell<bool>,
    resize: Cell<bool>,
    #[cfg(web_gpu)]
    gpu_render: Cell<bool>,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl RunsAgain {
    pub(super) fn render<F: FnMut(&SurfaceWriter, u32, u32)>(&self, _: &F) {
        self.render
            .set(rinch_core::__holds!(F: Fn(&SurfaceWriter, u32, u32)));
    }

    pub(super) fn resize<F: FnMut(u32, u32)>(&self, _: &F) {
        self.resize.set(rinch_core::__holds!(F: Fn(u32, u32)));
    }

    #[cfg(web_gpu)]
    pub(super) fn gpu_render<F: FnMut(&super::GpuSurfaceFrame<'_>)>(&self, _: &F) {
        self.gpu_render
            .set(rinch_core::__holds!(F: Fn(&super::GpuSurfaceFrame<'_>)));
    }
}

/// After a panic (`rinch_core::leftovers`): a surface's callback was running, and is
/// not any more. A render callback's loop ended with it, since a frame asks for the
/// next one last; it is started again by whatever starts one (a new callback,
/// `request_frame`, a new size, a mount). Not here: a callback that panics every time
/// would do so on every frame.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) fn reset_leftovers(empty: &rinch_core::leftovers::StackEmpty) {
    SURFACE_REGISTRY.with(|reg| {
        // The callbacks run under a shared borrow of the registry, and are lent
        // nothing of a handle's but the cells below, each with its own borrow.
        if reg.try_borrow().is_ok() {
            empty.release_unowned(reg);
        }
        let Ok(reg) = reg.try_borrow() else { return };
        for surface in reg.iter() {
            let again = &surface.runs_again;
            take_cut(empty, &surface.event_handler, |f| Some(Box::new(&*f)));
            take_cut(empty, &surface.key_handler, |f| Some(Box::new(&*f)));
            take_cut(empty, &surface.resize_callback, |f| {
                again.resize.get().then(|| Box::new(f) as _)
            });
            let cut = take_cut(empty, &surface.render_callback, |f| {
                again.render.get().then(|| Box::new(f) as _)
            });
            #[cfg(web_gpu)]
            let cut = {
                let drawing = take_cut(empty, &surface.gpu_render_callback, |f| {
                    again.gpu_render.get().then(|| Box::new(f) as _)
                });
                let canvas = &surface.web_gpu_canvas;
                if canvas.try_borrow_mut().is_err() {
                    empty.release_unowned(canvas);
                    // Lent to nobody while the callback draws. Cut outside it, it was
                    // being made or configured: the next frame makes another.
                    if !drawing {
                        std::mem::forget(canvas.take());
                    }
                }
                drawing || cut
            };
            if cut {
                surface.raf_running.set(false);
            }
        }
    });
}

/// If a panic cut the callback in `cell`, take it out, so that nothing drops it any
/// more, and put in what `again` makes of it. `again` answers `Some` only for one that
/// is an `Fn`. Whether one was cut.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn take_cut<F: ?Sized + 'static>(
    empty: &rinch_core::leftovers::StackEmpty,
    cell: &RefCell<Option<Box<F>>>,
    again: impl FnOnce(&'static mut F) -> Option<Box<F>>,
) -> bool {
    if cell.try_borrow_mut().is_ok() {
        return false;
    }
    empty.release_unowned(cell);
    let cut = cell.take();
    *cell.borrow_mut() = cut.and_then(|f| again(Box::leak(f)));
    true
}

/// One animation frame of a web surface: its GPU frame or its render
/// callback, as its route and pacing say. Whether the loop goes on.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn run_web_frame(surface: &RenderSurfaceHandle) -> bool {
    let (w, h) = *surface.layout_size.lock().unwrap();
    #[cfg(web_gpu)]
    if surface.gpu_render_callback.borrow().is_some() {
        use crate::web_gpu::DeviceFor;
        if w == 0 || h == 0 {
            // A request waits for the size; the size starts the loop again.
            return false;
        }
        match crate::web_gpu::device_for_frame() {
            // Neither callback runs while the device is on its way, so a
            // fallback frame does not claim the canvas for a 2D context; the
            // device's arrival (or its absence) wakes the surface.
            DeviceFor::Pending => return false,
            DeviceFor::Ready(gpu, generation) => {
                // Unset pacing is on demand, as on desktop.
                let continuous = Some(surface.continuous.get().unwrap_or(false));
                let requested = surface.frame_requested.replace(false);
                let target = scale_to_fit((w, h), gpu.device.limits().max_texture_dimension_2d);
                if crate::web_gpu::target_changed(surface, target, generation)
                    || draws_this_frame(continuous, requested)
                {
                    crate::web_gpu::draw_frame(surface, &gpu, generation, target);
                }
                return wants_next_frame(continuous, surface.frame_requested.get());
            }
            // No WebGPU: the render callback, as below.
            DeviceFor::Unavailable => {
                // The device went away after this canvas drew GPU frames (it
                // was destroyed, or no new one could be had): the canvas holds
                // a WebGPU context for good, and would refuse the fallback's
                // 2D one. It gets a fresh canvas, whose init draws again.
                if renew_gpu_canvas(surface) {
                    return false;
                }
            }
        }
    }
    let mut cb = surface.render_callback.borrow_mut();
    let Some(ref mut callback) = *cb else {
        return false; // no callback: stop
    };
    let continuous = surface.continuous.get();
    // A request waits for the size (it stays set below).
    if w > 0 && h > 0 && draws_this_frame(continuous, surface.frame_requested.replace(false)) {
        let writer = SurfaceWriter {
            buffer: surface.buffer.clone(),
            needs_redraw: surface.needs_redraw.clone(),
            surface_id: surface.id,
            home: surface.home,
            shared: surface.shared.clone(),
        };
        callback(&writer, w, h);
    }
    // The original pacing and a continuous surface loop for as long as the
    // callback exists; an on-demand one only while a frame is requested
    // (#1768). With no size yet nothing can draw: the loop stops, and the
    // ResizeObserver's first size starts it again (`set_and_notify_size`).
    w > 0 && h > 0 && (continuous != Some(false) || surface.frame_requested.get())
}

/// After the page's WebGPU device is gone for good, give a surface whose
/// canvas drew GPU frames a fresh `<canvas>` (same id and attributes, same
/// place, same node handle), so its render callback can make the 2D context
/// a canvas with a WebGPU context refuses (#1768). Whether it did; the new
/// canvas's init starts the frames again.
#[cfg(web_gpu)]
fn renew_gpu_canvas(surface: &RenderSurfaceHandle) -> bool {
    let drew_gpu_frames = matches!(
        &*surface.web_gpu_canvas.borrow(),
        Some(crate::web_gpu::CanvasGpu::Ready { .. })
    );
    drew_gpu_frames && renew_canvas(surface)
}

/// Give a mounted surface a fresh `<canvas>` in place of its own (same id,
/// attributes, place and node handle; `renew_gpu_canvas` is why). Whether it
/// did.
///
/// A press the old canvas held ends here, as a press whose release never
/// arrives does: `PointerCancel` to a surface with pointer events, a `MouseUp`
/// at the last position to any other (#2813). The old canvas took the pointer
/// capture and the listeners with it, so the release would reach nothing — or
/// the new canvas, as a release with no press. Delivered from a microtask, so
/// no borrow of the frame that renewed the canvas is held while the app runs.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(super) fn renew_canvas(surface: &RenderSurfaceHandle) -> bool {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    let Some(canvas) = surface.element.mounted.borrow().clone() else {
        return false;
    };
    if !canvas.renew_element() {
        // No new element to be had: the fallback finds no context, as it
        // would have anyway.
        return false;
    }
    let held: Vec<HeldPress> = surface
        .web_cleanup
        .borrow()
        .as_ref()
        .map(|c| std::mem::take(&mut *c.held.borrow_mut()))
        .unwrap_or_default();
    // The old canvas's listeners, observer and wgpu surface go with it.
    teardown_web_surface(surface);
    if !held.is_empty() {
        let id = surface.id;
        let end = Closure::once_into_js(move || {
            for press in held {
                let (x, y) = press.at;
                dispatch_surface_pointer_cancel(id, x, y, press.pointer, &[press.button]);
            }
        });
        if let Some(window) = web_sys::window() {
            window.queue_microtask(end.unchecked_ref());
        }
    }
    schedule_canvas_init(surface.clone());
    true
}

/// The mounted surfaces with a GPU render callback.
#[cfg(web_gpu)]
fn gpu_surfaces() -> Vec<RenderSurfaceHandle> {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .filter(|s| {
                s.gpu_render_callback
                    .try_borrow()
                    .is_ok_and(|cb| cb.is_some())
            })
            .cloned()
            .collect()
    })
}

/// Whether any surface with a GPU render callback is mounted: without one the
/// page wants no device (#3986).
#[cfg(web_gpu)]
pub(crate) fn has_gpu_surfaces() -> bool {
    !gpu_surfaces().is_empty()
}

/// Every mounted surface with a GPU render callback draws a frame (web,
/// #1768): the page's device arrived, changed, or will not come (the render
/// callback then draws).
#[cfg(web_gpu)]
pub(crate) fn wake_gpu_surfaces() {
    for surface in gpu_surfaces() {
        surface.frame_requested.set(true);
        start_raf_loop(surface.id, surface.raf_running.clone());
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(super) fn web_blit_surface(surface_id: usize, buffer: &Arc<Mutex<SurfaceBuffer>>) {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        if let Some(surface) = reg.iter().find(|s| s.id == surface_id) {
            let canvas = surface.canvas.borrow();
            let Some(canvas) = canvas.as_ref() else {
                return;
            };

            // Lazily create the 2D context on first CPU blit.
            // If the user has already created a WebGPU/WebGL context on this
            // canvas (via `canvas_element()`), `getContext("2d")` returns None
            // and we skip CPU blitting — the user is rendering via GPU instead.
            let mut ctx_ref = surface.canvas_ctx.borrow_mut();
            if ctx_ref.is_none() {
                use wasm_bindgen::JsCast;
                match canvas.get_context("2d") {
                    Ok(Some(ctx)) => {
                        *ctx_ref =
                            Some(ctx.dyn_into::<web_sys::CanvasRenderingContext2d>().unwrap());
                    }
                    _ => return, // Canvas has a GPU context — skip CPU blit
                }
            }

            let Some(ctx) = ctx_ref.as_ref() else {
                return;
            };
            let buf = buffer.lock().unwrap();
            if buf.pixels.is_empty() {
                return;
            }
            // Resize canvas bitmap if dimensions changed
            if canvas.width() != buf.width || canvas.height() != buf.height {
                canvas.set_width(buf.width);
                canvas.set_height(buf.height);
            }
            let clamped = wasm_bindgen::Clamped(&buf.pixels[..]);
            if let Ok(img) =
                web_sys::ImageData::new_with_u8_clamped_array_and_sh(clamped, buf.width, buf.height)
            {
                // The dx/dy args are `f64` in stable web-sys but `i32` under the
                // `web_sys_unstable_apis` cfg (which a future OPFS storage backend
                // needs). Pick the literal type per-cfg so both builds compile.
                #[cfg(web_sys_unstable_apis)]
                let _ = ctx.put_image_data(&img, 0, 0);
                #[cfg(not(web_sys_unstable_apis))]
                let _ = ctx.put_image_data(&img, 0.0, 0.0);
            }
        }
    });
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(super) fn schedule_canvas_init(surface: RenderSurfaceHandle) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    let closure = Closure::once(move || {
        let document = web_sys::window().unwrap().document().unwrap();
        let canvas_id = format!("rinch-surface-{}", surface.id);
        if let Some(el) = document.get_element_by_id(&canvas_id) {
            let canvas_el: web_sys::HtmlCanvasElement = el.dyn_into().unwrap();
            // Set up event listeners + observer, keeping their closures alive in
            // WebSurfaceCleanup so they can be removed on unmount (no leaks).
            let held = HeldPresses::default();
            let (pointer_listeners, wheel_listener) =
                setup_canvas_events(&canvas_el, surface.id, held.clone());
            let (observer, resize_closure) = setup_resize_observer(&canvas_el, surface.id);
            *surface.web_cleanup.borrow_mut() = Some(WebSurfaceCleanup {
                canvas: canvas_el.clone(),
                observer,
                pointer_listeners,
                wheel_listener,
                _resize_closure: resize_closure,
                held,
            });
            // Store canvas ref. The 2D context is created lazily on the first
            // submit_frame() call. This allows users to call canvas_element()
            // and create a WebGPU or WebGL context first for GPU rendering.
            *surface.canvas.borrow_mut() = Some(canvas_el.clone());
            #[cfg(all(surface_worker, web_gpu))]
            if let Some(taker) = canvas_taker(&surface) {
                taker.mounted(&canvas_el, surface.layout_size());
            }

            // On a remount, the render-callback rAF loop from the previous mount
            // has self-terminated (the surface was unregistered). Restart it if a
            // render callback is set, so a hidden→shown surface keeps rendering.
            // `raf_running` makes this a no-op on the first mount (the loop that
            // set_render_callback already started is still live).
            if surface.frame_callbacks() == Some(true) {
                // The canvas is new, so an on-demand surface draws it once.
                if surface.draws_on_demand() {
                    surface.frame_requested.set(true);
                }
                start_raf_loop(surface.id, surface.raf_running.clone());
            }
            crate::raw_input::web::sync();
        }
    });
    let window = web_sys::window().unwrap();
    window.queue_microtask(closure.as_ref().unchecked_ref());
    closure.forget();
}
