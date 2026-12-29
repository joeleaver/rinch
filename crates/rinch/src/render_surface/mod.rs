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

// One module per responsibility (#3052); every item keeps its path here.
mod binding;
mod callbacks;
mod component;
mod dispatch;
mod events;
mod frames;
#[cfg(feature = "gpu-renderer")]
mod gpu_frames;
#[cfg(surface_gpu)]
mod gpu_types;
mod handle;
mod layout;
#[cfg(feature = "gpu-renderer")]
mod placed_pixels;
mod raw;
#[cfg(feature = "windowing")]
mod redraw;
mod registry;
mod shared;
mod status;
#[cfg(feature = "gpu-renderer")]
mod texture_slots;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web_events;
mod writer;

pub use binding::*;
pub use callbacks::*;
pub use component::*;
pub use dispatch::*;
pub use events::*;
pub use frames::*;
#[cfg(feature = "gpu-renderer")]
pub use gpu_frames::*;
#[cfg(surface_gpu)]
pub use gpu_types::*;
pub use handle::*;
pub use layout::*;
#[cfg(feature = "gpu-renderer")]
pub(crate) use placed_pixels::*;
pub(crate) use raw::*;
#[cfg(feature = "windowing")]
pub(crate) use redraw::*;
pub use registry::*;
pub(crate) use shared::*;
pub use status::*;
#[cfg(feature = "gpu-renderer")]
pub use texture_slots::SurfaceTexture;
#[cfg(feature = "gpu-renderer")]
pub(crate) use texture_slots::*;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) use web::*;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) use web_events::pointer_of;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web_events::*;
pub use writer::*;

// ── Surface ID counter ───────────────────────────────────────────────────────

static NEXT_SURFACE_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

fn next_surface_id() -> usize {
    NEXT_SURFACE_ID.fetch_add(1, Ordering::Relaxed)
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

// ── #358: which surfaces reach the compositor, and which paint inline ────────

#[cfg(all(test, feature = "windowing"))]
pub(crate) mod compositor_routing_tests;

#[cfg(all(test, feature = "windowing", feature = "gpu-renderer"))]
mod gpu_element_tests;

#[cfg(all(test, feature = "windowing", feature = "gpu-renderer"))]
mod gpu_atlas_tests;

/// Request a frame for `surface`, on the interface thread `home`: a repaint of
/// the window that shows it, directly, bypassing the event loop queue, or for an
/// embedded context a call to its host's waker. A surface on another thread than
/// the windows' never redraws a window (#3895).
#[cfg_attr(not(feature = "windowing"), allow(unused_variables))]
fn request_repaint(surface: usize, home: rinch_core::HostThread) {
    #[cfg(feature = "windowing")]
    if home.is_main() {
        redraw::repaint_window(surface);
    }
    home.call_wakers();
}

/// Show a surface's new texture: see [`frame_ready`].
#[cfg(feature = "gpu-renderer")]
fn texture_ready(surface: usize, home: rinch_core::HostThread) {
    frame_ready(surface, home, FrameKind::Texture);
}

/// Show a surface's new CPU frame: by its window's presenter thread when that
/// composites it with no paint (#3894), else as [`request_repaint`].
fn pixels_ready(surface: usize, home: rinch_core::HostThread) {
    #[cfg(feature = "gpu-renderer")]
    frame_ready(surface, home, FrameKind::Pixels);
    #[cfg(not(feature = "gpu-renderer"))]
    request_repaint(surface, home);
}

/// Show a surface's new frame: by its window's presenter thread when that
/// composites it with no paint (#3894), else as [`request_repaint`].
#[cfg(feature = "gpu-renderer")]
fn frame_ready(surface: usize, home: rinch_core::HostThread, kind: FrameKind) {
    if home.is_main() && redraw::present_frame(surface, kind) {
        home.call_wakers();
        return;
    }
    request_repaint(surface, home);
}

/// Held by every test that installs the process-global redraw callback, so
/// one test's `clear_redraw_callback` cannot land inside another's count.
#[cfg(all(test, feature = "windowing"))]
pub(crate) static REDRAW_CALLBACK_TEST_LOCK: Mutex<()> = Mutex::new(());

/// The window of a test that holds [`REDRAW_CALLBACK_TEST_LOCK`] and a
/// presenter thread. Not the main window (`None`): that one is every other
/// test's too, on its own thread and with no lock. A surface no window shows
/// wakes it, each paint of a `RinchRuntime` says which surfaces it shows, and
/// hiding one takes its presenter thread and its callback away.
#[cfg(all(test, feature = "windowing", feature = "gpu-renderer"))]
pub(crate) const TEST_WINDOW: Option<u64> = Some(38_940);

// ── #1768: how often the render callback runs ───────────────────────────────

#[cfg(all(test, feature = "windowing"))]
mod pacing_tests_1768;

#[cfg(all(test, feature = "video"))]
mod video_surface_lifetime_tests;

#[cfg(all(test, feature = "gpu-renderer"))]
mod device_loss_1788_tests;

#[cfg(all(test, feature = "gpu-renderer"))]
pub(crate) mod free_answers_3894_tests;

#[cfg(all(test, feature = "gpu-renderer", software_shell))]
#[path = "../split_runtime_1865_tests.rs"]
mod split_runtime_1865_tests;

/// #2416: each document keeps its own focused surface, so focusing one in
/// one window does not take the other window's away.
#[cfg(test)]
mod focused_surface_per_document_tests;

#[cfg(all(test, feature = "windowing", feature = "gpu-renderer"))]
mod frame_release_tests;
