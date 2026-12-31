//! Creating, mounting and unregistering surfaces, and what the registry holds.

use super::*;

/// Create a new render surface.
///
/// Returns a handle that should be passed to the [`RenderSurface`] component.
/// The surface is **not** registered for compositing until the component mounts.
/// Writers and GPU registrars can be obtained immediately and will buffer data
/// until the surface becomes visible.
pub fn create_render_surface() -> RenderSurfaceHandle {
    let id = next_surface_id();
    new_surface_handle(id, format!("__render_surface_{id}"), false)
}

/// The one place a [`RenderSurfaceHandle`] is built.
///
/// Every entry point funnels through here so a field added to the handle —
/// `is_video` was the latest — cannot be wired up in one constructor and
/// forgotten in the other.
fn new_surface_handle(id: usize, viewport_name: String, is_video: bool) -> RenderSurfaceHandle {
    RenderSurfaceHandle {
        id,
        home: rinch_core::HostThread::current(),
        shared: Arc::default(),
        buffer: Arc::new(Mutex::new(SurfaceBuffer {
            pixels: Arc::new(Vec::new()),
            width: 0,
            height: 0,
            opaque: false,
            serial: 0,
            placed: 0,
            spare: None,
        })),
        #[cfg(feature = "gpu-renderer")]
        texture_slot: std::rc::Rc::new(SlotOwner::new(id)),
        needs_redraw: Arc::new(AtomicBool::new(false)),
        event_handler: std::rc::Rc::new(RefCell::new(None)),
        key_handler: std::rc::Rc::new(RefCell::new(None)),
        pointer_events: std::rc::Rc::new(Cell::new(false)),
        raw: Default::default(),
        element: std::rc::Rc::new(SurfaceElement {
            id,
            mounted: RefCell::new(None),
        }),
        viewport_name,
        is_video,
        layout_size: Arc::new(Mutex::new((0, 0))),
        layout_position: Arc::new(Mutex::new((0.0, 0.0))),
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        canvas: std::rc::Rc::new(RefCell::new(None)),
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        canvas_ctx: std::rc::Rc::new(RefCell::new(None)),
        render_callback: std::rc::Rc::new(RefCell::new(None)),
        resize_callback: std::rc::Rc::new(RefCell::new(None)),
        continuous: std::rc::Rc::new(Cell::new(None)),
        frame_requested: std::rc::Rc::new(Cell::new(false)),
        #[cfg(surface_gpu)]
        gpu_render_callback: std::rc::Rc::new(RefCell::new(None)),
        #[cfg(web_gpu)]
        web_gpu_canvas: std::rc::Rc::new(RefCell::new(None)),
        #[cfg(feature = "gpu-renderer")]
        gpu_target: std::rc::Rc::new(RefCell::new(None)),
        #[cfg(feature = "gpu-renderer")]
        gpu_frame_fresh: std::rc::Rc::new(Cell::new(false)),
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        web_cleanup: std::rc::Rc::new(RefCell::new(None)),
        #[cfg(all(surface_worker, web_gpu))]
        canvas_taker: std::rc::Rc::new(RefCell::new(None)),
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        raf_running: std::rc::Rc::new(Cell::new(false)),
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        runs_again: Default::default(),
    }
}

/// Create a render surface with a specific viewport name and auto-register it.
///
/// Used internally to bridge video players to the RenderSurface compositing
/// pipeline. The viewport name must match the `data-viewport` attribute on
/// the corresponding DOM element (e.g., `VideoViewport`).
///
/// Unlike [`create_render_surface`], this auto-registers because video surfaces
/// bypass the [`RenderSurface`] component (they use `VideoViewport` + a raw
/// `SurfaceWriter` instead).
pub fn create_render_surface_with_name(viewport_name: &str) -> RenderSurfaceHandle {
    create_named_surface(viewport_name, false)
}

/// Create the render surface a **video player** delivers decoded frames into.
///
/// Identical to [`create_render_surface_with_name`] except that the surface is
/// marked as carrying video, which on the software backend means it punches no
/// hole and paints black letterbox bars (issues #358, #354). Separate entry
/// point rather than a name convention: `GameViewport` shares
/// [`create_render_surface_with_name`], so a naming rule would reroute it too.
pub fn create_video_surface(viewport_name: &str) -> RenderSurfaceHandle {
    create_named_surface(viewport_name, true)
}

