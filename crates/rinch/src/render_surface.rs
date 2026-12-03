//! Embed external renderers into the rinch layout.
//!
//! `RenderSurface` lets you feed raw RGBA pixels from any source (game engine,
//! terminal emulator, video decoder, custom GPU renderer) into a rinch layout.
//! On desktop, rinch composites the pixels via a hole-punch + WGSL compositor.
//! On web, a native `<canvas>` element is used and the browser handles compositing.
//!
//! # CPU Pixel Rendering
//!
//! ```ignore
//! use rinch::prelude::*;
//! use rinch::render_surface::*;
//!
//! let surface = create_render_surface();
//!
//! // Receive mouse/keyboard events (main thread)
//! surface.set_event_handler(move |event| match event {
//!     SurfaceEvent::MouseDown { x, y, .. } => { /* local coords */ },
//!     _ => {}
//! });
//!
//! // Writer is Send + Sync + Clone — use from any thread
//! let writer = surface.writer();
//! std::thread::spawn(move || {
//!     loop {
//!         let pixels = my_render();
//!         writer.submit_frame(&pixels, 640, 480);
//!     }
//! });
//!
//! rsx! {
//!     div { style: "width: 640px; height: 480px;",
//!         RenderSurface { surface: surface }
//!     }
//! }
//! ```
//!
//! # GPU Rendering
//!
//! On **desktop**, use [`RenderSurfaceHandle::set_texture_source`] or
//! [`GpuTextureRegistrar`] to register a wgpu texture for zero-copy compositing.
//!
//! On **both**, [`RenderSurfaceHandle::set_gpu_render_callback`] hands a
//! callback a device and a target at the surface's size each frame (#1768): on
//! desktop rinch's compositor device, on the web (the `web-gpu` feature) the
//! page's WebGPU device and the canvas's current texture.
//!
//! On **web** without it, call `RenderSurfaceHandle::canvas_element` to get the underlying
//! `<canvas>` and create a WebGPU or WebGL context on it. The 2D context for CPU
//! blitting is created lazily on the first [`SurfaceWriter::submit_frame`] call,
//! so creating a GPU context first prevents it from being claimed. Events, layout
//! size, and resize observation work regardless of context type.

// `Cell` is used in every configuration since the handle's pointer-events flag;
// before that a host build with neither `desktop` nor wasm warned on it.
use std::cell::Cell;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rinch_core::Component;
use rinch_core::dom::{NodeHandle, RenderScope};

// ── Direct redraw callback ──────────────────────────────────────────────────

/// A window's direct redraw (`window.request_redraw()`), with the window it
/// is (`None` the main window, `Some(doc)` another, #2416).
#[cfg(feature = "windowing")]
type WindowRedraw = (Option<u64>, Arc<dyn Fn() + Send + Sync>);

/// Each window's callback that calls its `window.request_redraw()` directly.
///
/// Updated by the runtime whenever a window is (re)created. This lets render
/// surfaces trigger a repaint from any thread without routing through the
/// event loop queue, eliminating the extra event-loop iteration of latency.
#[cfg(feature = "windowing")]
static REDRAW_CALLBACKS: Mutex<Vec<WindowRedraw>> = Mutex::new(Vec::new());

/// Which window shows each surface, as that window's last paint found it
/// (#2416): what a surface's wake, from any thread, redraws. A surface no
/// window has shown wakes the main window.
#[cfg(feature = "windowing")]
static SURFACE_WINDOWS: Mutex<Vec<(usize, Option<u64>)>> = Mutex::new(Vec::new());

/// Register `window`'s direct redraw callback. Called by the runtime on window
/// create.
#[cfg(feature = "windowing")]
pub(crate) fn set_redraw_callback(window: Option<u64>, cb: Arc<dyn Fn() + Send + Sync>) {
    let mut callbacks = REDRAW_CALLBACKS.lock().unwrap();
    callbacks.retain(|(w, _)| *w != window);
    callbacks.push((window, cb));
}

/// Clear `window`'s redraw callback (e.g., when the window is hidden or
/// destroyed).
#[cfg(feature = "windowing")]
pub(crate) fn clear_redraw_callback(window: Option<u64>) {
    REDRAW_CALLBACKS
        .lock()
        .unwrap()
        .retain(|(w, _)| *w != window);
}

/// `window` shows the surfaces `ids` (its paint's [`RinchApp::window_surface_ids`](crate::app::RinchApp::window_surface_ids)),
/// and no longer any it showed before.
#[cfg(feature = "windowing")]
pub(crate) fn note_window_surfaces(window: Option<u64>, ids: &[usize]) {
    let shared: Vec<(usize, Option<u64>)> = {
        let mut shown = SURFACE_WINDOWS.lock().unwrap();
        let shared = shown
            .iter()
            .filter(|&&(id, w)| w != window && ids.contains(&id))
            .copied()
            .collect();
        shown.retain(|&(id, w)| w != window && !ids.contains(&id));
        shown.extend(ids.iter().map(|&id| (id, window)));
        shared
    };
    if !shared.is_empty() {
        warn_viewports_in_two_windows(window, &shared);
    }
}

/// A named viewport this window's paint shows that another window's last
/// paint showed too: a viewport name names one surface in the whole app, so
/// both windows lay out and draw the one surface (#2416). Warned once per
/// surface. A surface moved from one window to another can be warned of
/// once, before the window it left paints again.
#[cfg(feature = "windowing")]
fn warn_viewports_in_two_windows(window: Option<u64>, shared: &[(usize, Option<u64>)]) {
    let names: Vec<(usize, String)> = viewport_surfaces();
    for &(id, other) in shared {
        let Some((_, name)) = names.iter().find(|(n, _)| *n == id) else {
            continue; // a component surface: its element is in one document
        };
        let first = {
            let mut warned = VIEWPORTS_WARNED.lock().unwrap();
            let first = !warned.contains(&id);
            if first {
                warned.push(id);
            }
            first
        };
        if first {
            tracing::warn!(
                "the viewport \"{name}\" is laid out by two windows, {} and {}: a viewport \
                 name names one surface in the whole app, so both lay out and draw that one \
                 surface. Give each window's viewports their own names.",
                crate::window_handle::describe(other),
                crate::window_handle::describe(window),
            );
        }
    }
}

/// The named surfaces [`warn_viewports_in_two_windows`] has warned of, while
/// they are registered (`unregister_render_surface` drops one).
#[cfg(feature = "windowing")]
static VIEWPORTS_WARNED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Whether the viewport-in-two-windows warning was given for surface `id`.
#[cfg(all(test, feature = "windowing"))]
pub(crate) fn viewport_in_two_windows_warned(id: usize) -> bool {
    VIEWPORTS_WARNED.lock().unwrap().contains(&id)
}

/// `window` is gone: it shows no surface and has no redraw callback, so a
/// surface it showed wakes as one no window has shown.
#[cfg(feature = "windowing")]
pub(crate) fn forget_window_surfaces(window: Option<u64>) {
    note_window_surfaces(window, &[]);
    clear_redraw_callback(window);
}

/// The window whose last paint showed surface `surface`, `None` when no
/// window's has.
#[cfg(feature = "windowing")]
fn window_of_surface(surface: usize) -> Option<Option<u64>> {
    SURFACE_WINDOWS
        .lock()
        .unwrap()
        .iter()
        .find(|&&(id, _)| id == surface)
        .map(|&(_, w)| w)
}

/// Request a repaint of the window that shows `surface`, directly, bypassing
/// the event loop queue.
#[cfg(feature = "windowing")]
fn request_repaint(surface: usize) {
    // Suppress during invoke_render_callbacks — the paint cycle is already
    // in progress, so requesting another redraw would create an infinite loop.
    if IN_RENDER_CALLBACK.with(|f| f.get()) {
        return;
    }
    // A surface no window has shown yet wakes the main window. One a window
    // shows wakes that window only: none while it is hidden (no callback),
    // as a hidden window paints nothing.
    let window = window_of_surface(surface).unwrap_or(None);
    let callback = REDRAW_CALLBACKS
        .lock()
        .unwrap()
        .iter()
        .find(|(w, _)| *w == window)
        .map(|(_, cb)| cb.clone());
    // Called outside the lock: a redraw can re-enter the registry.
    if let Some(cb) = callback {
        cb();
    }
}

#[cfg(feature = "windowing")]
thread_local! {
    /// Guard flag: true while `invoke_render_callbacks` is running.
    static IN_RENDER_CALLBACK: Cell<bool> = const { Cell::new(false) };
}

// ── TextureSource (desktop only) ────────────────────────────────────────────

/// A GPU texture source for compositing or readback.
///
/// When set on a [`RenderSurfaceHandle`], the runtime reads this texture
/// each frame. For inline-paint surfaces (RenderSurface), the texture is
/// read back to CPU pixels for inline painting. The texture must be created
/// on the same wgpu Device (available via [`super::shell::desktop::gpu_handle`]).
#[cfg(feature = "gpu-renderer")]
pub struct TextureSource {
    /// The underlying texture (needed for GPU→CPU readback).
    pub texture: wgpu::Texture,
    /// The texture view (used by the compositor for video/GameViewport).
    pub view: wgpu::TextureView,
    /// Texture width in pixels.
    pub width: u32,
    /// Texture height in pixels.
    pub height: u32,
    /// The shared device's [generation](crate::shell::desktop::gpu_generation)
    /// the texture was made on (#1788): a texture of a device that has been
    /// replaced is dropped wherever it would be used.
    pub(crate) generation: u64,
}

/// Whether a GPU resource made on the shared device of `generation` (#1788)
/// may still be used: the device it was made on is the current one. `0`, a
/// resource made before rinch published any device (an app's own
/// [`App::external_gpu`](crate::App::external_gpu) device, at startup), is
/// on the first device.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn made_on_current_device(generation: u64) -> bool {
    let current = crate::shell::desktop::gpu_generation();
    generation == current || (generation == 0 && current <= 1)
}

/// A surface's registered texture, with one made on a device that has been
/// replaced dropped first (#1788): a render thread may register a texture of
/// the old device after `forget_gpu_device` cleared the slot, and a surface
/// unmounted during the replacement was never cleared.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn live_texture_source(
    slot: &Mutex<Option<TextureSource>>,
) -> std::sync::MutexGuard<'_, Option<TextureSource>> {
    let mut source = slot.lock().unwrap();
    if source
        .as_ref()
        .is_some_and(|ts| !made_on_current_device(ts.generation))
    {
        tracing::debug!("rinch: a texture registered on a replaced GPU device is dropped");
        *source = None;
    }
    source
}

/// One frame of a surface's [GPU render callback](RenderSurfaceHandle::set_gpu_render_callback)
/// (#1768): the device to draw with and the target to draw this surface's frame into.
///
/// On desktop the target is a texture rinch allocates on its own device at the
/// surface's size, and the frame is drawn **in the scene** as the surface
/// element's content, like an image. On the web (the `web-gpu` feature) it is
/// the surface's `<canvas>`'s current texture, on the page's WebGPU device
/// (`rinch::web_gpu`), and the browser composites the canvas with
/// the page. On both, draw into it with `queue.submit` before the callback
/// returns; the texture is valid only during the callback. Its colour values
/// are drawn as premultiplied alpha, so clear an opaque viewport to an opaque
/// colour; they are sRGB-encoded bytes (`format` is a non-sRGB format): for
/// linear-light blending create a view of `texture` with the matching `…Srgb`
/// format, which the texture allows. The texture can also be sampled, copied
/// from and copied into (`TEXTURE_BINDING | COPY_SRC | COPY_DST`) on both.
#[cfg(surface_gpu)]
#[non_exhaustive]
pub struct GpuSurfaceFrame<'a> {
    /// The device the target lives on.
    pub device: &'a wgpu::Device,
    /// The device's queue.
    pub queue: &'a wgpu::Queue,
    /// The texture behind `target`.
    pub texture: &'a wgpu::Texture,
    /// The view to render this frame into.
    pub target: &'a wgpu::TextureView,
    /// `target`'s format. Build pipelines for this format: `Rgba8Unorm` on
    /// desktop ([`DESKTOP_GPU_FRAME_FORMAT`]); on the web the browser's
    /// preferred canvas format, `Bgra8Unorm` or `Rgba8Unorm`.
    pub format: wgpu::TextureFormat,
    /// The target's size in physical pixels: `layout_size()`, scaled down
    /// (aspect kept) when that is past the device's `max_texture_dimension_2d`;
    /// the scene (desktop) or the browser (web) scales the frame up into the
    /// surface's box.
    pub size: (u32, u32),
    /// Changes when the device is new: rebuild every pipeline, buffer and
    /// texture made on the previous one. On desktop it is the device's
    /// [`GpuHandle::generation`](crate::shell::desktop::GpuHandle::generation),
    /// which moves on when rinch replaces a lost device (#1788); `target` is
    /// then a new texture on the new device. On the web it moves when rinch
    /// requests a new device after a loss, or the app hands over another
    /// (`rinch::web_gpu`).
    pub generation: u64,
}

/// The format of the texture a desktop GPU render callback draws into.
#[cfg(surface_gpu)]
pub const DESKTOP_GPU_FRAME_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A GPU render callback, as stored on the handle.
#[cfg(surface_gpu)]
type GpuRenderCallback = Box<dyn FnMut(&GpuSurfaceFrame<'_>)>;

// ── Surface ID counter ───────────────────────────────────────────────────────

static NEXT_SURFACE_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

fn next_surface_id() -> usize {
    NEXT_SURFACE_ID.fetch_add(1, Ordering::Relaxed)
}

// ── SurfaceEvent ─────────────────────────────────────────────────────────────

/// Events dispatched to a render surface's event handler.
///
/// Coordinates are in logical pixels relative to the surface's top-left corner.
///
/// **A press keeps the pointer.** From a press on the surface until the
/// release of the button that started it, that pointer's moves and releases
/// go to the surface, wherever it is (coordinates then fall outside
/// `0..width`, `0..height`), and the surface hears no `MouseLeave` /
/// `MouseEnter` until then; a press or release of another button meanwhile
/// (a chord) is the surface's too and ends nothing. That is the browser's
/// pointer capture, which the web backend takes on every press. The desktop
/// runtime routes the surface's events the same way, but the document's DOM
/// hover (`:hover`, `onmouseenter`/`onmouseleave`) and the cursor still
/// follow the element under the pointer meanwhile.
///
/// A press whose release never arrives ends without one: the surface hears
/// `PointerCancel` (with pointer events) or a `MouseUp` where the cursor is
/// (without). On desktop that happens when the window loses focus, when the
/// same pointer presses the left button again, and on a platform
/// `PointerCancel`; on the web, when the surface's canvas is renewed after its
/// WebGPU device is lost for good. A surface that unmounts just stops holding it.
///
/// **Pointer events are opt-in.** A surface that calls
/// [`RenderSurfaceHandle::set_pointer_events`] hears presses, moves and
/// releases as [`PointerDown`](Self::PointerDown) /
/// [`PointerMove`](Self::PointerMove) / [`PointerUp`](Self::PointerUp) /
/// [`PointerCancel`](Self::PointerCancel), which say which device and how
/// hard ([`SurfacePointer`]), **instead of** `MouseDown` / `MouseMove` /
/// `MouseUp`, plus [`Pinch`](Self::Pinch). Every other surface hears exactly
/// what it always did, whatever the device.
#[derive(Debug, Clone)]
pub enum SurfaceEvent {
    /// Mouse button pressed inside the surface.
    MouseDown {
        x: f32,
        y: f32,
        button: SurfaceMouseButton,
    },
    /// Mouse moved over the surface.
    MouseMove { x: f32, y: f32 },
    /// Mouse button released.
    MouseUp {
        x: f32,
        y: f32,
        button: SurfaceMouseButton,
    },
    /// Mouse wheel scrolled over the surface.
    MouseWheel {
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
    },
    /// Key pressed while the surface is focused.
    KeyDown(SurfaceKeyData),
    /// Key released while the surface is focused.
    KeyUp(SurfaceKeyData),
    /// Text input while the surface is focused.
    TextInput(String),
    /// Mouse cursor entered the surface bounds.
    MouseEnter { x: f32, y: f32 },
    /// Mouse cursor left the surface bounds.
    MouseLeave,
    /// The surface gained keyboard focus.
    FocusGained,
    /// The surface lost keyboard focus.
    FocusLost,

    // ── Drag-and-drop events ─────────────────────────────────────────
    // Fired when a DOM drag (from a `draggable="true"` element) interacts
    // with this surface. Access the dragged data via your `DragContext<T>`.
    /// A drag entered the surface bounds.
    DragEnter { x: f32, y: f32 },
    /// A drag is moving over the surface (fires every mouse move).
    DragOver { x: f32, y: f32 },
    /// A drag left the surface bounds.
    DragLeave,
    /// A drag was dropped on the surface.
    Drop { x: f32, y: f32 },

    // ── Pointer events (opt-in: `RenderSurfaceHandle::set_pointer_events`) ──
    /// A mouse button, pen tip or finger went down on the surface.
    PointerDown {
        x: f32,
        y: f32,
        /// The button; a pen tip or a finger is `Left`, a pen's barrel
        /// button `Right`.
        button: SurfaceMouseButton,
        pointer: SurfacePointer,
    },
    /// A pointer moved over the surface, or anywhere while it holds a press
    /// that started on it (see the capture note above). Also sent when only
    /// the pressure changed.
    PointerMove {
        x: f32,
        y: f32,
        pointer: SurfacePointer,
    },
    /// A press that started on the surface ended.
    PointerUp {
        x: f32,
        y: f32,
        button: SurfaceMouseButton,
        pointer: SurfacePointer,
    },
    /// The platform took a pressed pointer away (a touch the system
    /// cancelled, a palm rejected): end what the press was doing, as if it
    /// had not happened if that is possible. No `PointerUp` follows.
    PointerCancel { pointer: SurfacePointer },
    /// A zoom gesture, about `(x, y)`: two touches spreading or closing, a
    /// trackpad pinch, or Ctrl+wheel (what a browser turns a trackpad pinch
    /// into). `scale` multiplies the zoom: above 1 is in, below 1 is out, one
    /// event's factor relative to the last. A two-touch pinch still sends
    /// each touch's `PointerMove`; an app that pinches ignores them while
    /// two touches are down.
    Pinch { x: f32, y: f32, scale: f32 },
    /// Raw relative pointer motion while this surface holds the pointer lock
    /// ([`RenderSurfaceHandle::request_pointer_lock`]): one step of the
    /// mouse's motion, unclamped at the window's or the screen's edge, in the
    /// platform's units — see [`on_pointer_motion`](crate::window::on_pointer_motion).
    /// Only the surface holding a granted lock hears it.
    PointerMotion { dx: f32, dy: f32 },
}

/// Mouse button identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceMouseButton {
    Left,
    Right,
    Middle,
}

