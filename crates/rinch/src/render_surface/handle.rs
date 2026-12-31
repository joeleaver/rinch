//! [`RenderSurfaceHandle`]: the app's handle to one surface.

use super::*;

// ── RenderSurfaceHandle ──────────────────────────────────────────────────────

/// Main-thread handle for a render surface.
///
/// Create with [`create_render_surface`]. Use [`writer`](Self::writer) to get
/// a thread-safe writer, and pass the handle to the [`RenderSurface`] component.
#[derive(Clone)]
pub struct RenderSurfaceHandle {
    /// Unique surface ID.
    pub(crate) id: usize,
    /// The interface thread it was made on, woken for a frame another submits.
    pub(crate) home: rinch_core::HostThread,
    /// What its writers, registrars and presenter thread share with it.
    pub(crate) shared: Arc<SurfaceShared>,
    /// Shared pixel buffer (CPU path).
    pub(crate) buffer: Arc<Mutex<SurfaceBuffer>>,
    /// The surface's GPU texture (it replaces the pixel path when set) and the
    /// textures its producer may draw into again; closed by the last handle.
    #[cfg(feature = "gpu-renderer")]
    pub(crate) texture_slot: std::rc::Rc<SlotOwner>,
    /// Dirty flag (set by writer, cleared by frame collector).
    pub(crate) needs_redraw: Arc<AtomicBool>,
    /// Event handler (main-thread only).
    #[allow(clippy::type_complexity)]
    pub(crate) event_handler: std::rc::Rc<RefCell<Option<Box<dyn Fn(SurfaceEvent)>>>>,
    /// Key-claim handler (main-thread only), set by
    /// [`set_key_handler`](RenderSurfaceHandle::set_key_handler). Issue #482:
    /// additive and separate from `event_handler` — the ordinary handler keeps
    /// receiving every `KeyDown`/`KeyUp` for input, this one only answers
    /// whether the key should stop at the surface.
    #[allow(clippy::type_complexity)]
    pub(crate) key_handler: std::rc::Rc<RefCell<Option<Box<dyn Fn(&SurfaceKeyData) -> bool>>>>,
    /// Whether presses, moves and releases arrive as pointer events — see
    /// [`set_pointer_events`](RenderSurfaceHandle::set_pointer_events).
    pub(crate) pointer_events: std::rc::Rc<Cell<bool>>,
    /// The raw input handler
    /// ([`set_raw_input_handler`](RenderSurfaceHandle::set_raw_input_handler)).
    pub(crate) raw: std::rc::Rc<RefCell<Option<Arc<crate::raw_input::state::RawSlot>>>>,
    /// The element the mounted `RenderSurface` component made (the `<div>` on
    /// desktop, the `<canvas>` on the web): what a pointer lock it asks for
    /// is held by (#2092), unless the app bound one of its own
    /// ([`bind_element`](RenderSurfaceHandle::bind_element), #2219, kept in
    /// `BINDINGS`). Shared by the clones; the last one's drop ends the
    /// surface's lock and binding.
    pub(crate) element: std::rc::Rc<SurfaceElement>,
    /// Viewport name for hole-punch compositing.
    pub(crate) viewport_name: String,
    /// Whether this surface carries decoded **video** frames.
    ///
    /// Video and `GameViewport` both arrive through
    /// [`create_render_surface_with_name`]-shaped construction and both stamp a
    /// `data-viewport` attribute, so the name cannot tell them apart — and
    /// renaming video's surface would silently reroute `GameViewport` with it.
    /// This flag is set at video's registration site and nowhere else (issue
    /// #358). Both paint inline on the software backend (#358, #361); what the
    /// flag decides there is the hole: a `GameViewport` punches one through its
    /// ancestors' backgrounds and its letterbox is that hole, while video
    /// punches none and paints its own black bars.
    pub(crate) is_video: bool,
    /// Layout size in physical pixels, updated by the compositor each frame.
    pub(crate) layout_size: Arc<Mutex<(u32, u32)>>,
    /// Layout position in logical pixels (window coordinates), updated each frame.
    pub(crate) layout_position: Arc<Mutex<(f32, f32)>>,
    /// The underlying canvas element (web only).
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) canvas: std::rc::Rc<RefCell<Option<web_sys::HtmlCanvasElement>>>,
    /// The 2D rendering context for the canvas (web only).
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) canvas_ctx: std::rc::Rc<RefCell<Option<web_sys::CanvasRenderingContext2d>>>,
    /// Per-frame render callback invoked each animation frame.
    #[allow(clippy::type_complexity)]
    pub(crate) render_callback:
        std::rc::Rc<RefCell<Option<Box<dyn FnMut(&SurfaceWriter, u32, u32)>>>>,
    /// Resize notification callback (main-thread only).
    ///
    /// Invoked whenever the surface's backing size changes, with the new size in
    /// **physical pixels** — on web `CSS px × devicePixelRatio` (from the
    /// `ResizeObserver`), on desktop `logical × scale_factor` (from the
    /// compositor's per-frame layout update). Lets a GPU app reconfigure its
    /// wgpu/WebGL surface on resize.
    #[allow(clippy::type_complexity)]
    pub(crate) resize_callback: std::rc::Rc<RefCell<Option<Box<dyn FnMut(u32, u32)>>>>,
    /// How the render callback is paced (#1768): `None` until
    /// [`set_continuous`](RenderSurfaceHandle::set_continuous) is called — each
    /// backend's original pacing (desktop: whenever the window paints; web: every
    /// animation frame) — then `Some(true)` for every frame on both, `Some(false)`
    /// for on demand on both.
    pub(crate) continuous: std::rc::Rc<Cell<Option<bool>>>,
    /// A frame asked for with [`request_frame`](RenderSurfaceHandle::request_frame)
    /// (or by a resize of an on-demand surface) and not yet drawn.
    pub(crate) frame_requested: std::rc::Rc<Cell<bool>>,
    /// The GPU render callback (#1768), set by
    /// [`set_gpu_render_callback`](RenderSurfaceHandle::set_gpu_render_callback).
    #[cfg(surface_gpu)]
    pub(crate) gpu_render_callback: std::rc::Rc<RefCell<Option<GpuRenderCallback>>>,
    /// The canvas as a wgpu surface on the page's WebGPU device (web, #1768):
    /// made at the first GPU frame, again for a new device, dropped on unmount.
    #[cfg(web_gpu)]
    pub(crate) web_gpu_canvas: std::rc::Rc<RefCell<Option<crate::web_gpu::CanvasGpu>>>,
    /// The texture the GPU render callback draws into, the surface's own:
    /// never the app's `texture_slot`, so the two APIs cannot mix up their
    /// textures (review of #1861).
    #[cfg(feature = "gpu-renderer")]
    pub(crate) gpu_target: std::rc::Rc<RefCell<Option<GpuTarget>>>,
    /// The GPU render callback drew since the last
    /// [`collect_gpu_surface_frames`].
    #[cfg(feature = "gpu-renderer")]
    pub(crate) gpu_frame_fresh: std::rc::Rc<Cell<bool>>,
    /// Who has the canvas while it is not the page's to draw into: a surface
    /// worker (web).
    #[cfg(all(surface_worker, web_gpu))]
    pub(crate) canvas_taker: std::rc::Rc<RefCell<Option<std::rc::Rc<dyn CanvasTaker>>>>,
    /// Web teardown state — the `ResizeObserver` and canvas event listeners, kept
    /// alive here (not leaked) so they can be disconnected/removed on unmount.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) web_cleanup: std::rc::Rc<RefCell<Option<WebSurfaceCleanup>>>,
    /// Whether a `requestAnimationFrame` loop is currently driving this surface's
    /// render callback (web only). Prevents double-starting a loop and lets a
    /// remount restart one after the previous loop self-terminated on unmount.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) raf_running: std::rc::Rc<Cell<bool>>,
    /// Which callbacks run again after a panic in them (web).
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) runs_again: std::rc::Rc<super::web::RunsAgain>,
}