/// A callback receiving decoded RGBA frames as `(pixels, width, height)` —
/// the shape of `rinch_video`'s `FrameSink`.
pub type VideoFrameSink = Arc<dyn Fn(&[u8], u32, u32) + Send + Sync>;

/// The frame sink a **video player** delivers decoded frames through: a video
/// surface named `viewport_id` plus a closure that submits into it.
///
/// This is what the desktop shell hands `rinch_video::set_frame_sink_factory`.
///
/// **The sink owns the surface's registration** (issue #363): the surface stays
/// in the registry while any clone of the sink is alive and is unregistered
/// when the last one drops — which a player does on `cleanup()` (what
/// `use_video_player` runs when its component unmounts) and when it is itself
/// dropped. The factory runs before any DOM exists, with no render scope to tie
/// the surface to, which is why the handle used to be `mem::forget`-leaked:
/// every video ever played kept a registered surface, holding its last decoded
/// frame, for the rest of the process.
pub fn create_video_frame_sink(viewport_id: &str) -> VideoFrameSink {
    let handle = create_video_surface(viewport_id);
    let writer = handle.writer();
    let lease = SurfaceLease {
        id: handle.id,
        thread: std::thread::current().id(),
        home: handle.home,
    };
    Arc::new(move |pixels: &[u8], w: u32, h: u32| {
        let _ = &lease; // owned by the closure: released with its last clone
        writer.submit_frame(pixels, w, h);
    })
}

/// Unregisters a surface when dropped.
///
/// The registry is thread-local, so a drop on another thread cannot reach it:
/// that release is queued for the surface's own thread instead (the sink is
/// `Send`, even though every player in the workspace drops it where it was
/// made), and runs at that thread's next drain. It is queued through
/// [`HostThread::run`](rinch_core::HostThread::run), so a host that wakes
/// for queued work wakes for it, and it never takes the wake of a closure
/// queued behind it (issue #1035). Not `run_on_main_thread`: that panics where
/// no dispatcher is registered, which a `Drop` must not risk, and on the main
/// thread it runs inline, inside the registry borrow this path exists to avoid.
///
/// A lease dropped after the thread's registry was destroyed — a player still
/// playing at thread or process exit, whose `ACTIVE_PLAYERS` entry is torn down
/// after the registry — has nothing left to unregister and does nothing: a
/// `with` there would panic inside a TLS destructor, which aborts.
struct SurfaceLease {
    id: usize,
    thread: std::thread::ThreadId,
    /// The same thread, as somewhere to send the release to.
    home: rinch_core::HostThread,
}

impl Drop for SurfaceLease {
    fn drop(&mut self) {
        let id = self.id;
        // A drop from inside a registry walk (a render callback letting go of a
        // player) cannot take the registry mutably either; defer it the same way.
        // At thread exit (and at process exit, for the main thread) the
        // registry may already have been destroyed: then there is nothing left
        // to unregister, and `with` would panic inside a TLS destructor (abort).
        let Ok(registry_free) = SURFACE_REGISTRY.try_with(|reg| reg.try_borrow_mut().is_ok())
        else {
            return;
        };
        if std::thread::current().id() == self.thread && registry_free {
            unregister_render_surface(id);
        } else {
            self.home.run(move || unregister_render_surface(id));
        }
    }
}

fn create_named_surface(viewport_name: &str, is_video: bool) -> RenderSurfaceHandle {
    let id = next_surface_id();
    let handle = new_surface_handle(id, viewport_name.to_string(), is_video);
    handle.set_mounted(true);
    if viewport_paces(viewport_name) {
        handle.shared.set_pace(true);
    }

    SURFACE_REGISTRY.with(|reg| {
        reg.borrow_mut().push(handle.clone());
    });

    handle
}

/// Register a surface as mounted (visible in the DOM).
///
/// Called by [`RenderSurface::render`] when the component mounts. If the
/// surface is already registered (e.g., re-mounted), this is a no-op.
pub fn mount_render_surface(handle: &RenderSurfaceHandle) {
    SURFACE_REGISTRY.with(|reg| {
        let mut reg = reg.borrow_mut();
        // Avoid duplicate registration (e.g., if same handle passed to two components)
        if !reg.iter().any(|s| s.id == handle.id) {
            reg.push(handle.clone());
        }
    });
    handle.set_mounted(true);
}