#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
impl SurfaceMouseButton {
    /// Convert from platform MouseButton.
    pub fn from_platform(button: rinch_platform::MouseButton) -> Self {
        match button {
            rinch_platform::MouseButton::Left => Self::Left,
            rinch_platform::MouseButton::Right => Self::Right,
            rinch_platform::MouseButton::Middle => Self::Middle,
        }
    }
}

// ── Pointer events (opt-in) ──────────────────────────────────────────────────

/// What kind of device a pointer event came from — see
/// [`RenderSurfaceHandle::set_pointer_events`].
///
/// `#[non_exhaustive]`: a kind can be added without breaking an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SurfacePointerKind {
    /// A mouse, or a touchpad driving the cursor.
    Mouse,
    /// A pen or stylus tip (a tablet tool on desktop, `pointerType == "pen"`
    /// in the browser).
    Pen,
    /// A pen held the other way round (the eraser end), where the platform
    /// says so: a tablet tool of kind eraser on desktop, a pen whose
    /// `buttons` has the eraser bit (32) in the browser.
    Eraser,
    /// A finger on a touch screen.
    Touch,
    /// A pointer the platform did not describe.
    Unknown,
}

/// The pointer a [`SurfaceEvent::PointerDown`] / `PointerMove` / `PointerUp`
/// / `PointerCancel` came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfacePointer {
    /// Which pointer: stable from its down to its up, unique among the
    /// pointers down at once (two fingers are two ids). Compare for equality
    /// only. On desktop (and Android and embed, where every pointer is the
    /// mouse) the mouse is `1`; in the browser it is the event's
    /// `pointerId`, whose value for a mouse differs between engines.
    pub id: u64,
    /// The device.
    pub kind: SurfacePointerKind,
    /// How hard it presses, `0.0..=1.0`. A device that cannot tell reports
    /// `0.5` while a button or contact is down and `0.0` otherwise, the
    /// Pointer Events rule (a mouse always, a touch screen without force
    /// sensing).
    pub pressure: f32,
    /// The pointer a single-pointer app follows: the mouse, the first finger
    /// down, a pen.
    pub primary: bool,
}

impl SurfacePointer {
    /// The mouse, with `pressure` per the Pointer Events rule for a button
    /// down (`0.5`) or up (`0.0`).
    pub const fn mouse(down: bool) -> Self {
        Self {
            id: 1,
            kind: SurfacePointerKind::Mouse,
            pressure: if down { 0.5 } else { 0.0 },
            primary: true,
        }
    }
}

/// Where a pointer is in its press, for [`dispatch_surface_pointer`].
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointerPhase {
    Down(SurfaceMouseButton),
    Move,
    Up(SurfaceMouseButton),
}

/// Two touches on one surface turned into a scale factor: the distance
/// between them now over the distance at the last report.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
#[derive(Debug, Default)]
pub(crate) struct PinchTracker {
    /// The touches down, `(pointer id, x, y)`, in the order they came down.
    touches: Vec<(u64, f32, f32)>,
    /// The distance between the first two at the last report (or when the
    /// second came down).
    last: Option<f32>,
}

#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
impl PinchTracker {
    fn spread(&self) -> Option<(f32, f32, f32)> {
        let [(_, ax, ay), (_, bx, by), ..] = self.touches[..] else {
            return None;
        };
        let d = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
        Some(((ax + bx) / 2.0, (ay + by) / 2.0, d))
    }

    /// A touch came down at `(x, y)`.
    pub(crate) fn down(&mut self, id: u64, x: f32, y: f32) {
        self.touches.retain(|t| t.0 != id);
        self.touches.push((id, x, y));
        self.last = self.spread().map(|s| s.2);
    }

    /// A touch was lifted or cancelled.
    pub(crate) fn up(&mut self, id: u64) {
        self.touches.retain(|t| t.0 != id);
        self.last = self.spread().map(|s| s.2);
    }

    /// A touch moved: the pinch it makes, as `(centre x, centre y, scale)`,
    /// when the distance between the first two touches down changed. A third
    /// touch is in no pinch: moving it leaves that distance as it was (`last`
    /// is always the current spread between moves, which every `down`, `up`
    /// and `moved` keeps true), so it reports nothing without a check of its
    /// own.
    pub(crate) fn moved(&mut self, id: u64, x: f32, y: f32) -> Option<(f32, f32, f32)> {
        let i = self.touches.iter().position(|t| t.0 == id)?;
        self.touches[i] = (id, x, y);
        let (cx, cy, d) = self.spread()?;
        let last = self.last.replace(d)?;
        (last > 0.0 && d > 0.0 && d != last).then(|| (cx, cy, d / last))
    }
}

/// Keyboard event data for render surfaces.
#[derive(Debug, Clone)]
pub struct SurfaceKeyData {
    /// The logical key value, spelled like `KeyboardEvent.key` on both
    /// backends (e.g., "a", "Enter", "Backspace", and `" "` for the space bar).
    pub key: String,
    /// The physical key code (e.g., "KeyA", "Enter", "Space").
    pub code: String,
    /// Whether Ctrl/Cmd is pressed.
    pub ctrl: bool,
    /// Whether Shift is pressed.
    pub shift: bool,
    /// Whether Alt is pressed.
    pub alt: bool,
    /// Whether Meta/Super is pressed.
    pub meta: bool,
}

// ── SurfaceBuffer ────────────────────────────────────────────────────────────

/// Shared pixel buffer between the writer thread and the main thread.
pub(crate) struct SurfaceBuffer {
    /// Shared with whatever paint was handed it (`SurfacePixelData::data`),
    /// so collecting a frame copies nothing; `submit_frame` writes in place
    /// when nothing else holds it and allocates a fresh buffer when a paint
    /// still does.
    pixels: Arc<Vec<u8>>,
    width: u32,
    height: u32,
    /// Every alpha in `pixels` is 255. Found by `submit_frame` on the thread
    /// that submits, so the UI thread neither scans nor premultiplies an
    /// opaque frame (#361).
    opaque: bool,
}

// ── SurfaceWriter ────────────────────────────────────────────────────────────

/// Write handle for submitting frames from any thread.
///
/// This is `Send + Sync + Clone` so it can be sent to render threads,
/// worker pools, or async runtimes.
#[derive(Clone)]
pub struct SurfaceWriter {
    buffer: Arc<Mutex<SurfaceBuffer>>,
    needs_redraw: Arc<AtomicBool>,
    #[cfg_attr(
        not(any(
            feature = "windowing",
            all(target_arch = "wasm32", target_os = "unknown")
        )),
        allow(dead_code)
    )]
    surface_id: usize,
}

impl SurfaceWriter {
    /// Submit a new RGBA frame. Non-blocking (locks a mutex briefly).
    ///
    /// `pixels` must be `width * height * 4` bytes of RGBA8 data.
    /// Wakes the event loop so the frame is composited on the next paint.
    pub fn submit_frame(&self, pixels: &[u8], width: u32, height: u32) {
        debug_assert_eq!(
            pixels.len(),
            (width * height * 4) as usize,
            "pixel buffer size mismatch: expected {}x{}x4={}, got {}",
            width,
            height,
            width * height * 4,
            pixels.len()
        );

        // Scanned here, before the lock and on the submitting thread: a
        // producer's frame is usually opaque, and knowing it lets the software
        // painter skip the premultiply — and, at the viewport's own size, copy
        // rows instead of sampling (#361).
        let opaque = pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
        {
            let mut buf = self.buffer.lock().unwrap();
            match Arc::get_mut(&mut buf.pixels) {
                Some(own) => {
                    own.clear();
                    own.extend_from_slice(pixels);
                }
                None => buf.pixels = Arc::new(pixels.to_vec()),
            }
            buf.width = width;
            buf.height = height;
            buf.opaque = opaque;
        }

        self.needs_redraw.store(true, Ordering::Release);

        #[cfg(feature = "windowing")]
        {
            // Request a repaint directly — calls window.request_redraw() without
            // routing through the event loop queue. This eliminates a full
            // event-loop round-trip of latency for high-performance surfaces.
            request_repaint(self.surface_id);
        }

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            web_blit_surface(self.surface_id, &self.buffer);
        }
    }
}

// ── RenderSurfaceHandle ──────────────────────────────────────────────────────

/// Main-thread handle for a render surface.
///
/// Create with [`create_render_surface`]. Use [`writer`](Self::writer) to get
/// a thread-safe writer, and pass the handle to the [`RenderSurface`] component.
#[derive(Clone)]
pub struct RenderSurfaceHandle {
    /// Unique surface ID.
    pub(crate) id: usize,
    /// Shared pixel buffer (CPU path).
    pub(crate) buffer: Arc<Mutex<SurfaceBuffer>>,
    /// GPU texture source for zero-copy compositing (replaces pixel path when set).
    #[cfg(feature = "gpu-renderer")]
    pub(crate) texture_source: Arc<Mutex<Option<TextureSource>>>,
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
    /// never the app's `texture_source`, so the two APIs cannot mix up their
    /// textures (review of #1861).
    #[cfg(feature = "gpu-renderer")]
    pub(crate) gpu_target: std::rc::Rc<RefCell<Option<GpuTarget>>>,
    /// The GPU render callback drew since the last
    /// [`collect_gpu_surface_frames`].
    #[cfg(feature = "gpu-renderer")]
    pub(crate) gpu_frame_fresh: std::rc::Rc<Cell<bool>>,
    /// Web teardown state — the `ResizeObserver` and canvas event listeners, kept
    /// alive here (not leaked) so they can be disconnected/removed on unmount.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) web_cleanup: std::rc::Rc<RefCell<Option<WebSurfaceCleanup>>>,
    /// Whether a `requestAnimationFrame` loop is currently driving this surface's
    /// render callback (web only). Prevents double-starting a loop and lets a
    /// remount restart one after the previous loop self-terminated on unmount.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) raf_running: std::rc::Rc<Cell<bool>>,
}

impl RenderSurfaceHandle {
    /// Get a thread-safe writer for submitting frames.
    pub fn writer(&self) -> SurfaceWriter {
        SurfaceWriter {
            buffer: self.buffer.clone(),
            needs_redraw: self.needs_redraw.clone(),
            surface_id: self.id,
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
    /// created on the shared wgpu Device (via [`super::shell::desktop::gpu_handle`]).
    ///
    /// Call this once at init and again whenever the texture is recreated
    /// (e.g., on viewport resize).
    ///
    /// The texture is taken as made on the device
    /// [`gpu_handle`](super::shell::desktop::gpu_handle) hands out now. After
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
        *self.texture_source.lock().unwrap() = Some(TextureSource {
            texture,
            view,
            width,
            height,
            generation: crate::shell::desktop::gpu_generation(),
        });
        self.needs_redraw.store(true, Ordering::Release);
        request_repaint(self.id);
    }

    /// Check if this surface has a GPU texture source set.
    #[cfg(feature = "gpu-renderer")]
    pub fn has_texture_source(&self) -> bool {
        live_texture_source(&self.texture_source).is_some()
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
    /// renderer (e.g., a game engine on a worker thread) can call `set_texture_source`
    /// without holding the main-thread `Rc<RefCell<...>>` event handler field.
    #[cfg(feature = "gpu-renderer")]
    pub fn gpu_registrar(&self) -> GpuTextureRegistrar {
        GpuTextureRegistrar {
            texture_source: self.texture_source.clone(),
            needs_redraw: self.needs_redraw.clone(),
            layout_size: self.layout_size.clone(),
            surface_id: self.id,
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
    pub fn set_render_callback(&self, callback: impl FnMut(&SurfaceWriter, u32, u32) + 'static) {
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
        request_repaint(self.id);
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
    fn frame_callbacks(&self) -> Option<bool> {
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
    fn draws_on_demand(&self) -> bool {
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
fn draws_this_frame(continuous: Option<bool>, requested: bool) -> bool {
    continuous != Some(false) || requested
}

/// Whether a surface whose callback just ran wants the frame after: a
/// continuous surface always, any surface when the callback asked for one.
/// The original pacing (`None`) asks for none on desktop; the web's loop keeps
/// running for it on its own.
fn wants_next_frame(continuous: Option<bool>, requested_since: bool) -> bool {
    continuous == Some(true) || requested_since
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn is_registered(id: usize) -> bool {
    SURFACE_REGISTRY.with(|reg| reg.borrow().iter().any(|s| s.id == id))
}

// ── GpuTextureRegistrar (desktop only) ──────────────────────────────────────

/// A `Send + Sync` handle for registering GPU textures on a render surface from
/// a background thread.
///
/// Obtained via [`RenderSurfaceHandle::gpu_registrar`]. Wraps only the thread-safe
/// `Arc<Mutex<>>` fields — the main-thread `Rc` event handler is excluded.
#[cfg(feature = "gpu-renderer")]
#[derive(Clone)]
pub struct GpuTextureRegistrar {
    /// GPU texture source for zero-copy compositing.
    texture_source: Arc<Mutex<Option<TextureSource>>>,
    /// Dirty flag — set to wake the compositor.
    needs_redraw: Arc<AtomicBool>,
    /// Layout size in physical pixels, updated by compositor.
    layout_size: Arc<Mutex<(u32, u32)>>,
    /// The surface's id: which window a wake redraws (#2416).
    surface_id: usize,
}

#[cfg(feature = "gpu-renderer")]
impl GpuTextureRegistrar {
    /// Register a GPU texture as the frame source.
    ///
    /// Safe to call from any thread. Requests a repaint directly.
    ///
    /// The texture is taken as made on the device
    /// [`gpu_handle`](crate::shell::desktop::gpu_handle) hands out at the
    /// call. A render thread that made it from a [`GpuHandle`](crate::shell::desktop::GpuHandle)
    /// it held for a while uses [`Self::set_texture_source_on`] instead, so a
    /// texture of a device replaced meanwhile (#1788) is dropped, not drawn
    /// on the new one.
    pub fn set_texture_source(
        &self,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        width: u32,
        height: u32,
    ) {
        self.set_texture_source_on(
            crate::shell::desktop::gpu_generation(),
            texture,
            view,
            width,
            height,
        );
    }

    /// [`Self::set_texture_source`] for a texture made on the device of
    /// `generation`: the [`GpuHandle::generation`](crate::shell::desktop::GpuHandle::generation)
    /// of the handle the thread made it with (#1788). A texture of a device
    /// that has been replaced is dropped (here, or when the surface is next
    /// drawn, should the device be replaced in between); register one made
    /// on the new device once [`gpu_handle`](crate::shell::desktop::gpu_handle)
    /// has it. Answers whether the texture was registered.
    pub fn set_texture_source_on(
        &self,
        generation: u64,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        width: u32,
        height: u32,
    ) -> bool {
        if !made_on_current_device(generation) {
            tracing::debug!(
                "rinch: a texture made on a replaced GPU device (generation {generation}) \
                 is not registered"
            );
            return false;
        }
        *self.texture_source.lock().unwrap() = Some(TextureSource {
            texture,
            view,
            width,
            height,
            generation,
        });
        self.needs_redraw.store(true, Ordering::Release);
        request_repaint(self.surface_id);
        true
    }

    /// Signal the compositor that the texture content has been updated.
    ///
    /// Call this after each frame render. The engine writes new content to the
    /// same `TextureView` every frame — this calls `window.request_redraw()`
    /// directly without routing through the event loop queue.
    pub fn notify_frame_ready(&self) {
        self.needs_redraw.store(true, Ordering::Release);
        request_repaint(self.surface_id);
    }

    /// Get the current layout size in physical pixels.
    ///
    /// Updated by the compositor each frame. Returns `(0, 0)` before
    /// the first paint.
    pub fn layout_size(&self) -> (u32, u32) {
        *self.layout_size.lock().unwrap()
    }
}

// ── Bound elements (#2219) ───────────────────────────────────────────────────

/// A handle's element slot, shared by its clones (see the `element` field).
pub(crate) struct SurfaceElement {
    id: usize,
    /// The element the mounted `RenderSurface` component made.
    pub(crate) mounted: RefCell<Option<NodeHandle>>,
}

impl Drop for SurfaceElement {
    /// The handle's last clone is gone: nothing can ask for its surface's lock
    /// or bind it again, so its binding and a lock it holds end.
    fn drop(&mut self) {
        let id = self.id;
        let _ = BINDINGS.try_with(|b| {
            if let Ok(mut b) = b.try_borrow_mut() {
                b.retain(|binding| binding.surface != id);
            }
        });
        crate::pointer_lock::surface_dropped(id);
    }
}

type SurfaceEventSlot = RefCell<Option<Box<dyn Fn(SurfaceEvent)>>>;
type SurfaceEventHandler = std::rc::Rc<SurfaceEventSlot>;

/// One [`RenderSurfaceHandle::bind_element`].
struct Binding {
    surface: usize,
    element: NodeHandle,
    /// Tells this binding from a later one of the same surface, for the
    /// unmount of the component that made it.
    serial: u64,
    /// A component's scope undoes this binding (its cleanup is registered).
    owned: bool,
    /// The surface's event handler, for the motion of a lock it holds while
    /// it is not registered (a handle the `RenderSurface` component never
    /// mounted). Weak: the binding keeps no handle alive.
    handler: std::rc::Weak<SurfaceEventSlot>,
}

thread_local! {
    static BINDINGS: RefCell<Vec<Binding>> = const { RefCell::new(Vec::new()) };
    static NEXT_BINDING: Cell<u64> = const { Cell::new(1) };
}

#[cfg(test)]
thread_local! {
    /// How many scope cleanups `bind` registered, for the fixture that pins
    /// one per binding.
    pub(crate) static CLEANUPS_REGISTERED: Cell<usize> = const { Cell::new(0) };
}

/// What [`RenderSurfaceHandle::bind_element_with`] does with an element
/// already bound to another surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum IfBoundElsewhere {
    /// Take it: the other surface is unbound, and a lock it held on the
    /// element ends (or, under [`LockOnRebind::Move`], is asked for again as
    /// this surface's). The default.
    #[default]
    Take,
    /// Refuse: [`BindElementError::BoundElsewhere`], and nothing changes.
    Refuse,
}

/// What [`RenderSurfaceHandle::bind_element_with`] does with a pointer lock
/// the surface (or, when it takes the element, the surface it takes it from)
/// holds on an element other than the new one's holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum LockOnRebind {
    /// The lock ends, as when the surface unmounts. The default.
    #[default]
    Release,
    /// The lock is asked for again on the new element, held by this surface,
    /// without being released first. The desktop grants it at once. A browser
    /// moves a granted lock to the new element (without a new user gesture,
    /// as the Pointer Lock API moves one between elements of a locked
    /// document); if it refuses, the old lock is given back and none is held.
    /// A request refused outright ends the old lock.
    Move,
}

/// Options for [`RenderSurfaceHandle::bind_element_with`]; the defaults are
/// [`bind_element`](RenderSurfaceHandle::bind_element)'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct BindElementOptions {
    /// An element bound to another surface: [`IfBoundElsewhere`].
    pub if_bound_elsewhere: IfBoundElsewhere,
    /// A lock held while the binding changes: [`LockOnRebind`].
    pub lock_on_rebind: LockOnRebind,
    /// Whether a binding made inside a component (while it renders, or in
    /// its event handlers or effects) is undone when that component unmounts
    /// (`true`, the default). `false`: it lasts until unbound, re-bound, or
    /// the handle's last clone drops, wherever it was made.
    pub scoped: bool,
}

impl Default for BindElementOptions {
    fn default() -> Self {
        Self {
            if_bound_elsewhere: IfBoundElsewhere::Take,
            lock_on_rebind: LockOnRebind::Release,
            scoped: true,
        }
    }
}

impl BindElementOptions {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set [`if_bound_elsewhere`](Self::if_bound_elsewhere).
    pub fn if_bound_elsewhere(mut self, choice: IfBoundElsewhere) -> Self {
        self.if_bound_elsewhere = choice;
        self
    }

    /// Set [`lock_on_rebind`](Self::lock_on_rebind).
    pub fn lock_on_rebind(mut self, choice: LockOnRebind) -> Self {
        self.lock_on_rebind = choice;
        self
    }

    /// Set [`scoped`](Self::scoped).
    pub fn scoped(mut self, scoped: bool) -> Self {
        self.scoped = scoped;
        self
    }
}

/// Why [`RenderSurfaceHandle::bind_element_with`] refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BindElementError {
    /// The element is bound to another surface (its [`id`](RenderSurfaceHandle::id)),
    /// and the options said [`IfBoundElsewhere::Refuse`].
    BoundElsewhere {
        /// The surface it is bound to.
        surface: usize,
    },
}

impl std::fmt::Display for BindElementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindElementError::BoundElsewhere { surface } => {
                write!(f, "the element is bound to render surface {surface}")
            }
        }
    }
}

impl std::error::Error for BindElementError {}

fn same_node(a: &NodeHandle, b: &NodeHandle) -> bool {
    a.node_id() == b.node_id() && a.doc_key() == b.doc_key()
}

fn bound_element(id: usize) -> Option<NodeHandle> {
    BINDINGS.with(|b| {
        b.borrow()
            .iter()
            .find(|binding| binding.surface == id)
            .map(|binding| binding.element.clone())
    })
}

/// Whether `surface`'s lock is held by an element other than `keep`: what a
/// binding change ends (or moves).
fn lock_elsewhere(surface: usize, keep: &NodeHandle) -> bool {
    crate::pointer_lock::held_element(surface).is_some_and(|held| !same_node(&held, keep))
}

fn bind(
    handle: &RenderSurfaceHandle,
    element: &NodeHandle,
    options: BindElementOptions,
) -> Result<(), BindElementError> {
    let id = handle.id;
    let other = BINDINGS.with(|b| {
        b.borrow()
            .iter()
            .find(|binding| binding.surface != id && same_node(&binding.element, element))
            .map(|binding| binding.surface)
    });
    if let Some(other) = other
        && options.if_bound_elsewhere == IfBoundElsewhere::Refuse
    {
        return Err(BindElementError::BoundElsewhere { surface: other });
    }
    // The same element again, already owned by a scope: nothing to change,
    // and no second cleanup piled on the owner (a handler or an effect that
    // binds on every run).
    let owned_already = BINDINGS.with(|b| {
        b.borrow().iter().any(|binding| {
            binding.surface == id && binding.owned && same_node(&binding.element, element)
        })
    });
    if options.scoped && owned_already {
        return Ok(());
    }
    // A lock that the change takes from its element (this surface's, held by
    // its old element) or from its surface (the other's, on this element).
    let ours = lock_elsewhere(id, element)
        || other.is_some_and(|other| {
            crate::pointer_lock::held_element(other).is_some_and(|held| same_node(&held, element))
        });
    let serial = NEXT_BINDING.with(|n| {
        let serial = n.get();
        n.set(serial + 1);
        serial
    });
    BINDINGS.with(|b| {
        let mut b = b.borrow_mut();
        b.retain(|binding| binding.surface != id && Some(binding.surface) != other);
        b.push(Binding {
            surface: id,
            element: element.clone(),
            serial,
            owned: false,
            handler: std::rc::Rc::downgrade(&handle.event_handler),
        });
    });
    if ours {
        let moved = options.lock_on_rebind == LockOnRebind::Move
            && crate::pointer_lock::request(
                crate::window::PointerLockTarget::Element(element.clone()),
                Some(id),
            )
            .is_ok();
        if !moved {
            crate::pointer_lock::release();
        }
    }
    if options.scoped && rinch_core::reactive::on_cleanup(move || unbind(id, Some(serial))) {
        #[cfg(test)]
        CLEANUPS_REGISTERED.with(|n| n.set(n.get() + 1));
        BINDINGS.with(|b| {
            if let Some(binding) = b
                .borrow_mut()
                .iter_mut()
                .find(|binding| binding.serial == serial)
            {
                binding.owned = true;
            }
        });
    }
    Ok(())
}

/// Undo `surface`'s binding (only binding `serial`, if given); a lock its
/// element holds for it ends.
fn unbind(surface: usize, serial: Option<u64>) {
    let removed = BINDINGS.with(|b| {
        let mut b = b.borrow_mut();
        let at = b.iter().position(|binding| {
            binding.surface == surface && serial.is_none_or(|s| s == binding.serial)
        })?;
        Some(b.remove(at).element)
    });
    if let Some(element) = removed
        && crate::pointer_lock::held_element(surface).is_some_and(|held| same_node(&held, &element))
    {
        crate::pointer_lock::release();
    }
}

/// Deliver `event` (a locked surface's motion) to surface `id`: through the
/// registry like any surface event, or, for a surface that is not registered
/// but has an element bound, to its handler directly.
pub(crate) fn dispatch_locked_surface_event(id: usize, event: SurfaceEvent) {
    let registered = SURFACE_REGISTRY.with(|reg| reg.borrow().iter().any(|s| s.id == id));
    if registered {
        dispatch_surface_event(id, event);
        return;
    }
    let handler: Option<SurfaceEventHandler> = BINDINGS.with(|b| {
        b.borrow()
            .iter()
            .find(|binding| binding.surface == id)
            .and_then(|binding| binding.handler.upgrade())
    });
    if let Some(handler) = handler
        && let Some(ref handler) = *handler.borrow()
    {
        handler(event);
    }
}

impl std::fmt::Debug for RenderSurfaceHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderSurfaceHandle")
            .field("id", &self.id)
            .field("viewport_name", &self.viewport_name)
            .field("is_video", &self.is_video)
            .finish()
    }
}