impl RenderSurfaceHandle {
    /// Get a thread-safe writer for submitting frames.
    pub fn writer(&self) -> SurfaceWriter {
        SurfaceWriter {
            buffer: self.buffer.clone(),
            needs_redraw: self.needs_redraw.clone(),
            surface_id: self.id,
            home: self.home,
            shared: self.shared.clone(),
        }
    }

    /// Set the event handler for mouse/keyboard events on this surface.
    ///
    /// The handler runs on the main thread. Only one handler per surface.
    pub fn set_event_handler(&self, handler: impl Fn(SurfaceEvent) + 'static) {
        *self.event_handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Declares which keys this focused surface actually uses (issue #482).
    ///
    /// Additive and independent of [`set_event_handler`](Self::set_event_handler):
    /// every `KeyDown`/`KeyUp` the surface receives while focused is *still*
    /// delivered there first, exactly as before — this handler answers a
    /// narrower question asked afterward: should the key stop at the surface,
    /// or continue past it?
    ///
    /// Before this existed, a focused surface swallowed **every** key
    /// unconditionally — a host's own `window`-level keybindings (undo,
    /// delete, a browser reload shortcut) and rinch's own DevTools/inspect/Tab
    /// handling all went deaf the moment a user clicked the canvas, whether or
    /// not the surface did anything with the key. Return `true` for a key the
    /// surface genuinely consumes (WASD steering a character, Space to jump);
    /// return `false` — or leave this unset — for everything else, and it
    /// continues: on desktop to the document-level keyboard interceptor and
    /// the built-in DevTools/inspect-mode/Tab handling, on web to
    /// `preventDefault`/`stopPropagation` being skipped so the event reaches
    /// `window` listeners and the browser's own shortcuts.
    ///
    /// **The default, with no handler set, is "claims nothing."** A focused
    /// surface with no `set_key_handler` call no longer swallows any key — the
    /// fail-safe direction, since a host that never opts in should not lose
    /// its keybindings to a canvas it clicked.
    ///
    /// **On the web, that also means an unclaimed key keeps the browser's own
    /// default action** — the same thing that no longer `preventDefault()`s —
    /// matching how an unfocused `<canvas>` already behaves: Space,
    /// PageUp/PageDown and the arrow keys can scroll the page, and Tab leaves
    /// the canvas for the next tab stop. A web game steering with any of
    /// those keys must claim them here, or the page scrolls out from under
    /// it.
    pub fn set_key_handler(&self, handler: impl Fn(&SurfaceKeyData) -> bool + 'static) {
        *self.key_handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Hear presses, moves and releases as [`SurfaceEvent::PointerDown`] /
    /// `PointerMove` / `PointerUp` / `PointerCancel`, which say which device
    /// (mouse, pen, eraser, touch) and how hard it presses, instead of
    /// `MouseDown` / `MouseMove` / `MouseUp`; and zoom gestures (two touches,
    /// a trackpad pinch, Ctrl+wheel) as [`SurfaceEvent::Pinch`] instead of a
    /// `MouseWheel`. Off by default, so a surface that never asks hears what
    /// it always has. `MouseEnter`, `MouseLeave`, a plain `MouseWheel`, keys
    /// and drag-and-drop are the same either way.
    ///
    /// What each platform reports: in the browser, Pointer Events
    /// (`pointerType`, `pressure`, `pointerId`, `isPrimary`); on desktop,
    /// winit's pointer source (a tablet tool's force, a touch's force where
    /// the platform measures one, else `0.5` while down). Desktop delivers
    /// one move per pointer per frame, as the browser does without
    /// `getCoalescedEvents`. On Android every finger is folded into the mouse
    /// (kind `Mouse`, id `1`: no `Touch`, no two-finger `Pinch`), and an
    /// embedded `RinchContext` is fed mouse events, so it reports the mouse
    /// too; Ctrl+wheel still pinches on both.
    pub fn set_pointer_events(&self, on: bool) {
        self.pointer_events.set(on);
    }

    /// Whether [`set_pointer_events`](Self::set_pointer_events) is on.
    pub fn pointer_events(&self) -> bool {
        self.pointer_events.get()
    }

    /// Lock the pointer to this surface, for mouse look or a fly camera
    /// (#2092): the cursor is hidden and kept in the window, and the mouse's
    /// raw motion arrives at the event handler as
    /// [`SurfaceEvent::PointerMotion`] deltas that do not stop at the edge.
    ///
    /// The lock is the window's pointer lock, held by this surface's element:
    /// see [`request_pointer_lock_on`](crate::window::request_pointer_lock_on)
    /// for what each platform does (the desktop grants it at once; a browser
    /// grants it only in a user gesture — call this from the surface's
    /// `MouseDown` or a key handler — and answers later), and
    /// [`pointer_lock`](crate::window::pointer_lock) for what was granted. It
    /// ends on [`exit_pointer_lock`](crate::window::exit_pointer_lock), on a
    /// window focus loss, on Escape, and when the surface unmounts.
    ///
    /// The element is the one the app bound with
    /// [`bind_element`](Self::bind_element), if it bound one, and else the
    /// one the mounted `RenderSurface` component made.
    ///
    /// [`PointerLockError::NotConnected`](crate::window::PointerLockError::NotConnected)
    /// while the surface has no element (no component mounted and none bound),
    /// or its element is not in a document.
    pub fn request_pointer_lock(&self) -> Result<(), crate::window::PointerLockError> {
        let element = self
            .element()
            .ok_or(crate::window::PointerLockError::NotConnected)?;
        crate::pointer_lock::request(
            crate::window::PointerLockTarget::Element(element),
            Some(self.id),
        )
    }

    /// The element this surface's pointer lock is held by: the one bound with
    /// [`bind_element`](Self::bind_element), else the one the mounted
    /// `RenderSurface` component made, else `None`.
    pub fn element(&self) -> Option<NodeHandle> {
        bound_element(self.id).or_else(|| self.element.mounted.borrow().clone())
    }

    /// Make `element`, which the app built, this surface's element (#2219):
    /// for a surface whose element the app makes itself rather than through
    /// the `RenderSurface` component — a named surface from
    /// [`create_render_surface_with_name`] whose `data-viewport` element the
    /// app builds, or a `<canvas>` the app made. The surface's
    /// [`request_pointer_lock`](Self::request_pointer_lock) then locks to it,
    /// and that lock is the surface's: its [`PointerMotion`](SurfaceEvent::PointerMotion)
    /// reaches the surface's event handler, [`has_pointer_lock`](Self::has_pointer_lock)
    /// answers for it, and it ends with the binding.
    ///
    /// The binding gives the surface an element and nothing else: it does
    /// not mount the surface, route the element's pointer events to the
    /// surface, or composite frames into it.
    ///
    /// With the default [`BindElementOptions`]:
    ///
    /// - **Made inside a component, the binding is the component's**: while
    ///   it renders, and equally in its event handlers and effects (they run
    ///   with the component as their owner). It is undone when that component
    ///   unmounts, and a lock it holds ends at once, as the `RenderSurface`
    ///   component's does. ([`BindElementOptions::scoped`] turns this off.)
    ///   Made where no component owns the running code (outside any
    ///   component, or under `rinch_core::unowned`), it lasts until
    ///   [`unbind_element`](Self::unbind_element), another bind, or the last
    ///   clone of the handle is dropped. Re-binding the same element to the
    ///   same surface inside its owner changes nothing.
    /// - **The element leaving the document** ends a lock held by it, as the
    ///   browser's Pointer Lock API does (desktop: on the next event the app
    ///   handles; web: the browser itself). The binding stays: put back in a
    ///   document, the element can be locked again.
    /// - **Re-binding** this surface to another element while it holds the
    ///   lock (granted or pending) releases the lock, as an unmount does
    ///   ([`LockOnRebind::Move`] asks for it again on the new element).
    /// - **An element bound to another surface** is taken from it, as
    ///   `appendChild` takes a node from its old parent: that surface is
    ///   unbound and a lock it held on the element ends
    ///   ([`IfBoundElsewhere::Refuse`] refuses instead).
    ///
    /// Binding takes precedence over the component's element while both
    /// exist; [`unbind_element`](Self::unbind_element) goes back to it.
    pub fn bind_element(&self, element: &NodeHandle) {
        // The default options take an element bound elsewhere: no error.
        let _ = self.bind_element_with(element, BindElementOptions::default());
    }

    /// [`bind_element`](Self::bind_element) with options. The error is
    /// [`BindElementError::BoundElsewhere`], only under
    /// [`IfBoundElsewhere::Refuse`]; then nothing changed.
    pub fn bind_element_with(
        &self,
        element: &NodeHandle,
        options: BindElementOptions,
    ) -> Result<(), BindElementError> {
        bind(self, element, options)
    }

    /// Undo [`bind_element`](Self::bind_element): the surface's element is the
    /// mounted `RenderSurface` component's again, or none. A lock held by the
    /// bound element ends. Nothing happens without a binding.
    pub fn unbind_element(&self) {
        unbind(self.id, None);
    }

    /// Whether this surface holds the pointer lock, granted or (in a browser)
    /// still pending. Not reactive; [`pointer_lock`](crate::window::pointer_lock)
    /// is.
    pub fn has_pointer_lock(&self) -> bool {
        crate::pointer_lock::held_by_surface(self.id)
    }

    /// Get the unique surface ID.
    pub fn id(&self) -> usize {
        self.id
    }

    /// Get the viewport name used for compositing.
    pub fn viewport_name(&self) -> &str {
        &self.viewport_name
    }

    /// Set a GPU texture as the frame source.
    ///
    /// The runtime reads this texture each frame — for RenderSurface components,
    /// the pixels are read back to CPU for inline painting. The texture must be
    /// created on the shared wgpu Device (via [`crate::shell::desktop::gpu_handle`]).
    ///
    /// Call this once at init and again whenever the texture is recreated
    /// (e.g., on viewport resize).
    ///
    /// The texture is taken as made on the device
    /// [`gpu_handle`](crate::shell::desktop::gpu_handle) hands out now. After
    /// a device loss (#1788) a texture of the replaced device is dropped: a
    /// thread that made the texture earlier says on which device with
    /// [`GpuTextureRegistrar::set_texture_source_on`].
    #[cfg(feature = "gpu-renderer")]
    pub fn set_texture_source(
        &self,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        width: u32,
        height: u32,
    ) {
        self.texture_slot.set(TextureSource {
            texture,
            view,
            width,
            height,
            generation: crate::shell::desktop::gpu_generation(),
            _hold: None,
        });
        self.needs_redraw.store(true, Ordering::Release);
        texture_ready(self.id, self.home);
    }

    /// Check if this surface has a GPU texture source set.
    #[cfg(feature = "gpu-renderer")]
    pub fn has_texture_source(&self) -> bool {
        self.texture_slot.has_texture()
    }

    /// Get the current layout size in physical pixels.
    ///
    /// Updated by the compositor each frame based on the actual DOM layout
    /// dimensions of this surface's element. Returns `(0, 0)` before the
    /// first paint.
    pub fn layout_size(&self) -> (u32, u32) {
        *self.layout_size.lock().unwrap()
    }

    /// Get the surface position and size in window coordinates.
    ///
    /// Returns `(x, y, width, height)`. The two halves describe different
    /// boxes, and say so:
    ///
    /// - `(x, y)`, in logical pixels relative to the window: the top-left of
    ///   the surface element's **painted bounding box** — its border box after
    ///   any transform. On the web the canvas's top-left relative to the
    ///   viewport (`getBoundingClientRect`), read when this is called, so it
    ///   follows page scrolling; on desktop and in an embedded context as of
    ///   the last paint (#1768: an inline `RenderSurface` reported `(0, 0)` on
    ///   every backend before).
    /// - `(width, height)`, in physical pixels: the **frame size**, the same as
    ///   [`layout_size`](Self::layout_size) — on desktop the element's content
    ///   box (inside border and padding, where the frame is drawn) times the
    ///   transform's scale along each axis and the display scale; on the web
    ///   the canvas's CSS size times `devicePixelRatio`.
    ///
    /// Returns `(0.0, 0.0, 0, 0)` before the first paint.
    pub fn layout_rect(&self) -> (f32, f32, u32, u32) {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        if let Some(canvas) = self.canvas.borrow().as_ref() {
            let r = canvas.get_bounding_client_rect();
            *self.layout_position.lock().unwrap() = (r.left() as f32, r.top() as f32);
        }
        let (x, y) = *self.layout_position.lock().unwrap();
        let (w, h) = *self.layout_size.lock().unwrap();
        (x, y, w, h)
    }

    /// Get a `Send + Sync` handle for registering GPU textures from background threads.
    ///
    /// This extracts the `Send`-able parts of `RenderSurfaceHandle` so a background
    /// renderer (e.g., a game engine on a worker thread) can call
    /// [`publish`](GpuTextureRegistrar::publish) or `set_texture_source`
    /// without holding the main-thread `Rc<RefCell<...>>` event handler field.
    #[cfg(feature = "gpu-renderer")]
    pub fn gpu_registrar(&self) -> GpuTextureRegistrar {
        GpuTextureRegistrar {
            texture_slot: self.texture_slot.shared(),
            needs_redraw: self.needs_redraw.clone(),
            layout_size: self.layout_size.clone(),
            surface_id: self.id,
            home: self.home,
            shared: self.shared.clone(),
        }
    }

    /// Get the underlying canvas element (web only).
    ///
    /// Returns `None` before the component is mounted in the DOM.
    ///
    /// For GPU rendering, create a WebGPU or WebGL context on this canvas
    /// **before** calling [`SurfaceWriter::submit_frame`]. The first
    /// `submit_frame` call lazily creates a 2D context for CPU blitting;
    /// if a GPU context already exists, CPU blitting is skipped and the
    /// user's GPU rendering takes over. The browser composites the canvas
    /// in DOM order — no rinch compositor involvement needed.
    ///
    /// Events, layout size, and the resize observer work regardless of
    /// which context type is used.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub fn canvas_element(&self) -> Option<web_sys::HtmlCanvasElement> {
        self.canvas.borrow().clone()
    }

    /// Set a per-frame render callback.
    ///
    /// The callback receives `(&SurfaceWriter, width, height)` and is invoked
    /// each animation frame. On desktop this happens in the paint cycle before
    /// frames are collected; on web it drives a `requestAnimationFrame` loop.
    ///
    /// Use this instead of spawning a thread — it works on both desktop and WASM.
    ///
    /// It runs while the surface's node is in the document of a window that
    /// paints: a `RenderSurface` component's element, or a named surface's
    /// `data-viewport` node (#2416). Not while that node is unmounted, nor
    /// while it has no size (`display: none`); `visibility: hidden` still runs
    /// it. Work that must go on whatever is shown (a simulation's tick) belongs
    /// outside the callback, in a timer or a thread; the callback draws. See
    /// the guide's *How often the render callback runs*.
    ///
    /// On the web, where the page goes on after a panic, a callback that panicked is
    /// started again by the next [`request_frame`](Self::request_frame), new size or
    /// mount if it is known to be an `Fn`: it changes what it captured only through a
    /// `Cell`, a `RefCell` or a signal, and was bound with `let` before this call (one
    /// written into the call is taken for an `FnMut`). Any other may have been left half
    /// changed: it is taken out, and the surface waits for another to be set. The same
    /// goes for the resize and the GPU render callback.
    pub fn set_render_callback(&self, callback: impl FnMut(&SurfaceWriter, u32, u32) + 'static) {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        self.runs_again.render(&callback);
        *self.render_callback.borrow_mut() = Some(Box::new(callback));

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        start_raf_loop(self.id, self.raf_running.clone());
    }

    /// Set a callback invoked whenever the surface's backing size changes.
    ///
    /// The size is reported in **physical pixels** (web: `CSS px ×
    /// devicePixelRatio`; desktop: `logical × scale_factor`), matching
    /// [`layout_size`](Self::layout_size). Use it to reconfigure a GPU
    /// (wgpu / WebGL) surface on resize — HiDPI-correct out of the box.
    ///
    /// The callback runs on the main thread. On web it fires once with the
    /// initial size shortly after mount (set it before/at mount to catch that
    /// first call), and again on every subsequent resize. Only one callback per
    /// surface.
    pub fn set_resize_callback(&self, callback: impl FnMut(u32, u32) + 'static) {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        self.runs_again.resize(&callback);
        *self.resize_callback.borrow_mut() = Some(Box::new(callback));
    }

    /// Choose how often the [render callback](Self::set_render_callback) runs,
    /// the same way on desktop and on the web (#1768).
    ///
    /// - `true` — **every frame**, for as long as the surface is mounted: on
    ///   desktop each callback asks the window for the next paint, on the web the
    ///   `requestAnimationFrame` loop keeps running. For a game in play, an
    ///   animation, a video.
    /// - `false` — **on demand**: the callback runs once when the surface first
    ///   has a size, again whenever its size changes, and once for each
    ///   [`request_frame`](Self::request_frame) (several requests before the next
    ///   frame are one frame). Nothing else runs it — not an unrelated repaint on
    ///   desktop, not a quiet animation frame on the web, whose loop stops.
    ///
    /// Until this is called the surface keeps each backend's original pacing:
    /// on desktop the callback runs whenever the window paints for any reason,
    /// on the web every animation frame. A surface drawing through its
    /// [GPU render callback](Self::set_gpu_render_callback) is on demand until
    /// this is called (#1768): a GPU frame always damages the surface's box,
    /// so running it at every paint would re-render it for a caret blink.
    pub fn set_continuous(&self, on: bool) {
        self.continuous.set(Some(on));
        if on {
            self.wake_for_frame();
        }
    }

    /// Ask for one more run of the [render callback](Self::set_render_callback),
    /// at the next frame. Callable from inside the callback itself, which is how
    /// an on-demand surface keeps going while it has something to animate.
    ///
    /// On desktop this asks the window for a paint (from inside a render
    /// callback, once the callbacks of this paint have run); on the web it starts
    /// the `requestAnimationFrame` loop if it has stopped. A request made while
    /// the surface is not mounted, or before it has a size, is kept and drawn
    /// once it is.
    pub fn request_frame(&self) {
        self.frame_requested.set(true);
        self.wake_for_frame();
    }

    /// Whether a `requestAnimationFrame` loop is driving this surface (web
    /// only). For tests of the loop's pacing.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    #[doc(hidden)]
    pub fn __render_loop_running(&self) -> bool {
        self.raf_running.get()
    }

    /// Give the mounted surface a fresh `<canvas>`, as the loss of its WebGPU
    /// device does (web only, #2813). For tests of the renewal without a GPU.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    #[doc(hidden)]
    pub fn __renew_canvas(&self) -> bool {
        renew_canvas(self)
    }

    /// Draw this surface with the GPU (#1768): `callback` is handed a
    /// [`GpuSurfaceFrame`] — a device, its queue and a target at the surface's size —
    /// each time the surface draws, paced like the
    /// [render callback](Self::set_render_callback) (`set_continuous`,
    /// `request_frame`).
    ///
    /// Desktop: the target is a texture on rinch's compositor device
    /// ([`gpu_handle`](crate::shell::desktop::gpu_handle)), reallocated when the
    /// surface's size changes, and the frame is drawn as the surface
    /// element's content, like an `<img>`: ancestor backgrounds are beneath it,
    /// later or higher content covers it, and every clip, rounded corner,
    /// opacity, transform and scroll offset around it applies. The window
    /// composites it outside the scene when it can, with the same pixels, so a
    /// new frame under a still UI renders no Vello (#1865). A frame
    /// is available only while a GPU renderer presents the window
    /// ([`gpu_frames_available`](Self::gpu_frames_available)): under the
    /// software renderer, and in an embedded context, the ordinary render
    /// callback runs instead if one is set — set both to have a fallback.
    ///
    /// Web (the `web-gpu` feature): the target is the `<canvas>`'s current
    /// texture at its device-pixel size (`layout_size()`, following the
    /// canvas's resizes), on the page's one WebGPU device, which rinch requests
    /// the first time a mounted surface with a GPU callback has a size
    /// (configure it, or hand over the app's own, with
    /// `rinch::web_gpu`). Requesting it is asynchronous: until it is
    /// ready the surface draws nothing, then `gpu_frames_available` turns
    /// `true` and it draws a frame. Where the browser has no WebGPU, the
    /// surface reports no GPU frames and the render callback runs instead, as
    /// under the desktop's software renderer. A lost device is requested again
    /// (a new [`generation`](GpuSurfaceFrame::generation)).
    ///
    /// Pacing is on demand unless [`set_continuous`](Self::set_continuous)
    /// says otherwise: a frame at the first size, at each new target size, and
    /// for each [`request_frame`](Self::request_frame).
    ///
    /// It runs only while the surface's node is in a painting window's
    /// document and has a size, as [`set_render_callback`](Self::set_render_callback)'s
    /// does: drive work that must go on regardless from outside it.
    ///
    /// Replaces any GPU render callback set before.
    #[cfg(surface_gpu)]
    pub fn set_gpu_render_callback(&self, callback: impl FnMut(&GpuSurfaceFrame<'_>) + 'static) {
        #[cfg(web_gpu)]
        self.runs_again.gpu_render(&callback);
        *self.gpu_render_callback.borrow_mut() = Some(Box::new(callback));
        self.frame_requested.set(true);
        self.wake_for_frame();
    }

    /// Whether this surface's [GPU render callback](Self::set_gpu_render_callback)
    /// can be run: on desktop a GPU renderer presents the window and its device
    /// is shared, known once the window exists (`false` before, under the
    /// software renderer and in an embedded context); on the web the page's
    /// WebGPU device is ready (`false` before it arrives, and for good where
    /// the browser has none).
    #[cfg(surface_gpu)]
    pub fn gpu_frames_available(&self) -> bool {
        #[cfg(feature = "gpu-renderer")]
        let available = gpu_frame_device().is_some();
        #[cfg(not(feature = "gpu-renderer"))]
        let available = crate::web_gpu::device_ready();
        available
    }

    /// Get a frame scheduled: desktop asks the window for a paint (suppressed
    /// inside the callbacks, which ask afterwards), the web starts the loop.
    fn wake_for_frame(&self) {
        #[cfg(feature = "windowing")]
        request_repaint(self.id, self.home);
        // Inside a callback its cell is borrowed, and the loop that is running
        // it reads the request when the callback returns.
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        if self.frame_callbacks() == Some(true) && is_registered(self.id) {
            start_raf_loop(self.id, self.raf_running.clone());
        }
    }

    /// Whether the surface has a render callback or a GPU render callback
    /// (web): `None` while one of them is running, when its cell is borrowed.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(super) fn frame_callbacks(&self) -> Option<bool> {
        let cpu = self.render_callback.try_borrow().ok()?.is_some();
        #[cfg(web_gpu)]
        let gpu = self.gpu_render_callback.try_borrow().ok()?.is_some();
        #[cfg(not(web_gpu))]
        let gpu = false;
        Some(cpu || gpu)
    }

    /// Whether the surface draws on demand on the web: asked to, or (unset)
    /// drawing through its GPU render callback, whose unset pacing is on
    /// demand as on desktop.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(super) fn draws_on_demand(&self) -> bool {
        match self.continuous.get() {
            Some(on) => !on,
            #[cfg(web_gpu)]
            None => self
                .gpu_render_callback
                .try_borrow()
                .is_ok_and(|cb| cb.is_some()),
            #[cfg(not(web_gpu))]
            None => false,
        }
    }
}

/// Whether a surface's render callback runs this frame (#1768): always, unless
/// the surface is on demand and has no frame requested.
pub(super) fn draws_this_frame(continuous: Option<bool>, requested: bool) -> bool {
    continuous != Some(false) || requested
}

/// Whether a surface whose callback just ran wants the frame after: a
/// continuous surface always, any surface when the callback asked for one.
/// The original pacing (`None`) asks for none on desktop; the web's loop keeps
/// running for it on its own.
pub(super) fn wants_next_frame(continuous: Option<bool>, requested_since: bool) -> bool {
    continuous == Some(true) || requested_since
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn is_registered(id: usize) -> bool {
    SURFACE_REGISTRY.with(|reg| reg.borrow().iter().any(|s| s.id == id))
}