/// Unregister a render surface by ID (unmount).
///
/// Called when the [`RenderSurface`] component's scope is disposed.
/// Removes the surface from the mounted registry so the compositor
/// stops collecting its frames and invoking its render callback.
/// Also clears focus if this surface was focused.
///
/// A surface that was registered asks the window for a redraw on its way out
/// (desktop): the next paint is handed a viewport set without it, which is
/// what takes its last frame and its hole off the screen (issue #349) — and a
/// surface can go with nothing else changing, so nothing else would ask.
pub fn unregister_render_surface(id: usize) {
    let removed = SURFACE_REGISTRY.with(|reg| {
        let mut reg = reg.borrow_mut();
        let at = reg.iter().position(|s| s.id == id)?;
        Some(reg.remove(at))
    });
    if let Some(surface) = &removed {
        surface.set_mounted(false);
    }
    #[cfg(feature = "windowing")]
    if removed.is_some() {
        request_repaint(id, rinch_core::HostThread::current());
    }
    // Dropped with the registry not borrowed: the last handle of a surface
    // calls the app back (`GpuTextureRegistrar::on_free`).
    drop(removed);
    // A warning given of it goes with it (#2416): the list holds only live
    // surfaces, however often the mistake recurs with new ones.
    #[cfg(feature = "windowing")]
    VIEWPORTS_WARNED
        .lock()
        .unwrap()
        .retain(|&warned| warned != id);
    // A pointer lock it holds ends with it (#2092).
    crate::pointer_lock::surface_gone(id);
    // Clear focus if this surface was focused
    FOCUSED_SURFACE.with(|f| f.borrow_mut().retain(|&(_, focused)| focused != id));
    // Its touches go with it.
    #[cfg(any(
        feature = "windowing",
        feature = "android",
        feature = "embed",
        all(target_arch = "wasm32", target_os = "unknown")
    ))]
    let _ = PINCHES.try_with(|p| p.borrow_mut().retain(|(s, _)| *s != id));
}

/// The registered surfaces that are named viewports (video, `GameViewport`;
/// not `RenderSurface` components), with their names: what a window looks up
/// in its document to find the ones it shows
/// ([`RinchApp::window_surface_ids`](crate::app::RinchApp::window_surface_ids)).
#[cfg(feature = "windowing")]
pub(crate) fn viewport_surfaces() -> Vec<(usize, String)> {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .filter(|s| !is_inline_surface(s))
            .map(|s| (s.id, s.viewport_name.clone()))
            .collect()
    })
}

/// Whether one of the surfaces `ids` wants its render callback run at the next
/// frame: a continuous surface, or one with a frame requested (#1768). An
/// embedded context reports it through `needs_update` and `update`'s
/// `RequestRedraw`.
pub fn surfaces_want_frame(ids: &[usize]) -> bool {
    if ids.is_empty() {
        return false;
    }
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow().iter().any(|s| {
            let (w, h) = *s.layout_size.lock().unwrap();
            // A surface with no size (hidden, `display: none`) is not run, so it
            // wants nothing yet; a request made meanwhile waits for its size.
            ids.contains(&s.id)
                && w > 0
                && h > 0
                && s.render_callback.borrow().is_some()
                && (s.continuous.get() == Some(true) || s.frame_requested.get())
        })
    })
}

/// Return the IDs of all registered render surfaces.
pub fn registered_surface_ids() -> Vec<usize> {
    SURFACE_REGISTRY.with(|reg| reg.borrow().iter().map(|s| s.id).collect())
}

/// Check if a specific surface has new pixels waiting.
pub fn is_surface_dirty_by_id(id: usize) -> bool {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .any(|s| s.id == id && s.needs_redraw.load(Ordering::Acquire))
    })
}

/// Check if any render surfaces are currently mounted (have a live DOM element).
pub fn any_surfaces_registered() -> bool {
    SURFACE_REGISTRY.with(|reg| !reg.borrow().is_empty())
}

/// Return the viewport names of all registered render surfaces.
///
/// Used by the desktop compositor to look up layout rects and update
/// `layout_size` before invoking render callbacks.
pub fn registered_viewport_names() -> Vec<String> {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .map(|s| s.viewport_name.clone())
            .collect()
    })
}