// ── Thread-local registry ────────────────────────────────────────────────────

thread_local! {
    /// Mounted render surfaces — only surfaces with a live DOM element.
    ///
    /// Surfaces are added when their [`RenderSurface`] component mounts and
    /// removed when the component's scope is disposed (tab switch, conditional
    /// hide, etc.). This ensures the compositor, render callbacks, and event
    /// dispatch only operate on surfaces that are actually visible.
    static SURFACE_REGISTRY: RefCell<Vec<RenderSurfaceHandle>> = const { RefCell::new(Vec::new()) };
    /// The focused surface (it receives keyboard events), per document
    /// (#2416): each window keeps its own. The key is the document whose
    /// code focused it, `None` for code outside any document (the web, an
    /// embed host).
    static FOCUSED_SURFACE: RefCell<Vec<(Option<u64>, usize)>> = const { RefCell::new(Vec::new()) };
}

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
        buffer: Arc::new(Mutex::new(SurfaceBuffer {
            pixels: Arc::new(Vec::new()),
            width: 0,
            height: 0,
            opaque: false,
        })),
        #[cfg(feature = "gpu-renderer")]
        texture_source: Arc::new(Mutex::new(None)),
        needs_redraw: Arc::new(AtomicBool::new(false)),
        event_handler: std::rc::Rc::new(RefCell::new(None)),
        key_handler: std::rc::Rc::new(RefCell::new(None)),
        pointer_events: std::rc::Rc::new(Cell::new(false)),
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
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        raf_running: std::rc::Rc::new(Cell::new(false)),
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
    };
    Arc::new(move |pixels: &[u8], w: u32, h: u32| {
        let _ = &lease; // owned by the closure: released with its last clone
        writer.submit_frame(pixels, w, h);
    })
}

/// Unregisters a surface when dropped.
///
/// The registry is thread-local, so a drop on another thread cannot reach it:
/// that release is queued for the main thread instead (the sink is `Send`, even
/// though every player in the workspace drops it on the main thread), and runs
/// at the next drain of the main-thread queue. It is queued through the host's
/// dispatcher ([`rinch_core::dispatch_main_callback`]), so a host that wakes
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
            rinch_core::dispatch_main_callback(Box::new(move || unregister_render_surface(id)));
        }
    }
}

fn create_named_surface(viewport_name: &str, is_video: bool) -> RenderSurfaceHandle {
    let id = next_surface_id();
    let handle = new_surface_handle(id, viewport_name.to_string(), is_video);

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
        let before = reg.len();
        reg.retain(|s| s.id != id);
        reg.len() != before
    });
    #[cfg(feature = "windowing")]
    if removed {
        request_repaint(id);
    }
    #[cfg(not(feature = "windowing"))]
    let _ = removed;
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

/// Check if any surface has a new frame waiting.
pub fn any_surface_dirty() -> bool {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .any(|s| s.needs_redraw.load(Ordering::Acquire))
    })
}

/// Whether the thread's registry holds any **inline** surface (a
/// `RenderSurface` component). When it holds none, an embedded context's
/// surface pass has nothing to size, drive or collect, and skips the document
/// walk that finds its surfaces (issue #331).
#[cfg(any(feature = "windowing", feature = "embed"))]
pub fn any_inline_surface_registered() -> bool {
    SURFACE_REGISTRY.with(|reg| reg.borrow().iter().any(is_inline_surface))
}

/// Whether a surface draws inline from its CPU buffer **in an embedded
/// context**: a `RenderSurface` component whose frames arrive as pixels. A
/// `GpuTextureRegistrar` texture is read back only by the desktop runtime's
/// own device, so in an embedded context it draws nothing, and its
/// `notify_frame_ready` must not be read as a frame to draw.
#[cfg(any(feature = "windowing", feature = "embed"))]
fn draws_cpu_frames_inline(surface: &RenderSurfaceHandle) -> bool {
    #[cfg(feature = "gpu-renderer")]
    if live_texture_source(&surface.texture_source).is_some() {
        return false;
    }
    is_inline_surface(surface)
}

/// Whether one of the surfaces `ids` — one embedded context's own — has a new
/// CPU frame waiting (issue #331). Scoped to the ids because the registry is
/// thread-global and several contexts may share the thread; scoped to inline
/// CPU surfaces because nothing in an embedded context clears a compositor
/// surface's flag.
#[cfg(any(feature = "windowing", feature = "embed"))]
pub fn inline_surfaces_dirty(ids: &[usize]) -> bool {
    if ids.is_empty() {
        return false;
    }
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow().iter().any(|s| {
            ids.contains(&s.id)
                && draws_cpu_frames_inline(s)
                && s.needs_redraw.load(Ordering::Acquire)
        })
    })
}

/// [`collect_surface_pixels_by_id`] for the surfaces `ids` only, clearing only
/// their new-frame flags — one embedded context's own surfaces, so a context
/// sharing the thread keeps its fresh frame for its own scene (issue #331).
/// Returns the pixels and the ids whose frame was new.
#[cfg(any(feature = "windowing", feature = "embed"))]
pub fn collect_surface_pixels_for(
    ids: &[usize],
) -> (
    std::collections::HashMap<usize, rinch_dom::paint::SurfacePixelData>,
    Vec<usize>,
) {
    use std::collections::HashMap;
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut map = HashMap::new();
        let mut fresh = Vec::new();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) || !is_inline_surface(surface) {
                continue;
            }
            let was_dirty = surface.needs_redraw.swap(false, Ordering::AcqRel);
            if !draws_cpu_frames_inline(surface) {
                continue;
            }
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                if was_dirty {
                    fresh.push(surface.id);
                }
                map.insert(
                    surface.id,
                    rinch_dom::paint::SurfacePixelData {
                        data: Arc::clone(&buf.pixels),
                        width: buf.width,
                        height: buf.height,
                        opaque: buf.opaque,
                    },
                );
            }
        }
        (map, fresh)
    })
}

/// Check if a surface uses inline painting (RenderSurface component)
/// vs compositor/hole-punch (video, GameViewport).
///
/// Surfaces created by `create_render_surface()` have auto-generated names
/// starting with `__render_surface_` and paint inline. Surfaces created by
/// `create_render_surface_with_name()` have custom names and use the compositor.
///
/// Every caller is behind `windowing` (which `desktop`, `gpu` and `gpu-renderer`
/// imply) or `embed`,
/// so this is dead code on a wasm build without `embed` — gate it the same way
/// rather than warn there.
#[cfg(any(feature = "windowing", feature = "embed"))]
fn is_inline_surface(surface: &RenderSurfaceHandle) -> bool {
    surface.viewport_name.starts_with("__render_surface_")
}

/// The device a GPU render callback draws with: rinch's compositor device,
/// while a GPU renderer presents the window (#1768).
#[cfg(feature = "gpu-renderer")]
fn gpu_frame_device() -> Option<crate::shell::desktop::GpuHandle> {
    if has_gpu_compositor() {
        crate::shell::desktop::gpu_handle()
    } else {
        None
    }
}

/// How a surface's frame reaches the screen this paint (#1768). **The one
/// decision point** for a `RenderSurface`'s drawing: everything that draws,
/// sizes or collects a surface asks this, so another way of drawing — a
/// split-layer fast path, the UI rendered below and above the surface with the
/// compositor applying clip, radius, opacity and transform — slots in as one
/// more variant behind the same callbacks, not as a second API.
#[derive(Clone)]
pub(crate) enum SurfaceRoute {
    /// CPU pixels (the render callback, a `SurfaceWriter`), painted inline.
    Pixels,
    /// The GPU render callback's texture, drawn as an image in the scene.
    #[cfg(feature = "gpu-renderer")]
    GpuImage(crate::shell::desktop::GpuHandle),
}

/// The route for `surface`. `gpu_images` says whether the host drawing this
/// paint can draw a registered GPU image (the desktop GPU window can; an
/// embedded context's host renders the scene with a renderer of its own, which
/// would panic on one).
fn surface_route(surface: &RenderSurfaceHandle, gpu_images: bool) -> SurfaceRoute {
    #[cfg(feature = "gpu-renderer")]
    if gpu_images && surface.gpu_render_callback.borrow().is_some() {
        if let Some(device) = gpu_frame_device() {
            return SurfaceRoute::GpuImage(device);
        }
    }
    let _ = (surface, gpu_images);
    SurfaceRoute::Pixels
}

/// Whether a GPU compositor presents the window: never on a desktop build
/// without `gpu-renderer`, and on a `gpu-renderer` build whenever the GPU
/// renderer started (`shell::renderer`), which is a run-time question since a
/// `gpu-renderer` build can
/// fall back to software. Gated like its callers.
#[cfg(feature = "windowing")]
fn has_gpu_compositor() -> bool {
    #[cfg(feature = "gpu-renderer")]
    {
        crate::shell::renderer::gpu_presenting()
    }
    #[cfg(not(feature = "gpu-renderer"))]
    {
        false
    }
}

/// Whether a surface belongs on the **compositor** path — a layer on GPU, a
/// post-paint blit on software — rather than being painted inline during
/// `paint_document`.
///
/// The whole routing table, in one place, decided by backend × purpose:
///
/// | | `RenderSurface` | video | `GameViewport` |
/// |---|---|---|---|
/// | software | inline | inline (#358) | inline (#361) |
/// | GPU | inline (a GPU frame in the scene, #1768) | inline (#1768) | compositor |
///
/// Software has **no** compositor path any more. It used to blit compositor
/// frames onto the *finished* pixel buffer, after the whole UI had been painted
/// and clipped only by the viewport's overflow-clipping ancestors — a write
/// with no notion of occlusion, which destroyed every overlay above a playing
/// video (#358) and every HUD, modal and dropdown above a `GameViewport`
/// (#361). Painted inline, a frame sits at its node's own z-order and ordinary
/// paint order does the occluding. GPU has no such problem: its layers are
/// blitted first and the Vello UI alpha-blends on top, so an opaque drawer
/// already covers the layer there. Video left the GPU compositor with #1768:
/// drawn in the scene it is an element like any other — clipped, rounded,
/// faded, transformed and scrolled with its ancestors — where a layer under
/// the UI showed only through the backgrounds of clipping ancestors.
///
/// A plain `const fn` of booleans rather than a `cfg`-gated branch, so both
/// rows of the table stay reachable to tests whichever backend the crate was
/// built for.
///
/// Gated like `is_inline_surface`: nothing on a wasm build has a compositor to
/// route to.
#[cfg(feature = "windowing")]
pub(crate) const fn surface_takes_compositor_path(
    is_inline: bool,
    is_video: bool,
    gpu: bool,
) -> bool {
    !is_inline && !is_video && gpu
}

/// Collect frames from registered surfaces that use the compositor path
/// (video, GameViewport — NOT RenderSurface components).
///
/// Returns `(viewport_name, pixels, width, height)` for every compositor
/// surface with a non-empty buffer that does NOT have a GPU texture source set.
/// Clears dirty flags as a side effect.
#[cfg(feature = "windowing")]
pub fn collect_surface_frames() -> Vec<(String, Vec<u8>, u32, u32)> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut frames = Vec::new();
        for surface in reg.iter() {
            // Skip anything that paints inline: a `RenderSurface` component on
            // both backends, plus every named viewport on software (#358, #361).
            if !surface_takes_compositor_path(
                is_inline_surface(surface),
                surface.is_video,
                // "a GPU compositor presents", not "has the `gpu-renderer`
                // feature": a `gpu-renderer` build presents with software when the GPU would not
                // start, and software paints every viewport inline.
                has_gpu_compositor(),
            ) {
                continue;
            }
            // Skip surfaces that use GPU texture source
            #[cfg(feature = "gpu-renderer")]
            if live_texture_source(&surface.texture_source).is_some() {
                continue;
            }
            // Clear dirty flag (only used for triggering redraws)
            surface.needs_redraw.store(false, Ordering::Release);
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                frames.push((
                    surface.viewport_name.clone(),
                    buf.pixels.to_vec(),
                    buf.width,
                    buf.height,
                ));
            }
        }
        frames
    })
}

/// [`collect_surface_frames`]'s frames, shared rather than copied, each
/// with its surface id and whether it is **new** since the last collection:
/// `(id, viewport name, pixels, width, height, fresh)`. The GPU window's
/// `GameViewport` base layers upload a frame only when it is new (#1866).
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(feature = "windowing")]
#[allow(clippy::type_complexity)]
pub fn collect_surface_frames_shared(
    ids: &[usize],
) -> Vec<(usize, String, Arc<Vec<u8>>, u32, u32, bool)> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut frames = Vec::new();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) {
                continue;
            }
            if !surface_takes_compositor_path(
                is_inline_surface(surface),
                surface.is_video,
                has_gpu_compositor(),
            ) {
                continue;
            }
            #[cfg(feature = "gpu-renderer")]
            if live_texture_source(&surface.texture_source).is_some() {
                continue;
            }
            let fresh = surface.needs_redraw.swap(false, Ordering::AcqRel);
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                frames.push((
                    surface.id,
                    surface.viewport_name.clone(),
                    Arc::clone(&buf.pixels),
                    buf.width,
                    buf.height,
                    fresh,
                ));
            }
        }
        frames
    })
}

/// The id of the surface registered under the `data-viewport` name `name`
/// (a `GameViewport`'s, which the split path keys its base slice by, #1866).
#[cfg(feature = "windowing")]
pub fn surface_id_for_viewport(name: &str) -> Option<usize> {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .find(|s| s.viewport_name == name)
            .map(|s| s.id)
    })
}

/// Collect surface pixel data keyed by surface ID for inline painting.
///
/// Returns a HashMap suitable for passing to `rinch_dom::paint::set_surface_pixels()`.
/// Only includes RenderSurface components (not video/GameViewport).
/// For GPU texture surfaces, call [`readback_gpu_textures`] first to
/// populate the CPU buffers.
/// Clears dirty flags as a side effect.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(any(feature = "windowing", feature = "embed"))]
pub fn collect_surface_pixels_by_id(
    ids: &[usize],
) -> std::collections::HashMap<usize, rinch_dom::paint::SurfacePixelData> {
    use std::collections::HashMap;
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut map = HashMap::new();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) {
                continue;
            }
            // Only collect inline-paint surfaces (RenderSurface components)
            if !is_inline_surface(surface) {
                continue;
            }
            surface.needs_redraw.store(false, Ordering::Release);
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                map.insert(
                    surface.id,
                    rinch_dom::paint::SurfacePixelData {
                        data: Arc::clone(&buf.pixels),
                        width: buf.width,
                        height: buf.height,
                        opaque: buf.opaque,
                    },
                );
            }
        }
        map
    })
}

/// The frames a software paint draws **inline** at their `data-viewport`
/// nodes, and the viewports among them that punch a hole. See
/// [`collect_viewport_frames_by_name`].
#[cfg(feature = "windowing")]
#[derive(Default)]
pub struct ViewportFrames {
    /// Every frame to paint inline, keyed by `data-viewport` name — the map
    /// `rinch_dom::paint::set_viewport_pixels()` takes.
    pub frames: std::collections::HashMap<String, rinch_dom::paint::SurfacePixelData>,
    /// The names among [`Self::frames`] that are a `GameViewport`, and so cut a
    /// hole through their ancestors' backgrounds — the set
    /// `rinch_dom::paint::set_active_viewports()` takes. Video is never in it:
    /// it paints its own black letterbox instead (#354).
    pub holes: std::collections::HashSet<String>,
    /// The names among [`Self::frames`] that delivered a **new** frame since
    /// the last collection — the only viewports this paint has to repaint. The
    /// others are in `frames` only so a region that crosses them for another
    /// reason (a hover, a tick) can redraw the frame already on screen.
    pub fresh: std::collections::HashSet<String>,
    /// Each video among [`Self::frames`], by name: its surface id, which a
    /// split slice of it is keyed by (#1865).
    pub ids: std::collections::HashMap<String, usize>,
    /// Every frame among [`Self::frames`], by name: the surface it is from.
    /// Two surfaces registered under one name share its slot, so which one
    /// fills it is a paint input of its own (#1388).
    pub sources: std::collections::HashMap<String, usize>,
}

/// Collect the named viewports' frames that are painted **inline**, in the
/// scene, keyed by `data-viewport` name: on software video (issue #358) and
/// `GameViewport` (issue #361); on the GPU window video only (#1768), while a
/// `GameViewport` stays a compositor layer.
///
/// The named counterpart of [`collect_surface_pixels_by_id`]. The two
/// registries cannot share a key space: a `RenderSurface` component stamps its
/// `usize` surface id into `data-render-surface`, while a named viewport
/// carries only the name its surface was created with, so this one is keyed by
/// name and feeds `rinch_dom::paint::set_viewport_pixels()`.
///
/// Routed by `surface_takes_compositor_path`, so while a GPU compositor
/// presents it answers video alone: there a `GameViewport` is a compositor
/// layer.
/// A surface with a GPU **texture source** is skipped on either backend — the
/// inline path has CPU pixels only, and such a surface belongs to the GPU
/// compositor that `gpu_handle()` exists for.
///
/// Returns every such surface with a non-empty buffer — not only the ones with
/// a *new* frame — because paint redraws the node whenever anything else on the
/// frame does. Clears dirty flags as a side effect, exactly as the other
/// collectors do.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(feature = "windowing")]
pub fn collect_viewport_frames_by_name(ids: &[usize]) -> ViewportFrames {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut out = ViewportFrames::default();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) {
                continue;
            }
            let is_inline = is_inline_surface(surface);
            if is_inline
                || surface_takes_compositor_path(is_inline, surface.is_video, has_gpu_compositor())
            {
                continue;
            }
            #[cfg(feature = "gpu-renderer")]
            if live_texture_source(&surface.texture_source).is_some() {
                continue;
            }
            let fresh = surface.needs_redraw.swap(false, Ordering::AcqRel);
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                if fresh {
                    out.fresh.insert(surface.viewport_name.clone());
                }
                out.frames.insert(
                    surface.viewport_name.clone(),
                    rinch_dom::paint::SurfacePixelData {
                        data: Arc::clone(&buf.pixels),
                        width: buf.width,
                        height: buf.height,
                        opaque: buf.opaque,
                    },
                );
                out.sources
                    .insert(surface.viewport_name.clone(), surface.id);
                if surface.is_video {
                    out.ids.insert(surface.viewport_name.clone(), surface.id);
                } else {
                    out.holes.insert(surface.viewport_name.clone());
                }
            }
        }
        out
    })
}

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

/// Read back GPU textures to CPU pixel buffers for inline-paint surfaces.
///
/// For each RenderSurface component with a GPU texture source, copies the
/// texture to a staging buffer, maps it, and stores the pixels in the
/// surface's CPU buffer. After this, `collect_surface_pixels_by_id(&registered_surface_ids())` will
/// include these surfaces.
///
/// Non-inline surfaces (video, GameViewport) are skipped — they use the
/// compositor path which reads the texture directly.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(feature = "gpu-renderer")]
pub fn readback_gpu_textures(ids: &[usize]) {
    let Some(gpu) = crate::shell::desktop::gpu_handle() else {
        return;
    };

    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) {
                continue;
            }
            // Only readback inline surfaces (RenderSurface components)
            if !is_inline_surface(surface) {
                continue;
            }

            let ts_guard = live_texture_source(&surface.texture_source);
            let Some(ref ts) = *ts_guard else {
                continue;
            };

            let width = ts.width;
            let height = ts.height;
            if width == 0 || height == 0 {
                continue;
            }

            // Compute row alignment: wgpu requires bytes_per_row aligned to 256
            let bytes_per_pixel = 4u32;
            let unpadded_row = width * bytes_per_pixel;
            let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let padded_row = unpadded_row.div_ceil(align) * align;

            let buffer_size = (padded_row * height) as u64;
            let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rinch_surface_readback"),
                size: buffer_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });

            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("rinch_surface_readback"),
                });

            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &ts.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_row),
                        rows_per_image: Some(height),
                    },
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );

            gpu.queue.submit(std::iter::once(encoder.finish()));

            // Map the buffer synchronously
            let buffer_slice = staging.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());

            if rx.recv().ok().and_then(|r| r.ok()).is_some() {
                let data = buffer_slice
                    .get_mapped_range()
                    .expect("the buffer is mapped");

                // Copy to the surface's CPU buffer, stripping row padding
                let mut pixels = Vec::with_capacity((width * height * bytes_per_pixel) as usize);
                for row in 0..height {
                    let start = (row * padded_row) as usize;
                    let end = start + unpadded_row as usize;
                    pixels.extend_from_slice(&data[start..end]);
                }
                drop(data);
                staging.unmap();

                // Store in the CPU buffer
                let mut buf = surface.buffer.lock().unwrap();
                buf.pixels = Arc::new(pixels);
                buf.width = width;
                buf.height = height;
                buf.opaque = false; // a texture's alpha is not inspected
                // Mark as needing redraw so collect_surface_pixels_by_id picks it up
                surface.needs_redraw.store(true, Ordering::Release);
            }
        }
    });
}

/// Collect GPU texture sources with surface ID, viewport name, and inline flag.
///
/// Returns `(id, viewport_name, is_inline, texture_source_arc)` for each surface
/// with a texture source set. The compositor reads the `TextureView` directly from
/// the `Arc<Mutex<Option<TextureSource>>>` — no pixel upload needed.
/// Clears dirty flags as a side effect.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(feature = "gpu-renderer")]
#[allow(clippy::type_complexity)]
pub fn collect_texture_sources(
    ids: &[usize],
) -> Vec<(usize, String, bool, Arc<Mutex<Option<TextureSource>>>)> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut sources = Vec::new();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) {
                continue;
            }
            if live_texture_source(&surface.texture_source).is_some() {
                surface.needs_redraw.store(false, Ordering::Release);
                sources.push((
                    surface.id,
                    surface.viewport_name.clone(),
                    is_inline_surface(surface),
                    surface.texture_source.clone(),
                ));
            }
        }
        sources
    })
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
        request_repaint(asker);
    }
    #[cfg(not(feature = "windowing"))]
    let _ = next_frame;
}

/// The side of Vello's image atlas: one square texture that holds every image
/// a scene draws (`vello_encoding`'s `MAX_ATLAS_SIZE`). An image it cannot
/// place is silently not drawn.
#[cfg(feature = "gpu-renderer")]
pub const VELLO_ATLAS_SIDE: u32 = 8192;

/// The share of the atlas the GPU frames of one paint may take together: half
/// of it, leaving the rest for the page's own images and for packing slack.
#[cfg(feature = "gpu-renderer")]
const GPU_FRAME_ATLAS_BUDGET: f64 = (VELLO_ATLAS_SIDE as f64) * (VELLO_ATLAS_SIDE as f64) / 2.0;

/// A surface's GPU target size before the atlas share: its layout size,
/// scaled down (aspect kept) so neither side passes the device's
/// `max_texture_dimension_2d` or the atlas side. The compositor of the scene
/// scales a smaller frame up into the surface's box.
#[cfg(feature = "gpu-renderer")]
fn gpu_target_size((w, h): (u32, u32), device_max: u32) -> (u32, u32) {
    scale_to_fit((w, h), device_max.min(VELLO_ATLAS_SIDE))
}

/// `(w, h)` scaled down (aspect kept) so neither side passes `max`, warning
/// once when it is: the size of a GPU frame's target, desktop and web.
#[cfg(surface_gpu)]
fn scale_to_fit((w, h): (u32, u32), max: u32) -> (u32, u32) {
    if w <= max && h <= max {
        return (w, h);
    }
    warn_once(
        &GPU_FRAME_CLAMP_WARNED,
        format_args!(
            "a RenderSurface of {w}x{h} px is past the largest GPU frame ({max} px a side); \
             it is drawn at a smaller size, scaled up"
        ),
    );
    let k = (max as f64 / w as f64).min(max as f64 / h as f64);
    let scaled = |v: u32| ((v as f64 * k).floor() as u32).clamp(1, max);
    (scaled(w), scaled(h))
}

/// The one scale every GPU frame of a paint is drawn at so that together they
/// fit [`GPU_FRAME_ATLAS_BUDGET`]: 1 while they fit, else the square root of
/// budget over total (each frame keeps its aspect, all shrink alike).
#[cfg(feature = "gpu-renderer")]
fn gpu_atlas_scale(sizes: impl Iterator<Item = (u32, u32)>) -> f64 {
    let total: f64 = sizes.map(|(w, h)| w as f64 * h as f64).sum();
    if total <= GPU_FRAME_ATLAS_BUDGET {
        return 1.0;
    }
    warn_once(
        &GPU_FRAME_ATLAS_WARNED,
        format_args!(
            "RenderSurface GPU frames of {total:.0} px together are past the image atlas's \
             share ({GPU_FRAME_ATLAS_BUDGET:.0} px); they are drawn smaller, scaled up"
        ),
    );
    (GPU_FRAME_ATLAS_BUDGET / total).sqrt()
}

#[cfg(surface_gpu)]
static GPU_FRAME_CLAMP_WARNED: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "gpu-renderer")]
static GPU_FRAME_ATLAS_WARNED: AtomicBool = AtomicBool::new(false);

#[cfg(surface_gpu)]
fn warn_once(flag: &AtomicBool, message: std::fmt::Arguments<'_>) {
    if !flag.swap(true, Ordering::Relaxed) {
        tracing::warn!("{message}");
    }
}

/// Run a surface's GPU render callback into its target, allocating the
/// target on `gpu`'s device at `w`×`h` when it has none of that size. The
/// target is the surface's own (`gpu_target`), never the app's
/// `texture_source`.
#[cfg(feature = "gpu-renderer")]
fn draw_gpu_frame(
    surface: &RenderSurfaceHandle,
    gpu: &crate::shell::desktop::GpuHandle,
    w: u32,
    h: u32,
) {
    let fits = surface.gpu_target.borrow().as_ref().is_some_and(|t| {
        (t.texture.width(), t.texture.height()) == (w, h) && t.generation == gpu.generation()
    });
    if !fits {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rinch render surface"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DESKTOP_GPU_FRAME_FORMAT,
            // COPY_SRC: Vello copies the frame into its image atlas.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        *surface.gpu_target.borrow_mut() = Some(GpuTarget {
            texture,
            view,
            generation: gpu.generation(),
        });
    }
    // Clones of the texture and view (reference-counted handles), so the
    // callback runs with no borrow of the target held.
    let (texture, view) = {
        let t = surface.gpu_target.borrow();
        let t = t.as_ref().expect("allocated above");
        (t.texture.clone(), t.view.clone())
    };
    let frame = GpuSurfaceFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        texture: &texture,
        target: &view,
        format: DESKTOP_GPU_FRAME_FORMAT,
        size: (w, h),
        generation: gpu.generation(),
    };
    if let Some(callback) = surface.gpu_render_callback.borrow_mut().as_mut() {
        callback(&frame);
    }
    surface.gpu_frame_fresh.set(true);
}

/// A surface's GPU target: the texture its GPU render callback draws into.
#[cfg(feature = "gpu-renderer")]
pub(crate) struct GpuTarget {
    pub(crate) texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// The generation of the device it was made on (#1788).
    pub(crate) generation: u64,
}

/// The GPU frames to draw in this paint's scene (#1768): every registered
/// surface whose route is a GPU image and that has drawn a frame, with its
/// target texture, and whether it drew since the last collection (those are
/// the paint's damage). Only the desktop GPU window draws them.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(feature = "gpu-renderer")]
pub fn collect_gpu_surface_frames(ids: &[usize]) -> Vec<(usize, wgpu::Texture, bool)> {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .filter(|s| ids.contains(&s.id))
            .filter(|s| matches!(surface_route(s, true), SurfaceRoute::GpuImage(_)))
            .filter_map(|s| {
                let target = s.gpu_target.borrow();
                // Not one of a replaced device (#1788): it is drawn again first.
                let target = target
                    .as_ref()
                    .filter(|t| made_on_current_device(t.generation))?;
                Some((
                    s.id,
                    target.texture.clone(),
                    s.gpu_frame_fresh.replace(false),
                ))
            })
            .collect()
    })
}

/// Drop every surface's GPU resources, made on a device that is being
/// replaced (#1788): each GPU render callback's target (a surface with a GPU
/// callback is handed a new one on the new device, and a frame, at its next
/// paint: a missing target is a resize) and each texture registered through
/// [`GpuTextureRegistrar::set_texture_source`] (the app registers one made on
/// the new device; until then the surface shows no texture). Drawing either on
/// the new device would be a validation error. Only the mounted surfaces are
/// here; an unmounted one, and a texture a render thread registers after
/// this, carry the generation they were made on and are dropped where they
/// would be used ([`made_on_current_device`]).
#[cfg(feature = "gpu-renderer")]
pub(crate) fn forget_gpu_device() {
    SURFACE_REGISTRY.with(|reg| {
        for surface in reg.borrow().iter() {
            *surface.gpu_target.borrow_mut() = None;
            surface.gpu_frame_fresh.set(false);
            *surface.texture_source.lock().unwrap() = None;
        }
    });
}

/// Dispatch a surface event to the handler of the surface with the given ID.
pub fn dispatch_surface_event(id: usize, event: SurfaceEvent) {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        if let Some(surface) = reg.iter().find(|s| s.id == id) {
            if let Some(ref handler) = *surface.event_handler.borrow() {
                handler(event);
            }
        }
    });
}

#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
thread_local! {
    /// The pointer the desktop runtime is handing the app an event for; see
    /// [`set_current_pointer`].
    static CURRENT_POINTER: Cell<Option<SurfacePointer>> = const { Cell::new(None) };
}

#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
thread_local! {
    /// Each surface's touches, for [`SurfaceEvent::Pinch`].
    static PINCHES: RefCell<Vec<(usize, PinchTracker)>> = const { RefCell::new(Vec::new()) };
}

/// The desktop runtime says which pointer the mouse events it hands the app
/// next come from (winit reports a pen, a finger and the mouse on one
/// stream). `None`: the mouse, which is also what an event injected without
/// one (a test, the debug server) is.
#[cfg(feature = "windowing")]
pub(crate) fn set_current_pointer(pointer: Option<SurfacePointer>) {
    CURRENT_POINTER.with(|c| c.set(pointer));
}

/// The pointer the event being handled comes from: what the runtime said,
/// else the mouse, with `down` deciding the mouse's pressure.
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub(crate) fn current_pointer(down: bool) -> SurfacePointer {
    CURRENT_POINTER
        .with(Cell::get)
        .unwrap_or(SurfacePointer::mouse(down))
}

/// Whether surface `id` is registered (created and not yet unregistered —
/// an unmounted `RenderSurface` unregisters itself).
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub(crate) fn surface_is_registered(id: usize) -> bool {
    SURFACE_REGISTRY.with(|reg| reg.borrow().iter().any(|s| s.id == id))
}

/// Whether surface `id` asked for pointer events
/// ([`RenderSurfaceHandle::set_pointer_events`]).
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
fn wants_pointer_events(id: usize) -> bool {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .any(|s| s.id == id && s.pointer_events.get())
    })
}

/// Deliver a press, move or release of `pointer` at `(x, y)` (surface-local)
/// to surface `id`: as `PointerDown`/`PointerMove`/`PointerUp` to a surface
/// that asked for pointer events, followed by a `Pinch` when it moved one
/// of two touches; as `MouseDown`/`MouseMove`/`MouseUp` to any other.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_surface_pointer(
    id: usize,
    phase: PointerPhase,
    x: f32,
    y: f32,
    pointer: SurfacePointer,
) {
    if !wants_pointer_events(id) {
        let event = match phase {
            PointerPhase::Down(button) => SurfaceEvent::MouseDown { x, y, button },
            PointerPhase::Move => SurfaceEvent::MouseMove { x, y },
            PointerPhase::Up(button) => SurfaceEvent::MouseUp { x, y, button },
        };
        dispatch_surface_event(id, event);
        return;
    }
    let event = match phase {
        PointerPhase::Down(button) => SurfaceEvent::PointerDown {
            x,
            y,
            button,
            pointer,
        },
        PointerPhase::Move => SurfaceEvent::PointerMove { x, y, pointer },
        PointerPhase::Up(button) => SurfaceEvent::PointerUp {
            x,
            y,
            button,
            pointer,
        },
    };
    dispatch_surface_event(id, event);
    if pointer.kind != SurfacePointerKind::Touch {
        return;
    }
    let pinch = with_pinch(id, |t| match phase {
        PointerPhase::Down(_) => {
            t.down(pointer.id, x, y);
            None
        }
        PointerPhase::Move => t.moved(pointer.id, x, y),
        PointerPhase::Up(_) => {
            t.up(pointer.id);
            None
        }
    });
    if let Some((x, y, scale)) = pinch {
        dispatch_surface_event(id, SurfaceEvent::Pinch { x, y, scale });
    }
}

/// The platform took `pointer` away mid-press (a touch the system
/// cancelled): `PointerCancel` to a surface that asked for pointer events, a
/// `MouseUp` at `(x, y)` to any other, so it is not left mid-drag.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_surface_pointer_cancel(id: usize, x: f32, y: f32, pointer: SurfacePointer) {
    if !wants_pointer_events(id) {
        let button = SurfaceMouseButton::Left;
        dispatch_surface_event(id, SurfaceEvent::MouseUp { x, y, button });
        return;
    }
    dispatch_surface_event(id, SurfaceEvent::PointerCancel { pointer });
    with_pinch(id, |t| t.up(pointer.id));
}

/// A zoom gesture over surface `id` at `(x, y)`: a trackpad pinch, or
/// Ctrl+wheel (what a browser turns a trackpad pinch into). Delivered as a
/// `Pinch` to a surface that asked for pointer events; answers whether it
/// was, so the caller delivers a wheel event as it always has otherwise.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_surface_zoom(id: usize, x: f32, y: f32, scale: f32) -> bool {
    if !wants_pointer_events(id) || !scale.is_finite() || scale <= 0.0 {
        return false;
    }
    dispatch_surface_event(id, SurfaceEvent::Pinch { x, y, scale });
    true
}

/// The scale a wheel turn of `delta_y` logical pixels zooms by: 100 px of
/// wheel is a factor of e, the curve browsers and most canvas apps use.
/// `delta_y` has the DOM's sign (`WheelEvent.deltaY`: positive is the wheel
/// turned towards the user, which zooms out); desktop negates winit's.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn wheel_zoom_scale(delta_y: f32) -> f32 {
    (-delta_y / 100.0).exp()
}

#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
fn with_pinch<R>(id: usize, f: impl FnOnce(&mut PinchTracker) -> R) -> R {
    PINCHES.with(|p| {
        let mut p = p.borrow_mut();
        let i = match p.iter().position(|(s, _)| *s == id) {
            Some(i) => i,
            None => {
                p.push((id, PinchTracker::default()));
                p.len() - 1
            }
        };
        f(&mut p[i].1)
    })
}

/// Asks the surface's [`RenderSurfaceHandle::set_key_handler`] whether `key`
/// is claimed (issue #482). This is independent of, and runs in addition to,
/// the normal [`dispatch_surface_event`] delivery of `KeyDown`/`KeyUp` — call
/// both, not one instead of the other.
///
/// Answers `false` — the fail-safe "not claimed" default — when the surface
/// has no key handler registered, or no surface with this id exists, so an
/// unclaimed key is never swallowed by a surface that never opted in.
pub fn dispatch_surface_key_event(id: usize, key: &SurfaceKeyData) -> bool {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        reg.iter()
            .find(|s| s.id == id)
            .and_then(|s| s.key_handler.borrow().as_ref().map(|handler| handler(key)))
            .unwrap_or(false)
    })
}

/// Set the currently focused render surface.
pub fn set_focused_surface(id: Option<usize>) {
    let doc = rinch_core::current_dispatching_doc();
    let old = FOCUSED_SURFACE.with(|f| {
        let mut f = f.borrow_mut();
        let old = f.iter().find(|&&(d, _)| d == doc).map(|&(_, id)| id);
        f.retain(|&(d, _)| d != doc);
        if let Some(id) = id {
            f.push((doc, id));
        }
        old
    });
    // Dispatch focus events
    if old != id {
        if let Some(old_id) = old {
            dispatch_surface_event(old_id, SurfaceEvent::FocusLost);
        }
        if let Some(new_id) = id {
            dispatch_surface_event(new_id, SurfaceEvent::FocusGained);
        }
    }
}

/// Get the currently focused render surface ID: the one the current
/// document's code focused (each desktop window keeps its own, #2416), else
/// one focused from outside any document.
pub fn focused_surface_id() -> Option<usize> {
    let doc = rinch_core::current_dispatching_doc();
    FOCUSED_SURFACE.with(|f| {
        let f = f.borrow();
        let of = |d: Option<u64>| f.iter().find(|&&(k, _)| k == d).map(|&(_, id)| id);
        of(doc).or_else(|| doc.and(of(None)))
    })
}

// ── RenderSurface component ──────────────────────────────────────────────────

/// Component that renders an external pixel source into the layout.
///
/// Place inside a sized container. The surface fills its parent and
/// composites the pixel data submitted via [`SurfaceWriter`].
///
/// # Example
///
/// ```ignore
/// let surface = create_render_surface();
/// rsx! {
///     div { style: "width: 640px; height: 480px;",
///         RenderSurface { surface: surface }
///     }
/// }
/// ```
#[derive(Debug, Default)]
pub struct RenderSurface {
    /// The surface handle to render.
    pub surface: Option<RenderSurfaceHandle>,
}

impl Component for RenderSurface {
    fn render(&self, scope: &mut RenderScope, _children: &[NodeHandle]) -> NodeHandle {
        if let Some(ref surface) = self.surface {
            // Mount: register the surface so the compositor, render callbacks,
            // and event dispatch can find it.
            mount_render_surface(surface);

            // Unmount: unregister when this scope is disposed (tab switch,
            // conditional hide, etc.) so stale surfaces aren't composited. On web
            // also disconnect the ResizeObserver and remove the canvas event
            // listeners so nothing leaks.
            let surface = surface.clone();
            scope.on_cleanup(move || {
                surface.element.mounted.borrow_mut().take();
                unregister_render_surface(surface.id);
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                teardown_web_surface(&surface);
            });
        }

        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let div = scope.create_element("div");

            if let Some(ref surface) = self.surface {
                div.set_attribute("data-render-surface", &surface.id.to_string());
            }

            div.set_attribute("style", "width: 100%; height: 100%;");

            if let Some(ref surface) = self.surface {
                *surface.element.mounted.borrow_mut() = Some(div.clone());
            }
            div
        }

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            let canvas = scope.create_element("canvas");
            // `touch-action: none` so a touch/pen drag on the surface drives its
            // input (via the pointer events below) instead of scrolling the page.
            canvas.set_attribute(
                "style",
                "width: 100%; height: 100%; display: block; touch-action: none;",
            );

            if let Some(ref surface) = self.surface {
                let canvas_id = format!("rinch-surface-{}", surface.id);
                canvas.set_attribute("id", &canvas_id);
                canvas.set_attribute("data-render-surface", &surface.id.to_string());
                // Defer canvas context acquisition to after DOM mount
                schedule_canvas_init(surface.clone());
                *surface.element.mounted.borrow_mut() = Some(canvas.clone());
            }

            canvas
        }
    }
}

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

/// The pointers pressed on a surface's canvas and not yet released, each with
/// the last surface-local position delivered for it (web). A canvas renewal
/// (`renew_canvas`) ends them: the old canvas's pointer capture and listeners
/// go with it, so their releases would never reach the surface (#2813).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
type HeldPresses = std::rc::Rc<RefCell<Vec<(i32, SurfacePointer, f32, f32)>>>;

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
fn teardown_web_surface(surface: &RenderSurfaceHandle) {
    if let Some(cleanup) = surface.web_cleanup.borrow_mut().take() {
        cleanup.teardown();
    }
    *surface.canvas.borrow_mut() = None;
    *surface.canvas_ctx.borrow_mut() = None;
    #[cfg(web_gpu)]
    surface.web_gpu_canvas.borrow_mut().take();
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
fn start_raf_loop(surface_id: usize, running: std::rc::Rc<Cell<bool>>) {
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
fn renew_canvas(surface: &RenderSurfaceHandle) -> bool {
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
    let held: Vec<(i32, SurfacePointer, f32, f32)> = surface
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
            for (_, pointer, x, y) in held {
                dispatch_surface_pointer_cancel(id, x, y, pointer);
            }
        });
        if let Some(window) = web_sys::window() {
            window.queue_microtask(end.unchecked_ref());
        }
    }
    schedule_canvas_init(surface.clone());
    true
}

/// Every mounted surface with a GPU render callback draws a frame (web,
/// #1768): the page's device arrived, changed, or will not come (the render
/// callback then draws).
#[cfg(web_gpu)]
pub(crate) fn wake_gpu_surfaces() {
    let woken: Vec<RenderSurfaceHandle> = SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .filter(|s| {
                s.gpu_render_callback
                    .try_borrow()
                    .is_ok_and(|cb| cb.is_some())
            })
            .cloned()
            .collect()
    });
    for surface in woken {
        surface.frame_requested.set(true);
        start_raf_loop(surface.id, surface.raf_running.clone());
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn web_blit_surface(surface_id: usize, buffer: &Arc<Mutex<SurfaceBuffer>>) {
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
fn schedule_canvas_init(surface: RenderSurfaceHandle) {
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
            *surface.canvas.borrow_mut() = Some(canvas_el);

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
        }
    });
    let window = web_sys::window().unwrap();
    window.queue_microtask(closure.as_ref().unchecked_ref());
    closure.forget();
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn pointer_of(event: &web_sys::PointerEvent) -> SurfacePointer {
    let kind = match event.pointer_type().as_str() {
        "mouse" => SurfacePointerKind::Mouse,
        // The eraser end of a pen sets `buttons` bit 5 (Pointer Events §
        // "The button property": 32 is the eraser button).
        "pen" if event.buttons() & 32 != 0 => SurfacePointerKind::Eraser,
        "pen" => SurfacePointerKind::Pen,
        "touch" => SurfacePointerKind::Touch,
        _ => SurfacePointerKind::Unknown,
    };
    SurfacePointer {
        id: event.pointer_id() as u32 as u64,
        kind,
        pressure: event.pressure().clamp(0.0, 1.0),
        primary: event.is_primary(),
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn mouse_button_from_i16(button: i16) -> SurfaceMouseButton {
    match button {
        0 => SurfaceMouseButton::Left,
        1 => SurfaceMouseButton::Middle,
        2 => SurfaceMouseButton::Right,
        _ => SurfaceMouseButton::Left,
    }
}

/// A canvas listener that runs `handler` only for an event of interface `E`
/// (issue #811). A closure registered with a typed parameter is handed
/// whatever the browser dispatches under the name, cast **unchecked**: a plain
/// `Event("pointerdown")` from page script read `offsetX`, `pointerId` and
/// `pointerType` as `undefined`, which threw (a string read in any build, a
/// number read under wasm-bindgen's debug glue) or reached the surface as input
/// at (0, 0). An event of another interface is not pointer input, so it is
/// ignored.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn only<E: wasm_bindgen::JsCast + 'static>(
    mut handler: impl FnMut(E) + 'static,
) -> wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)> {
    use wasm_bindgen::JsCast;
    wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
        if let Ok(event) = event.dyn_into::<E>() {
            handler(event);
        }
    }) as Box<dyn FnMut(web_sys::Event)>)
}

/// Record a press of pointer `id` at `(x, y)` (`Some(pointer)`, a press) or the
/// position of a move (`None`: only a pointer already held is updated).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn hold(held: &HeldPresses, id: i32, pressed: Option<SurfacePointer>, x: f32, y: f32) {
    let mut held = held.borrow_mut();
    match (held.iter_mut().find(|h| h.0 == id), pressed) {
        (Some(h), _) => (h.2, h.3) = (x, y),
        (None, Some(pointer)) => held.push((id, pointer, x, y)),
        (None, None) => {}
    }
}

/// Pointer `id` is released or cancelled: it no longer holds a press.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn release(held: &HeldPresses, id: i32) {
    held.borrow_mut().retain(|h| h.0 != id);
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[allow(clippy::type_complexity)]
fn setup_canvas_events(
    canvas: &web_sys::HtmlCanvasElement,
    surface_id: usize,
    held: HeldPresses,
) -> (
    Vec<(
        &'static str,
        wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    )>,
    (
        &'static str,
        wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    ),
) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    let target: &web_sys::EventTarget = canvas.as_ref();

    // Pointer closures are collected (not forgotten) so they can be removed on
    // unmount. Each is stored with its event-type string for removeEventListener.
    let mut pointer_listeners: Vec<(&'static str, Closure<dyn FnMut(web_sys::Event)>)> = Vec::new();

    // Pointer events (deref to MouseEvent) cover mouse, touch, and pen on one
    // path — so a game/custom-render surface receives input on touch devices too.
    // The canvas carries `touch-action: none` (set at creation) so a touch drag
    // drives the surface instead of scrolling the page.

    // pointerdown — grab pointer capture so a drag keeps delivering moves/up even
    // if the contact leaves the canvas (SurfaceEvent names stay Mouse* for API
    // stability).
    {
        let canvas = canvas.clone();
        let held = held.clone();
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            event.stop_propagation();
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            let button = mouse_button_from_i16(event.button());
            set_focused_surface(Some(surface_id));
            let _ = canvas.set_pointer_capture(event.pointer_id());
            let pointer = pointer_of(&event);
            hold(&held, event.pointer_id(), Some(pointer), x, y);
            dispatch_surface_pointer(surface_id, PointerPhase::Down(button), x, y, pointer);
        });
        target
            .add_event_listener_with_callback("pointerdown", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointerdown", closure));
    }

    // pointerup — release the capture taken on pointerdown.
    {
        let canvas = canvas.clone();
        let held = held.clone();
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            let button = mouse_button_from_i16(event.button());
            let _ = canvas.release_pointer_capture(event.pointer_id());
            release(&held, event.pointer_id());
            dispatch_surface_pointer(
                surface_id,
                PointerPhase::Up(button),
                x,
                y,
                pointer_of(&event),
            );
        });
        target
            .add_event_listener_with_callback("pointerup", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointerup", closure));
    }

    // pointercancel — the browser took the pointer away; release capture and end
    // the interaction (a `PointerCancel`, or like an up for a surface without
    // pointer events, so it isn't left mid-drag).
    {
        let canvas = canvas.clone();
        let held = held.clone();
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            let _ = canvas.release_pointer_capture(event.pointer_id());
            release(&held, event.pointer_id());
            dispatch_surface_pointer_cancel(surface_id, x, y, pointer_of(&event));
        });
        target
            .add_event_listener_with_callback("pointercancel", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointercancel", closure));
    }

    // pointermove — none while the pointer is locked (#2092): its position
    // is held, and the motion arrives as `PointerMotion`, as on desktop.
    {
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            if crate::pointer_lock::is_locked() {
                return;
            }
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            hold(&held, event.pointer_id(), None, x, y);
            dispatch_surface_pointer(surface_id, PointerPhase::Move, x, y, pointer_of(&event));
        });
        target
            .add_event_listener_with_callback("pointermove", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointermove", closure));
    }

    // pointerenter
    {
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            dispatch_surface_event(surface_id, SurfaceEvent::MouseEnter { x, y });
        });
        target
            .add_event_listener_with_callback("pointerenter", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointerenter", closure));
    }

    // pointerleave
    {
        let closure = only::<web_sys::PointerEvent>(move |_event: web_sys::PointerEvent| {
            dispatch_surface_event(surface_id, SurfaceEvent::MouseLeave);
        });
        target
            .add_event_listener_with_callback("pointerleave", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointerleave", closure));
    }

    // wheel
    let wheel_listener = {
        let closure = only::<web_sys::WheelEvent>(move |event: web_sys::WheelEvent| {
            event.prevent_default();
            event.stop_propagation();
            let mouse: &web_sys::MouseEvent = event.as_ref();
            let x = mouse.offset_x() as f32;
            let y = mouse.offset_y() as f32;
            let delta_x = event.delta_x() as f32;
            let delta_y = event.delta_y() as f32;
            // Ctrl+wheel is how the browser reports a trackpad pinch (and a
            // mouse's zoom chord): a `Pinch` to a surface with pointer events.
            if mouse.ctrl_key() {
                // Lines (Firefox's mouse wheel) as the desktop counts them.
                let px = if event.delta_mode() == web_sys::WheelEvent::DOM_DELTA_LINE {
                    delta_y * 40.0
                } else {
                    delta_y
                };
                if dispatch_surface_zoom(surface_id, x, y, wheel_zoom_scale(px)) {
                    return;
                }
            }
            dispatch_surface_event(
                surface_id,
                SurfaceEvent::MouseWheel {
                    x,
                    y,
                    delta_x,
                    delta_y,
                },
            );
        });
        // Use non-passive listener so we can preventDefault on wheel
        let opts = web_sys::AddEventListenerOptions::new();
        opts.set_passive(false);
        target
            .add_event_listener_with_callback_and_add_event_listener_options(
                "wheel",
                closure.as_ref().unchecked_ref(),
                &opts,
            )
            .unwrap();
        ("wheel", closure)
    };

    (pointer_listeners, wheel_listener)
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[allow(clippy::type_complexity)]
fn setup_resize_observer(
    canvas: &web_sys::HtmlCanvasElement,
    surface_id: usize,
) -> (
    web_sys::ResizeObserver,
    wasm_bindgen::closure::Closure<dyn FnMut(js_sys::Array, wasm_bindgen::JsValue)>,
) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    let canvas_for_cb = canvas.clone();
    let callback = Closure::wrap(Box::new(move |entries: js_sys::Array, _observer: JsValue| {
        if let Some(entry) = entries.get(0).dyn_ref::<web_sys::ResizeObserverEntry>() {
            let rect = entry.content_rect();
            // Physical backing px = CSS px × devicePixelRatio, matching the
            // desktop convention that layout_size is physical. This is what makes
            // HiDPI correct out of the box for GPU (wgpu / WebGL) apps.
            let dpr = web_sys::window()
                .map(|w| w.device_pixel_ratio())
                .filter(|d| *d > 0.0)
                .unwrap_or(1.0);
            let width = (rect.width() * dpr).round() as u32;
            let height = (rect.height() * dpr).round() as u32;
            if width > 0 && height > 0 {
                // Size the canvas backing store to physical px so an app-owned
                // GPU context renders sharp. Skip when rinch owns a 2D context for
                // CPU blitting — web_blit_surface manages that path's dimensions
                // from the submitted frame instead.
                let owns_2d_ctx = SURFACE_REGISTRY.with(|reg| {
                    reg.borrow()
                        .iter()
                        .find(|s| s.id == surface_id)
                        .map(|s| s.canvas_ctx.borrow().is_some())
                        .unwrap_or(false)
                });
                if !owns_2d_ctx {
                    if canvas_for_cb.width() != width {
                        canvas_for_cb.set_width(width);
                    }
                    if canvas_for_cb.height() != height {
                        canvas_for_cb.set_height(height);
                    }
                }
                // Update layout size + fire the surface's resize callback on
                // change (after the canvas is sized, so the app reconfigures its
                // GPU surface against the correct backing store).
                update_layout_size_by_id(surface_id, width, height);
            }
        }
    }) as Box<dyn FnMut(js_sys::Array, JsValue)>);

    let observer = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()).unwrap();
    observer.observe(canvas);
    (observer, callback)
}

// ── #358: which surfaces reach the compositor, and which paint inline ────────

#[cfg(all(test, feature = "windowing"))]
pub(crate) mod compositor_routing_tests {
    use super::*;

    /// `renderer::GPU_PRESENTING` is process-global, and two tests below flip
    /// it on a `gpu-renderer` build while the other one asks it: each holds this for its
    /// whole body, or one reads the other's `true` halfway through.
    static PRESENTING: Mutex<()> = Mutex::new(());

    pub(crate) fn presenting_lock() -> std::sync::MutexGuard<'static, ()> {
        PRESENTING.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// #1768: under the software renderer (no GPU compositor) a surface's GPU
    /// render callback is not run; its ordinary render callback runs instead,
    /// it stays an inline surface, and its element carries no `data-viewport`.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    fn without_a_gpu_compositor_the_gpu_callback_falls_back_to_the_render_callback() {
        let _p = presenting_lock();
        crate::shell::renderer::set_gpu_presenting(false);
        let surface = create_render_surface();
        let (gpu_runs, cpu_runs): (std::rc::Rc<Cell<u32>>, std::rc::Rc<Cell<u32>>) =
            Default::default();
        {
            let g = gpu_runs.clone();
            surface.set_gpu_render_callback(move |_f| g.set(g.get() + 1));
            let c = cpu_runs.clone();
            surface.set_render_callback(move |_w, _x, _y| c.set(c.get() + 1));
        }
        assert!(!surface.gpu_frames_available());
        mount_render_surface(&surface);
        update_layout_rect_by_id(surface.id(), 0.0, 0.0, 16, 8);
        invoke_render_callbacks_for(&[surface.id()]);
        assert_eq!((gpu_runs.get(), cpu_runs.get()), (0, 1), "the fallback ran");
        assert!(is_inline_surface(&surface), "still painted inline");
        unregister_render_surface(surface.id());
    }

    /// The desktop GPU paint's surface steps, in `paint_gpu`'s order: size
    /// the surfaces (component surfaces from their painted boxes, then named
    /// viewports), run the window's callbacks.
    ///
    /// Returns the window's surfaces, the ids `paint_gpu` hands its
    /// collectors, so a test with two apps collects only its own (#2416).
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn paint_like_paint_gpu(app: &mut crate::app::RinchApp, s: f32) -> Vec<usize> {
        app.resolve_and_repaint(400.0, 300.0);
        let ids = app.window_surface_ids(s);
        for name in registered_viewport_names() {
            if let Some(v) = app.viewport_rect(&name) {
                update_layout_size(&name, (v.2 * s) as u32, (v.3 * s) as u32);
                update_layout_position(&name, v.0, v.1);
            }
        }
        invoke_window_render_callbacks(&ids);
        ids
    }

    #[cfg(feature = "gpu-renderer")]
    pub(super) fn test_gpu() -> &'static crate::shell::desktop::GpuHandle {
        static TEST_GPU: std::sync::OnceLock<crate::shell::desktop::GpuHandle> =
            std::sync::OnceLock::new();
        TEST_GPU.get_or_init(|| {
            crate::shell::desktop::gpu_handle_for_tests(|| {
                let instance = wgpu::Instance::new(
                    wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
                );
                let adapter = pollster::block_on(
                    instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
                )
                .expect("a GPU adapter");
                let (device, queue) =
                    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                        .expect("a device");
                let handle = crate::shell::desktop::GpuHandle::new(
                    Arc::new(device),
                    Arc::new(queue),
                    Arc::new(adapter),
                );
                (instance, handle)
            })
        })
    }

    /// An app with one `RenderSurface` in a wrapper of `style`, 400×300.
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn surface_app(
        surface: &RenderSurfaceHandle,
        style: &'static str,
    ) -> crate::app::RinchApp {
        let mounted = surface.clone();
        let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let wrap = scope.create_element("div");
            wrap.set_attribute("style", style);
            let node = RenderSurface {
                surface: Some(mounted.clone()),
            }
            .render(scope, &[]);
            wrap.append_child(&node);
            root.append_child(&wrap);
            root
        });
        app.mount_component(400.0, 300.0);
        app.resolve_and_repaint(400.0, 300.0);
        app
    }

    #[cfg(feature = "gpu-renderer")]
    type Sizes = std::rc::Rc<RefCell<Vec<(u32, u32)>>>;

    /// Frame sizes and resize-callback sizes of `surface`.
    #[cfg(feature = "gpu-renderer")]
    fn record(surface: &RenderSurfaceHandle) -> (Sizes, Sizes) {
        let (draws, resizes): (Sizes, Sizes) = Default::default();
        let d = draws.clone();
        surface.set_gpu_render_callback(move |f: &GpuSurfaceFrame<'_>| d.borrow_mut().push(f.size));
        let r = resizes.clone();
        surface.set_resize_callback(move |w, h| r.borrow_mut().push((w, h)));
        (draws, resizes)
    }

    /// Clear `f`'s target to `rgba` (0–255, premultiplied).
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn clear_to(f: &GpuSurfaceFrame<'_>, [r, g, b, a]: [u8; 4]) {
        let mut encoder = f.device.create_command_encoder(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: f.target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: r as f64 / 255.0,
                        g: g as f64 / 255.0,
                        b: b as f64 / 255.0,
                        a: a as f64 / 255.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        f.queue.submit(Some(encoder.finish()));
    }

    /// Paint `app` (400×300 at scale 1) the way the desktop GPU window does —
    /// the surface steps, the GPU frames registered with a Vello renderer and
    /// handed to paint, the document's scene rendered by that renderer — and
    /// read back the pixels at `at`.
    #[cfg(feature = "gpu-renderer")]
    fn render_pixels(
        app: &mut crate::app::RinchApp,
        vello: &mut vello::Renderer,
        at: &[(u32, u32)],
    ) -> Vec<[u8; 4]> {
        let gpu = test_gpu();
        let surfaces = paint_like_paint_gpu(app, 1.0);
        // The window's own registration (`WgpuRenderer::sync_surface_images`).
        let mut registry = crate::shell::desktop::SurfaceImages::default();
        let images = registry.sync(
            vello,
            collect_gpu_surface_frames(&surfaces)
                .into_iter()
                .map(|(id, texture, _)| (id, texture)),
        );
        rinch_dom::paint::set_surface_gpu_images(Some(images));
        // Video frames, inline as the GPU window installs them (#1768).
        app.install_gpu_viewport_frames(
            collect_viewport_frames_by_name(&surfaces),
            Some(Default::default()),
        );
        app.request_repaint();
        let scene = app.build_scene(1.0, (400, 300)).clone();
        crate::app::RinchApp::clear_viewport_frames();
        rinch_dom::paint::set_surface_gpu_images(None);
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 400,
                height: 300,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        vello
            .render_to_texture(
                &gpu.device,
                &gpu.queue,
                &scene,
                &view,
                &vello::RenderParams {
                    base_color: vello::peniko::Color::WHITE,
                    width: 400,
                    height: 300,
                    antialiasing_method: crate::gpu_antialiasing::scene_aa(),
                },
            )
            .expect("render");
        registry.sync(vello, std::iter::empty());
        let row = 1792u32; // 400 * 4 rounded up to 256
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * 300) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(300),
                },
            },
            wgpu::Extent3d {
                width: 400,
                height: 300,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit(Some(encoder.finish()));
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let data = buffer
            .slice(..)
            .get_mapped_range()
            .expect("the buffer is mapped");
        at.iter()
            .map(|&(x, y)| {
                let i = (y * row + x * 4) as usize;
                [data[i], data[i + 1], data[i + 2], data[i + 3]]
            })
            .collect()
    }

    #[cfg(feature = "gpu-renderer")]
    pub(super) fn vello_renderer() -> vello::Renderer {
        vello::Renderer::new(
            &test_gpu().device,
            vello::RendererOptions {
                antialiasing_support: vello::AaSupport::all(),
                use_cpu: false,
                num_init_threads: None,
                pipeline_cache: None,
            },
        )
        .expect("vello")
    }

    /// A page around a 100×60 red GPU surface at (50, 50), in `outer` (the
    /// surface's grandparent's style) and with `sibling` (an extra element
    /// after the surface's wrapper, if any).
    #[cfg(feature = "gpu-renderer")]
    fn element_page(
        surface: &RenderSurfaceHandle,
        outer: &'static str,
        wrap: &'static str,
        sibling: Option<&'static str>,
    ) -> crate::app::RinchApp {
        surface.set_gpu_render_callback(|f| clear_to(f, [255, 0, 0, 255]));
        let mounted = surface.clone();
        let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", outer);
            let w = scope.create_element("div");
            w.set_attribute("style", wrap);
            let node = RenderSurface {
                surface: Some(mounted.clone()),
            }
            .render(scope, &[]);
            w.append_child(&node);
            root.append_child(&w);
            if let Some(style) = sibling {
                let s = scope.create_element("div");
                s.set_attribute("style", style);
                root.append_child(&s);
            }
            root
        });
        app.mount_component(400.0, 300.0);
        app.resolve_and_repaint(400.0, 300.0);
        app
    }

    /// #1768 on a real GPU: the GPU frame is drawn **in the scene** as the
    /// `RenderSurface` element's content, so it behaves as any element does.
    /// Each row is a page and the pixels that show it; together they are the
    /// list of what the compositor-layer path got wrong or could not do
    /// (the hole was cut only from clipping ancestors, the layer ignored
    /// opacity and transforms). `#[ignore]`d: needs an adapter
    /// (`cargo test -p rinch --features gpu --lib -- --ignored gpu_render_callback`).
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_frames_are_drawn_as_elements() {
        let _p = presenting_lock();
        test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let mut vello = vello_renderer();
        const RED: [u8; 4] = [255, 0, 0, 255];
        const WHITE: [u8; 4] = [255, 255, 255, 255];
        type Case = (
            &'static str,
            &'static str,
            &'static str,
            Option<&'static str>,
            &'static [((u32, u32), [u8; 4])],
        );
        let cases: &[Case] = &[
            (
                "an opaque background on a non-clipping ancestor is beneath it",
                "width: 400px; height: 300px; background: rgb(0, 128, 0);",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
                None,
                &[((100, 80), RED), ((20, 20), [0, 128, 0, 255])],
            ),
            (
                "a rounded, clipping ancestor cuts its corner",
                "width: 400px; height: 300px;",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px; \
                 overflow: hidden; border-radius: 30px;",
                None,
                &[((100, 80), RED), ((51, 51), WHITE)],
            ),
            (
                "an ancestor's opacity applies",
                "width: 400px; height: 300px; opacity: 0.5;",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
                None,
                &[((100, 80), [255, 128, 128, 255])],
            ),
            (
                "a translucent element painted after it is above it",
                "width: 400px; height: 300px;",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
                Some(
                    "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px; \
                     background: rgba(0, 0, 255, 0.5);",
                ),
                &[((100, 80), [128, 0, 127, 255])],
            ),
            (
                "z-index orders it: a lower z-index element after it in the tree is beneath it",
                "width: 400px; height: 300px; position: relative;",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px; z-index: 1;",
                Some(
                    "position: absolute; left: 50px; top: 50px; width: 40px; height: 60px; \
                     background: rgb(0, 0, 255); z-index: 0;",
                ),
                // The sibling comes after the surface but sits below it (z 0 < 1).
                &[((60, 80), RED), ((130, 80), RED)],
            ),
            (
                "a transform on an ancestor moves and scales it",
                "width: 400px; height: 300px; transform: translate(100px, 100px) scale(0.5); \
                 transform-origin: 0 0;",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
                None,
                // Drawn at (125, 125)–(175, 155); its untransformed box is white.
                &[((150, 140), RED), ((60, 60), WHITE)],
            ),
            (
                // Review of #1861, item 3: the target was sized from the
                // rotated bounding box (60x100) and drawn `contain` into the
                // 100x60 box, so it covered 36x60 of it.
                "rotate(90deg) fills its rotated box",
                "width: 400px; height: 300px;",
                "position: absolute; left: 150px; top: 100px; width: 100px; height: 60px; \
                 transform: rotate(90deg);",
                None,
                // The rotated box spans x 170..230, y 80..180 on screen.
                &[((200, 130), RED), ((200, 88), RED), ((200, 172), RED)],
            ),
            (
                "rotate(30deg) fills its rotated box near its ends",
                "width: 400px; height: 300px;",
                "position: absolute; left: 150px; top: 100px; width: 100px; height: 60px; \
                 transform: rotate(30deg);",
                None,
                // Centre (200,130); local (-40, 0) is (165, 110).
                &[((200, 130), RED), ((165, 110), RED), ((235, 150), RED)],
            ),
            (
                "an overflow-clipping ancestor clips it",
                "width: 400px; height: 300px;",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 30px; \
                 overflow: hidden;",
                None,
                // The wrapper clips the 60px-tall surface... its box is 30 tall.
                &[((100, 60), RED), ((100, 85), WHITE)],
            ),
        ];
        let mut failures = Vec::new();
        for (label, outer, wrap, sibling, expect) in cases {
            let surface = create_render_surface();
            let mut app = element_page(&surface, outer, wrap, *sibling);
            let at: Vec<(u32, u32)> = expect.iter().map(|e| e.0).collect();
            let got = render_pixels(&mut app, &mut vello, &at);
            for ((xy, want), got) in expect.iter().zip(got) {
                let near = want.iter().zip(got).all(|(a, b)| a.abs_diff(b) <= 2);
                if !near {
                    failures.push(format!("{label}: at {xy:?} want {want:?} got {got:?}"));
                }
            }
            unregister_render_surface(surface.id());
        }
        crate::shell::renderer::set_gpu_presenting(false);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// Video on the GPU window is drawn in the scene too (#1768): its frame
    /// shows over an opaque, non-clipping ancestor's background, under an
    /// ancestor's opacity and under a translucent element painted after it.
    /// As a compositor layer it showed through clipping ancestors' backgrounds
    /// only and took no opacity, and this scene had no frame at all.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_video_frames_are_drawn_as_elements() {
        let _p = presenting_lock();
        test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let mut vello = vello_renderer();
        let video = create_video_surface("video-1768");
        // A 100x60 frame, opaque red: no letterbox in a 100x60 box.
        video
            .writer()
            .submit_frame(&[255u8, 0, 0, 255].repeat(100 * 60), 100, 60);
        let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute(
                "style",
                "width: 400px; height: 300px; background: rgb(0, 128, 0); opacity: 0.5;",
            );
            let v = scope.create_element("div");
            v.set_attribute("data-viewport", "video-1768");
            v.set_attribute(
                "style",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
            );
            root.append_child(&v);
            let over = scope.create_element("div");
            over.set_attribute(
                "style",
                "position: absolute; left: 100px; top: 50px; width: 50px; height: 60px; \
                 background: rgb(0, 0, 255);",
            );
            root.append_child(&over);
            root
        });
        app.mount_component(400.0, 300.0);
        app.resolve_and_repaint(400.0, 300.0);
        let px = render_pixels(&mut app, &mut vello, &[(75, 80), (125, 80), (20, 20)]);
        crate::shell::renderer::set_gpu_presenting(false);
        unregister_render_surface(video.id());
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2);
        assert!(
            near(px[0], [255, 128, 128, 255]),
            "the frame at half opacity: {:?}",
            px[0]
        );
        assert!(
            near(px[1], [128, 128, 255, 255]),
            "the element after it covers it: {:?}",
            px[1]
        );
        assert!(
            near(px[2], [128, 192, 128, 255]),
            "control: the background: {:?}",
            px[2]
        );
    }

    /// Review of #1861, item 4: the surface's own `border-radius` rounds its
    /// frame, as an `<img>`'s content and a video's frame are rounded — on
    /// the GPU route and the CPU one alike.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_frames_are_rounded_by_their_own_radius() {
        let _p = presenting_lock();
        test_gpu();
        let mut vello = vello_renderer();
        let mut results = Vec::new();
        for gpu in [true, false] {
            crate::shell::renderer::set_gpu_presenting(gpu);
            let surface = create_render_surface();
            surface.set_gpu_render_callback(|f| clear_to(f, [255, 0, 0, 255]));
            surface.set_render_callback(|writer, w, h| {
                writer.submit_frame(&[255, 0, 0, 255].repeat((w * h) as usize), w, h)
            });
            let mounted = surface.clone();
            let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
                let root = scope.create_element("div");
                let w = scope.create_element("div");
                w.set_attribute(
                    "style",
                    "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
                );
                let node = RenderSurface {
                    surface: Some(mounted.clone()),
                }
                .render(scope, &[]);
                node.set_style("border-radius", "30px");
                w.append_child(&node);
                root.append_child(&w);
                root
            });
            app.mount_component(400.0, 300.0);
            app.resolve_and_repaint(400.0, 300.0);
            if !gpu {
                // The CPU frame reaches paint as the window's software path
                // hands it: by id.
                paint_like_paint_gpu(&mut app, 1.0);
                rinch_dom::paint::set_surface_pixels(Some(collect_surface_pixels_by_id(
                    &registered_surface_ids(),
                )));
            }
            let px = render_pixels(&mut app, &mut vello, &[(100, 80), (51, 51)]);
            rinch_dom::paint::set_surface_pixels(None);
            unregister_render_surface(surface.id());
            results.push((gpu, px));
        }
        crate::shell::renderer::set_gpu_presenting(false);
        for (gpu, px) in results {
            assert_eq!(px[0], [255, 0, 0, 255], "gpu={gpu}: the frame");
            assert_eq!(px[1], [255, 255, 255, 255], "gpu={gpu}: the corner is cut");
        }
    }

    /// Review 3 of #1861: a surface is an element like an `<img>` — its
    /// background is rounded, its border and padding are painted around the
    /// frame, the frame fills the content box and is rounded by the inner
    /// radius. A 100×60 surface at (50, 50), red frame, on the GPU route and
    /// the CPU one.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_frames_sit_in_the_content_box() {
        let _p = presenting_lock();
        test_gpu();
        let mut vello = vello_renderer();
        const RED: [u8; 4] = [255, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 128, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        const WHITE: [u8; 4] = [255, 255, 255, 255];
        type Case = (&'static str, &'static str, &'static [((u32, u32), [u8; 4])]);
        let cases: &[Case] = &[
            (
                "a rounded background is rounded",
                "border-radius: 30px; background-color: rgb(0, 0, 255)",
                &[((100, 80), RED), ((51, 51), WHITE)],
            ),
            (
                "a square border is painted around the frame",
                "border: 5px solid rgb(0, 128, 0)",
                &[
                    ((52, 80), GREEN),
                    ((100, 52), GREEN),
                    ((100, 80), RED),
                    ((56, 80), RED),
                ],
            ),
            (
                "a rounded border: the frame is cut by the inner radius",
                "border: 5px solid rgb(0, 128, 0); border-radius: 20px",
                // Radius 20 and a 5px border: the inner corner circle has
                // radius 15, centred at (70, 70). (58, 58) lies in the border
                // ring (well off its edges); (57, 65) inside the inner curve — where an outer-radius
                // clip of the content box (centre (75, 75), radius 20) would
                // cut the frame.
                &[
                    ((100, 80), RED),
                    ((52, 80), GREEN),
                    ((51, 51), WHITE),
                    ((58, 58), GREEN),
                    ((57, 65), RED),
                ],
            ),
            (
                "padding is the background around the frame",
                "padding: 10px; background-color: rgb(0, 0, 255)",
                &[
                    ((55, 80), BLUE),
                    ((100, 55), BLUE),
                    ((100, 80), RED),
                    ((61, 80), RED),
                ],
            ),
        ];
        let mut failures = Vec::new();
        for (label, style, expect) in cases {
            for gpu in [true, false] {
                crate::shell::renderer::set_gpu_presenting(gpu);
                let surface = create_render_surface();
                surface.set_gpu_render_callback(|f| clear_to(f, [255, 0, 0, 255]));
                surface.set_render_callback(|writer, w, h| {
                    writer.submit_frame(&[255, 0, 0, 255].repeat((w * h) as usize), w, h)
                });
                let mounted = surface.clone();
                let style: &'static str = style;
                let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
                    let root = scope.create_element("div");
                    let w = scope.create_element("div");
                    w.set_attribute(
                        "style",
                        "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
                    );
                    let node = RenderSurface {
                        surface: Some(mounted.clone()),
                    }
                    .render(scope, &[]);
                    node.set_style("box-sizing", "border-box");
                    for decl in style.split(';') {
                        if let Some((k, v)) = decl.split_once(':') {
                            node.set_style(k.trim(), v.trim());
                        }
                    }
                    w.append_child(&node);
                    root.append_child(&w);
                    root
                });
                app.mount_component(400.0, 300.0);
                app.resolve_and_repaint(400.0, 300.0);
                if !gpu {
                    paint_like_paint_gpu(&mut app, 1.0);
                    rinch_dom::paint::set_surface_pixels(Some(collect_surface_pixels_by_id(
                        &registered_surface_ids(),
                    )));
                }
                let at: Vec<(u32, u32)> = expect.iter().map(|e| e.0).collect();
                let got = render_pixels(&mut app, &mut vello, &at);
                rinch_dom::paint::set_surface_pixels(None);
                for ((xy, want), got) in expect.iter().zip(got) {
                    if !want.iter().zip(got).all(|(a, b)| a.abs_diff(b) <= 2) {
                        failures.push(format!(
                            "{label} gpu={gpu}: at {xy:?} want {want:?} got {got:?}"
                        ));
                    }
                }
                unregister_render_surface(surface.id());
            }
        }
        crate::shell::renderer::set_gpu_presenting(false);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// The frame is sized from the content box: a 100×60 surface with a 5px
    /// border and 10px padding gets a 70×30 frame (at scale 1).
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_target_is_the_content_box() {
        let _p = presenting_lock();
        test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let surface = create_render_surface();
        surface.set_continuous(false);
        let mounted = surface.clone();
        let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let w = scope.create_element("div");
            w.set_attribute(
                "style",
                "position: absolute; left: 0; top: 0; width: 100px; height: 60px;",
            );
            let node = RenderSurface {
                surface: Some(mounted.clone()),
            }
            .render(scope, &[]);
            node.set_style("box-sizing", "border-box");
            node.set_style("border", "5px solid green");
            node.set_style("padding", "10px");
            w.append_child(&node);
            root.append_child(&w);
            root
        });
        app.mount_component(400.0, 300.0);
        app.resolve_and_repaint(400.0, 300.0);
        let (draws, _) = record(&surface);
        paint_like_paint_gpu(&mut app, 1.0);
        let d = draws.borrow().clone();
        crate::shell::renderer::set_gpu_presenting(false);
        unregister_render_surface(surface.id());
        assert_eq!(d, vec![(70, 30)]);
        assert_eq!(surface.layout_size(), (70, 30));
    }

    /// Review of #1861, item 2: the atlas share held only for the surfaces
    /// drawing in a paint, so 14 stacked 4K on-demand surfaces mounted one by
    /// one kept their full-size targets, together past the whole atlas, and
    /// Vello silently dropped the last (topmost) one. A target of a new size
    /// is a resize: every surface is redrawn at the share, the top one is
    /// drawn, and a surface shrunk under pressure is drawn at full size again
    /// once the others are gone.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_atlas_share_holds_for_idle_surfaces() {
        let _p = presenting_lock();
        test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let mut vello = vello_renderer();
        const N: usize = 14;
        const SHOWN: &str = "position: absolute; left: 0; top: 0; width: 3840px; height: 2160px;";
        const HIDDEN: &str =
            "display: none; position: absolute; left: 0; top: 0; width: 3840px; height: 2160px;";
        let surfaces: Vec<_> = (0..N).map(|_| create_render_surface()).collect();
        for (i, s) in surfaces.iter().enumerate() {
            s.set_continuous(false);
            let c = if i == N - 1 {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            };
            s.set_gpu_render_callback(move |f| clear_to(f, c));
        }
        let mounted = surfaces.clone();
        let wraps: std::rc::Rc<RefCell<Vec<NodeHandle>>> = Default::default();
        let w2 = wraps.clone();
        let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            for (i, s) in mounted.iter().enumerate() {
                let w = scope.create_element("div");
                w.set_attribute("style", if i < 4 { SHOWN } else { HIDDEN });
                let node = RenderSurface {
                    surface: Some(s.clone()),
                }
                .render(scope, &[]);
                w.append_child(&node);
                root.append_child(&w);
                w2.borrow_mut().push(w);
            }
            root
        });
        app.mount_component(400.0, 300.0);
        app.resolve_and_repaint(400.0, 300.0);
        render_pixels(&mut app, &mut vello, &[(200, 150)]);
        let full = surfaces[0]
            .gpu_target
            .borrow()
            .as_ref()
            .map(|t| (t.texture.width(), t.texture.height()));
        let mut top = [0; 4];
        for i in 4..N {
            wraps.borrow()[i].set_attribute("style", SHOWN);
            top = render_pixels(&mut app, &mut vello, &[(200, 150)])[0];
        }
        let total: f64 = surfaces
            .iter()
            .filter_map(|s| {
                let t = s.gpu_target.borrow();
                t.as_ref()
                    .map(|t| t.texture.width() as f64 * t.texture.height() as f64)
            })
            .sum();
        // The others go; the first surface has room again.
        for i in 4..N {
            wraps.borrow()[i].set_attribute("style", HIDDEN);
        }
        render_pixels(&mut app, &mut vello, &[(200, 150)]);
        let after = surfaces[0]
            .gpu_target
            .borrow()
            .as_ref()
            .map(|t| (t.texture.width(), t.texture.height()));
        crate::shell::renderer::set_gpu_presenting(false);
        for s in &surfaces {
            unregister_render_surface(s.id());
        }
        assert_eq!(
            full,
            Some((3840, 2160)),
            "control: 4 surfaces fit at full size"
        );
        assert_eq!(top, [0, 0, 255, 255], "the topmost of 14 is drawn");
        assert!(
            total <= GPU_FRAME_ATLAS_BUDGET,
            "every target, drawing or idle, within the share: {total}"
        );
        assert_eq!(after, full, "sharp again once there is room");
    }

    /// Review of #1861, item 5: a GPU surface whose pacing was never set ran
    /// its callback on every paint and damaged its box each time, so a caret
    /// blink re-rendered it. Unset, it is on demand: a quiet paint runs
    /// nothing and leaves no fresh frame.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_unset_pacing_is_on_demand() {
        let _p = presenting_lock();
        test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let surface = create_render_surface();
        let mut app = surface_app(
            &surface,
            "position: absolute; left: 0; top: 0; width: 30px; height: 20px;",
        );
        let (draws, _) = record(&surface);
        let surfaces = paint_like_paint_gpu(&mut app, 1.0);
        let first = collect_gpu_surface_frames(&surfaces);
        paint_like_paint_gpu(&mut app, 1.0);
        let surfaces = paint_like_paint_gpu(&mut app, 1.0);
        let quiet = collect_gpu_surface_frames(&surfaces);
        surface.request_frame();
        paint_like_paint_gpu(&mut app, 1.0);
        let n = draws.borrow().len();
        crate::shell::renderer::set_gpu_presenting(false);
        unregister_render_surface(surface.id());
        assert!(first[0].2, "the first frame is fresh");
        assert!(!quiet[0].2, "quiet paints draw nothing new");
        assert_eq!(n, 2, "the first frame and the requested one");
    }

    /// Review of #1861, item 1: a window re-created by hide/show requested a
    /// device of its own while `gpu_handle()` kept the first, so surfaces
    /// drew on one device and were registered with a renderer on the other.
    /// Once rinch has published its device, every later window presents with
    /// it (and its instance and adapter).
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn a_later_window_presents_with_the_shared_device() {
        let gpu = test_gpu();
        let (_, adapter, device, queue) =
            crate::shell::desktop::shared_gpu_stack_for_tests().expect("a shared stack");
        assert!(Arc::ptr_eq(&device, &gpu.device), "the same device");
        assert!(Arc::ptr_eq(&queue, &gpu.queue), "the same queue");
        assert!(Arc::ptr_eq(&adapter, &gpu.adapter), "the same adapter");
    }

    /// Scrolling moves it and clips it: a 100×60 surface at the top of a
    /// 100×40 scroller's 160px of content, scrolled down 30px, shows its
    /// bottom 30 rows at the scroller's top and nothing above.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_frames_scroll_with_their_scroller() {
        let _p = presenting_lock();
        test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let mut vello = vello_renderer();
        let surface = create_render_surface();
        surface.set_gpu_render_callback(|f| clear_to(f, [255, 0, 0, 255]));
        let mounted = surface.clone();
        let scroller: std::rc::Rc<RefCell<Option<NodeHandle>>> = Default::default();
        let slot = scroller.clone();
        let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let sc = scope.create_element("div");
            sc.set_attribute(
                "style",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 40px; \
                 overflow: auto; --rinch-scrollbar-width: none;",
            );
            let content = scope.create_element("div");
            content.set_attribute("style", "width: 100px; height: 160px;");
            let w = scope.create_element("div");
            w.set_attribute("style", "width: 100px; height: 60px;");
            let node = RenderSurface {
                surface: Some(mounted.clone()),
            }
            .render(scope, &[]);
            w.append_child(&node);
            content.append_child(&w);
            sc.append_child(&content);
            root.append_child(&sc);
            *slot.borrow_mut() = Some(sc);
            root
        });
        app.mount_component(400.0, 300.0);
        app.resolve_and_repaint(400.0, 300.0);
        let at = [(100, 55), (100, 85), (100, 45)];
        let before = render_pixels(&mut app, &mut vello, &at);
        scroller.borrow().as_ref().unwrap().set_scroll_top(30.0);
        let after = render_pixels(&mut app, &mut vello, &at);
        crate::shell::renderer::set_gpu_presenting(false);
        unregister_render_surface(surface.id());
        let (red, white) = ([255, 0, 0, 255], [255, 255, 255, 255]);
        assert_eq!(
            before,
            vec![red, red, white],
            "unscrolled: fills the scroller"
        );
        assert_eq!(after[0], red, "scrolled: its last 30 rows at the top");
        assert_eq!(after[1], white, "below them, the empty content");
        assert_eq!(after[2], white, "nothing above the scroller");
    }

    /// Review of #1861, D1: under a transform the surface took two sizes a
    /// paint while it was a layer. In the scene it is sized once, from its
    /// painted (transformed) box, as a CPU surface always was: one frame, one
    /// resize.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_under_a_transform_has_one_size() {
        let _p = presenting_lock();
        test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let surface = create_render_surface();
        surface.set_continuous(false);
        let mut app = surface_app(
            &surface,
            "position: absolute; left: 10px; top: 10px; width: 40px; height: 20px; \
             transform: scale(2); transform-origin: 0 0;",
        );
        let (draws, resizes) = record(&surface);
        for _ in 0..4 {
            paint_like_paint_gpu(&mut app, 1.0);
        }
        let (d, r) = (draws.borrow().clone(), resizes.borrow().clone());
        crate::shell::renderer::set_gpu_presenting(false);
        unregister_render_surface(surface.id());
        assert_eq!(d, vec![(80, 40)], "one frame, at the painted size");
        assert_eq!(r, vec![(80, 40)], "one resize");
    }

    /// Review of #1861, D2: a surface wider than the device's largest texture
    /// (or Vello's 8192 px atlas) panicked in `create_texture`, or would be
    /// silently dropped by the atlas. The target is clamped, aspect kept; the
    /// scene scales it up into the surface's box.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_target_is_clamped_to_the_device_limit() {
        let _p = presenting_lock();
        let gpu = test_gpu();
        let max = gpu
            .device
            .limits()
            .max_texture_dimension_2d
            .min(VELLO_ATLAS_SIDE);
        crate::shell::renderer::set_gpu_presenting(true);
        let surface = create_render_surface();
        surface.set_continuous(false);
        let mut app = surface_app(
            &surface,
            "position: absolute; left: 0px; top: 0px; width: 4200px; height: 100px;",
        );
        let (draws, _) = record(&surface);
        paint_like_paint_gpu(&mut app, 2.0);
        let d = draws.borrow().clone();
        crate::shell::renderer::set_gpu_presenting(false);
        unregister_render_surface(surface.id());
        assert!(8400 > max, "control: past this device's limit ({max})");
        assert_eq!(surface.layout_size(), (8400, 200), "the surface's own size");
        let (w, h) = d[0];
        assert_eq!(w, max, "clamped to the limit");
        assert_eq!(
            h,
            (200.0 * max as f64 / 8400.0).floor() as u32,
            "aspect kept"
        );
    }

    /// Too many large GPU frames for Vello's image atlas (which would drop
    /// what it cannot place, silently): all are drawn, smaller, together
    /// within the atlas share, each keeping its aspect.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_frames_share_the_atlas() {
        let _p = presenting_lock();
        test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let surfaces: Vec<_> = (0..5).map(|_| create_render_surface()).collect();
        let records: Vec<_> = surfaces.iter().map(record).collect();
        let mounted = surfaces.clone();
        let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            for s in &mounted {
                let w = scope.create_element("div");
                w.set_attribute("style", "width: 3840px; height: 2160px;");
                let node = RenderSurface {
                    surface: Some(s.clone()),
                }
                .render(scope, &[]);
                w.append_child(&node);
                root.append_child(&w);
            }
            root
        });
        app.mount_component(400.0, 300.0);
        paint_like_paint_gpu(&mut app, 1.0);
        let sizes: Vec<(u32, u32)> = records.iter().map(|(d, _)| d.borrow()[0]).collect();
        crate::shell::renderer::set_gpu_presenting(false);
        for s in &surfaces {
            unregister_render_surface(s.id());
        }
        let total: f64 = sizes.iter().map(|&(w, h)| w as f64 * h as f64).sum();
        const { assert!(5.0 * 3840.0 * 2160.0 > GPU_FRAME_ATLAS_BUDGET) }; // control: past the share
        assert!(
            total <= GPU_FRAME_ATLAS_BUDGET,
            "together within the share: {sizes:?}"
        );
        assert!(sizes.iter().all(|&s| s == sizes[0]), "all alike: {sizes:?}");
        let (w, h) = sizes[0];
        assert!(
            (w as f64 / h as f64 - 16.0 / 9.0).abs() < 0.01,
            "aspect kept: {w}x{h}"
        );
        assert!(w < 3840, "smaller than asked");
    }

    /// Review of #1861, D3: an app texture registered with
    /// `set_texture_source` after the GPU callback had drawn was taken for
    /// rinch's own and drawn into. The GPU target is the surface's own now:
    /// the frame's format is always its texture's.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_never_draws_into_an_app_texture() {
        let _p = presenting_lock();
        let gpu = test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let surface = create_render_surface();
        surface.set_continuous(false);
        let mut app = surface_app(
            &surface,
            "position: absolute; left: 0; top: 0; width: 30px; height: 20px;",
        );
        type Formats = std::rc::Rc<RefCell<Vec<(wgpu::TextureFormat, wgpu::TextureFormat)>>>;
        let seen: Formats = Default::default();
        let s = seen.clone();
        surface.set_gpu_render_callback(move |f: &GpuSurfaceFrame<'_>| {
            s.borrow_mut().push((f.format, f.texture.format()))
        });
        paint_like_paint_gpu(&mut app, 1.0);
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("app"),
            size: wgpu::Extent3d {
                width: 30,
                height: 20,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        surface.set_texture_source(tex, view, 30, 20);
        surface.request_frame();
        paint_like_paint_gpu(&mut app, 1.0);
        let seen = seen.borrow().clone();
        crate::shell::renderer::set_gpu_presenting(false);
        unregister_render_surface(surface.id());
        assert_eq!(seen.len(), 2);
        for (declared, actual) in seen {
            assert_eq!(declared, actual, "the frame's format is its texture's");
        }
    }

    /// The in-scene route end to end: a frame at the painted physical size,
    /// collected as a GPU frame (fresh once), the element inline with no
    /// `data-viewport`, on-demand pacing, a new target on resize, and the
    /// CPU fallback once the renderer is software.
    #[cfg(feature = "gpu-renderer")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_render_callback_frames_go_to_the_scene() {
        let _p = presenting_lock();
        test_gpu();
        crate::shell::renderer::set_gpu_presenting(true);
        let surface = create_render_surface();
        surface.set_continuous(false);
        let cpu_runs: std::rc::Rc<Cell<u32>> = Default::default();
        let c = cpu_runs.clone();
        surface.set_render_callback(move |_w, _x, _y| c.set(c.get() + 1));
        let mut app = surface_app(
            &surface,
            "position: absolute; left: 13px; top: 7px; width: 30px; height: 20px;",
        );
        let (draws, _) = record(&surface);
        paint_like_paint_gpu(&mut app, 2.0);
        assert_eq!(
            *draws.borrow(),
            vec![(60, 40)],
            "one frame at the physical size"
        );
        let frames = collect_gpu_surface_frames(&registered_surface_ids());
        assert_eq!(frames.len(), 1);
        assert_eq!((frames[0].0, frames[0].2), (surface.id(), true), "fresh");
        assert_eq!((frames[0].1.width(), frames[0].1.height()), (60, 40));
        assert!(
            !collect_gpu_surface_frames(&registered_surface_ids())[0].2,
            "fresh once"
        );
        assert!(is_inline_surface(&surface), "an inline element");
        assert_eq!(
            app.viewport_rect(surface.viewport_name()),
            None,
            "no data-viewport"
        );
        paint_like_paint_gpu(&mut app, 2.0);
        assert_eq!(draws.borrow().len(), 1, "a quiet paint draws nothing");
        paint_like_paint_gpu(&mut app, 3.0);
        assert_eq!(draws.borrow().last(), Some(&(90, 60)), "a new size draws");
        assert_eq!(cpu_runs.get(), 0, "the CPU callback did not run");
        crate::shell::renderer::set_gpu_presenting(false);
        surface.request_frame();
        paint_like_paint_gpu(&mut app, 3.0);
        assert_eq!(cpu_runs.get(), 1, "software: the CPU fallback runs");
        assert!(
            collect_gpu_surface_frames(&registered_surface_ids()).is_empty(),
            "and no GPU frame is drawn"
        );
        unregister_render_surface(surface.id());
    }

    /// The whole table from `surface_takes_compositor_path`'s doc comment,
    /// pinned in both columns regardless of which backend this build is.
    ///
    /// The asymmetry is the point: on software the frame would otherwise be
    /// written over the finished pixel buffer, on top of any overlay above it;
    /// on GPU the layers go down *first* and the UI blends over them, so video
    /// genuinely belongs on the compositor there. Video does not since #1768:
    /// in the scene it is an element.
    #[test]
    fn the_backend_routing_table() {
        const SOFTWARE: bool = false;
        const GPU: bool = true;
        // (is a `RenderSurface` component, is video)
        const RENDER_SURFACE: (bool, bool) = (true, false);
        const VIDEO: (bool, bool) = (false, true);
        const GAME_VIEWPORT: (bool, bool) = (false, false);

        for (label, (inline, video), gpu, expected) in [
            ("RenderSurface / software", RENDER_SURFACE, SOFTWARE, false),
            ("RenderSurface / gpu", RENDER_SURFACE, GPU, false),
            ("video / software", VIDEO, SOFTWARE, false),
            ("video / gpu", VIDEO, GPU, false),
            ("GameViewport / software", GAME_VIEWPORT, SOFTWARE, false),
            ("GameViewport / gpu", GAME_VIEWPORT, GPU, true),
        ] {
            assert_eq!(
                surface_takes_compositor_path(inline, video, gpu),
                expected,
                "{label} takes the compositor path? expected {expected}"
            );
        }
    }

    /// A video surface's frame is collected by name for inline painting, and —
    /// on software — is *not* also handed to the blit that would write it over
    /// the finished UI. That double delivery is #358.
    #[test]
    fn a_video_frame_goes_to_the_inline_map_and_off_the_software_blit() {
        let _presenting = presenting_lock();
        let video = create_video_surface("test-video");
        video.writer().submit_frame(&[10, 20, 30, 255], 1, 1);

        let by_name = collect_viewport_frames_by_name(&registered_surface_ids());
        assert!(
            !by_name.holes.contains("test-video"),
            "video punches no hole: it paints its own black letterbox (#354)"
        );
        let frame = by_name
            .frames
            .get("test-video")
            .expect("the video frame is collected by viewport name");
        assert_eq!((frame.width, frame.height), (1, 1));
        assert_eq!(*frame.data, vec![10, 20, 30, 255]);

        let blitted = collect_surface_frames();
        assert!(
            !blitted.iter().any(|(name, ..)| name == "test-video"),
            "video never reaches the compositor path: inline on software (#358) \
             and, since #1768, in the scene on GPU"
        );

        // On a `gpu-renderer` build presenting on the GPU too: collected by name for
        // the scene, not blitted (#1768; it was a compositor layer).
        #[cfg(feature = "gpu-renderer")]
        {
            crate::shell::renderer::set_gpu_presenting(true);
            video.writer().submit_frame(&[10, 20, 30, 255], 1, 1);
            let blitted = collect_surface_frames();
            let by_name = collect_viewport_frames_by_name(&registered_surface_ids());
            crate::shell::renderer::set_gpu_presenting(false);
            assert!(
                !blitted.iter().any(|(name, ..)| name == "test-video"),
                "a gpu build presenting on the GPU draws video in the scene"
            );
            assert!(by_name.frames.contains_key("test-video"));
        }

        unregister_render_surface(video.id());
    }

    /// #361: a `GameViewport` follows video. On software its frame is
    /// collected by name for inline painting and never reaches the post-paint
    /// blit, which wrote it over every HUD, modal and dropdown above it; on GPU
    /// it keeps the compositor layer it has always had.
    #[test]
    fn a_game_viewport_frame_paints_inline_on_software() {
        let _presenting = presenting_lock();
        let game = create_render_surface_with_name("game");
        game.writer().submit_frame(&[1, 2, 3, 255], 1, 1);

        let software = !has_gpu_compositor();
        let inline = collect_viewport_frames_by_name(&registered_surface_ids());
        assert_eq!(
            inline.frames.contains_key("game"),
            software,
            "a GameViewport's frame is painted inline on software only"
        );
        assert_eq!(
            inline.holes.contains("game"),
            software,
            "and, painted inline, it still punches its hole"
        );
        game.writer().submit_frame(&[1, 2, 3, 255], 1, 1);
        assert_eq!(
            collect_surface_frames()
                .iter()
                .any(|(name, ..)| name == "game"),
            !software,
            "a GameViewport reaches the compositor path on GPU only"
        );

        // A `gpu-renderer` build decides at run time: once the GPU renderer presents,
        // the same surface is a compositor layer again and nothing is inline.
        #[cfg(feature = "gpu-renderer")]
        {
            crate::shell::renderer::set_gpu_presenting(true);
            game.writer().submit_frame(&[1, 2, 3, 255], 1, 1);
            let inline = collect_viewport_frames_by_name(&registered_surface_ids());
            game.writer().submit_frame(&[1, 2, 3, 255], 1, 1);
            let layers = collect_surface_frames();
            crate::shell::renderer::set_gpu_presenting(false);
            assert!(inline.frames.is_empty() && inline.holes.is_empty());
            assert!(layers.iter().any(|(name, ..)| name == "game"));
        }

        unregister_render_surface(game.id());
    }

    /// And a `RenderSurface` component keeps its own inline path, by id.
    #[test]
    fn a_render_surface_component_is_still_collected_by_id() {
        let _presenting = presenting_lock();
        let surface = create_render_surface();
        mount_render_surface(&surface);
        surface.writer().submit_frame(&[9, 9, 9, 255], 1, 1);

        assert!(
            collect_surface_pixels_by_id(&registered_surface_ids()).contains_key(&surface.id())
        );
        assert!(
            collect_viewport_frames_by_name(&registered_surface_ids())
                .frames
                .is_empty()
        );
        assert!(collect_surface_frames().is_empty());

        unregister_render_surface(surface.id());
    }

    /// #349: a registered surface that unregisters asks for a redraw — the
    /// paint that takes its frame off the screen — and an id that names no
    /// registered surface asks for none.
    ///
    /// The callback is process-global and other tests' surfaces reach it from
    /// their own threads, so it records *who* called.
    #[test]
    fn unregistering_a_registered_surface_asks_for_a_redraw() {
        use std::sync::{Arc, Mutex};
        use std::thread::ThreadId;
        let _redraw = REDRAW_CALLBACK_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let callers: Arc<Mutex<Vec<ThreadId>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = callers.clone();
        set_redraw_callback(
            None,
            Arc::new(move || {
                sink.lock().unwrap().push(std::thread::current().id());
            }),
        );
        let me = std::thread::current().id();
        let mine = || callers.lock().unwrap().iter().filter(|t| **t == me).count();

        // No frame submitted: the only thing that can ask is the unregister.
        let game = create_render_surface_with_name("game-349-redraw");
        assert_eq!(mine(), 0, "positive control: registering asks for nothing");
        unregister_render_surface(game.id());
        assert_eq!(mine(), 1, "the surface that went asked once");
        unregister_render_surface(game.id());
        assert_eq!(mine(), 1, "an id that is not registered asks for nothing");

        clear_redraw_callback(None);
    }
}

/// Held by every test that installs the process-global redraw callback, so
/// one test's `clear_redraw_callback` cannot land inside another's count.
#[cfg(all(test, feature = "windowing"))]
pub(crate) static REDRAW_CALLBACK_TEST_LOCK: Mutex<()> = Mutex::new(());

// ── #1768: how often the render callback runs ───────────────────────────────

#[cfg(all(test, feature = "windowing"))]
mod pacing_tests_1768 {
    use super::*;
    use std::rc::Rc;
    use std::thread::ThreadId;

    /// Every row of the rule, both functions, each pacing.
    #[test]
    fn the_pacing_rule() {
        for (continuous, requested, draws) in [
            (None, false, true),
            (None, true, true),
            (Some(true), false, true),
            (Some(true), true, true),
            (Some(false), false, false),
            (Some(false), true, true),
        ] {
            assert_eq!(
                draws_this_frame(continuous, requested),
                draws,
                "draws? continuous={continuous:?} requested={requested}"
            );
        }
        for (continuous, requested_since, next) in [
            (None, false, false),
            (None, true, true),
            (Some(true), false, true),
            (Some(false), false, false),
            (Some(false), true, true),
        ] {
            assert_eq!(
                wants_next_frame(continuous, requested_since),
                next,
                "next frame? continuous={continuous:?} requested={requested_since}"
            );
        }
    }

    struct Probe {
        surface: RenderSurfaceHandle,
        calls: Rc<Cell<u32>>,
    }

    /// A mounted surface whose callback counts its runs; `ask_again` makes the
    /// callback call `request_frame` on its first `n` runs.
    fn probe(ask_again: u32) -> Probe {
        let surface = create_render_surface();
        let calls: Rc<Cell<u32>> = Rc::default();
        let (c, me) = (calls.clone(), surface.clone());
        surface.set_render_callback(move |_w, _x, _y| {
            c.set(c.get() + 1);
            if c.get() <= ask_again {
                me.request_frame();
            }
        });
        mount_render_surface(&surface);
        Probe { surface, calls }
    }

    fn frame(p: &Probe) -> u32 {
        let before = p.calls.get();
        invoke_render_callbacks_for(&[p.surface.id()]);
        p.calls.get() - before
    }

    /// Counts this thread's calls to the redraw callback.
    fn redraws() -> (impl Fn() -> usize, std::sync::MutexGuard<'static, ()>) {
        let guard = REDRAW_CALLBACK_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let callers: Arc<Mutex<Vec<ThreadId>>> = Arc::default();
        let sink = callers.clone();
        set_redraw_callback(
            None,
            Arc::new(move || {
                sink.lock().unwrap().push(std::thread::current().id());
            }),
        );
        let me = std::thread::current().id();
        (
            move || callers.lock().unwrap().iter().filter(|t| **t == me).count(),
            guard,
        )
    }

    #[test]
    fn an_on_demand_surface_draws_at_each_new_size_and_each_request() {
        let (asked, _g) = redraws();
        let p = probe(0);
        p.surface.set_continuous(false);
        assert_eq!(frame(&p), 0, "not measured yet: nothing to draw");
        update_layout_rect_by_id(p.surface.id(), 3.0, 5.0, 40, 30);
        assert_eq!(frame(&p), 1, "the first size draws once");
        assert_eq!(frame(&p), 0, "an unrelated paint draws nothing");
        assert_eq!(frame(&p), 0);
        update_layout_rect_by_id(p.surface.id(), 3.0, 5.0, 41, 30);
        assert_eq!(frame(&p), 1, "a new size draws once");
        update_layout_rect_by_id(p.surface.id(), 9.0, 7.0, 41, 30);
        assert_eq!(frame(&p), 0, "a move at the same size draws nothing");

        let before = asked();
        p.surface.request_frame();
        p.surface.request_frame();
        assert_eq!(asked(), before + 2, "a request asks the window for a paint");
        assert_eq!(frame(&p), 1, "two requests before a frame are one frame");
        assert_eq!(frame(&p), 0);
        assert_eq!(
            asked(),
            before + 2,
            "a drawn request asks for no further paint"
        );
        unregister_render_surface(p.surface.id());
        clear_redraw_callback(None);
    }

    #[test]
    fn a_callback_that_requests_a_frame_gets_the_next_paint() {
        let (asked, _g) = redraws();
        let p = probe(2);
        p.surface.set_continuous(false);
        update_layout_rect_by_id(p.surface.id(), 0.0, 0.0, 8, 8);
        let before = asked();
        assert_eq!(frame(&p), 1);
        assert_eq!(
            asked(),
            before + 1,
            "asked inside the callback, asked once after it"
        );
        assert_eq!(frame(&p), 1, "the requested frame draws");
        assert_eq!(frame(&p), 1, "and the one it requested");
        assert_eq!(asked(), before + 2, "the third run asked for nothing");
        assert_eq!(frame(&p), 0, "so the fourth paint draws nothing");
        unregister_render_surface(p.surface.id());
        clear_redraw_callback(None);
    }

    #[test]
    fn a_continuous_surface_draws_every_paint_and_asks_for_the_next() {
        let (asked, _g) = redraws();
        let p = probe(0);
        update_layout_rect_by_id(p.surface.id(), 0.0, 0.0, 8, 8);
        let before = asked();
        p.surface.set_continuous(true);
        assert_eq!(asked(), before + 1, "turning it on asks for a paint");
        for i in 0..3 {
            assert_eq!(frame(&p), 1, "paint {i} draws");
            assert_eq!(asked(), before + 2 + i, "and asks for the next");
        }
        p.surface.set_continuous(false);
        assert_eq!(frame(&p), 0, "on demand again: nothing requested");
        unregister_render_surface(p.surface.id());
        clear_redraw_callback(None);
    }

    /// Positive control for the two above: the original pacing draws at every
    /// paint and asks for none of its own.
    #[test]
    fn the_original_pacing_draws_every_paint_and_asks_for_none() {
        let (asked, _g) = redraws();
        let p = probe(0);
        update_layout_rect_by_id(p.surface.id(), 0.0, 0.0, 8, 8);
        let before = asked();
        for _ in 0..3 {
            assert_eq!(frame(&p), 1);
        }
        assert_eq!(asked(), before, "no paint asked for");
        unregister_render_surface(p.surface.id());
        clear_redraw_callback(None);
    }

    #[test]
    fn layout_rect_reports_the_position_it_was_given() {
        let p = probe(0);
        assert_eq!(p.surface.layout_rect(), (0.0, 0.0, 0, 0));
        update_layout_rect_by_id(p.surface.id(), 12.5, 7.0, 30, 20);
        assert_eq!(p.surface.layout_rect(), (12.5, 7.0, 30, 20));
        unregister_render_surface(p.surface.id());
    }
}

#[cfg(all(test, feature = "video"))]
#[path = "video_surface_lifetime_tests.rs"]
mod video_surface_lifetime_tests;

#[cfg(all(test, feature = "gpu-renderer"))]
#[path = "render_surface_device_loss_1788_tests.rs"]
mod device_loss_1788_tests;

#[cfg(all(test, feature = "gpu-renderer", software_shell))]
#[path = "split_runtime_1865_tests.rs"]
mod split_runtime_1865_tests;

/// #2416: each document keeps its own focused surface, so focusing one in
/// one window does not take the other window's away.
#[cfg(test)]
mod focused_surface_per_document_tests {
    use super::*;

    #[test]
    fn a_documents_focused_surface_is_its_own() {
        {
            let _a = rinch_core::push_dispatching_doc(21);
            set_focused_surface(Some(1001));
            assert_eq!(focused_surface_id(), Some(1001));
        }
        {
            let _b = rinch_core::push_dispatching_doc(22);
            assert_eq!(
                focused_surface_id(),
                None,
                "the other document's is not its own"
            );
            set_focused_surface(Some(1002));
        }
        {
            let _a = rinch_core::push_dispatching_doc(21);
            assert_eq!(
                focused_surface_id(),
                Some(1001),
                "kept while the other focused one"
            );
            set_focused_surface(None);
            assert_eq!(focused_surface_id(), None);
        }
        let _b = rinch_core::push_dispatching_doc(22);
        assert_eq!(focused_surface_id(), Some(1002));
        set_focused_surface(None);
    }

    /// Focus set from outside any document (the web, an embed host) is seen
    /// by a document that has none of its own.
    #[test]
    fn focus_from_outside_any_document_is_everyones() {
        set_focused_surface(Some(1003));
        {
            let _doc = rinch_core::push_dispatching_doc(23);
            assert_eq!(focused_surface_id(), Some(1003));
        }
        set_focused_surface(None);
        assert_eq!(focused_surface_id(), None);
    }
}

#[cfg(all(test, feature = "windowing", feature = "gpu-renderer"))]
#[path = "render_surface_frame_release_tests.rs"]
mod frame_release_tests;
