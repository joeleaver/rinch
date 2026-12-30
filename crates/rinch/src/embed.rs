//! Game engine integration API.
//!
//! This module provides [`RinchContext`] for embedding rinch UI into an
//! existing game engine or custom render loop. The game owns the wgpu
//! `Device`/`Queue`/`Surface` and frame loop; rinch provides UI as a Vello
//! scene that can be composited on top of game content.
//!
//! # Architecture
//!
//! ```text
//! Game loop:
//!   1. Collect platform events
//!   2. ctx.update(&events)        // rinch processes input, updates layout
//!   3. game.render()              // render game scene
//!   4. overlay.render(&device, &queue, &mut ctx) // render rinch UI to texture
//!   5. composite game + UI        // blit both to swapchain
//! ```
//!
//! # Two integration patterns
//!
//! - **Full overlay (HUD)**: Rinch covers the entire window. Use
//!   [`RinchContext::wants_mouse`] / [`wants_keyboard`](RinchContext::wants_keyboard)
//!   to decide whether input goes to the game or UI.
//!
//! - **Split layout**: Rinch renders toolbars/panels around a
//!   [`GameViewport`] hole. Query the viewport rect with
//!   [`RinchContext::viewport_rect`] and render the game into that region.
//!
//! # Input methods (IME)
//!
//! The host owns the window, so it owns the platform input method. After each
//! [`update`](RinchContext::update), [`RinchContext::take_ime_change`] says
//! whether to switch it on (a text field, an editor or an `on_ime` target took
//! focus), move its candidate box (the caret moved), or switch it off; feed
//! the composition back in as `PlatformEvent::Ime` events on the next update.
//!
//! # Example
//!
//! ```ignore
//! use rinch::embed::{RinchContext, RinchContextConfig, RinchOverlayRenderer};
//! use rinch::prelude::*;
//!
//! let mut ctx = RinchContext::new(
//!     RinchContextConfig {
//!         width: 1280,
//!         height: 720,
//!         scale_factor: 1.0,
//!         theme: None,
//!     },
//!     game_ui,
//! );
//!
//! // In your game loop:
//! let actions = ctx.update(&platform_events);
//! let ui = overlay.render(&device, &queue, &mut ctx);
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use peniko::Color;
use vello::{RenderParams, Renderer as VelloRenderer, Scene};
use wgpu::{
    Device, Extent3d, Queue, Texture, TextureDescriptor, TextureDimension, TextureFormat,
    TextureUsages, TextureView, TextureViewDescriptor,
};

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::element::ThemeProviderProps;
use rinch_platform::{AppAction, PlatformEvent};

use crate::app::RinchApp;
use crate::app::hit_testing::hit_test;
pub use crate::app::{ImeChange, ImeState};
use crate::font::{AppFont, FontData};
pub use crate::host_texture::{
    HostTexture, HostTextureError, HostTextureImages, HostTextureOptions, TextureAlpha,
    TextureRefresh, host_texture,
};
#[cfg(feature = "windowing")]
pub use crate::window_request::WindowRequest;
/// The rect type of [`ImeState::cursor_area`].
pub use rinch_core::ElementBounds;

#[cfg(feature = "windowing")]
pub(crate) mod window_requests;

mod context;
#[cfg(feature = "debug")]
mod debug;
mod host;
mod overlay;
mod scene;

#[cfg(feature = "debug")]
pub use debug::ScreenshotRequest;
pub use overlay::{OverlayCheck, RinchOverlayRenderer};

// ── LayoutRect ───────────────────────────────────────────────────────────────

/// A layout rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

// ── RinchContextConfig ───────────────────────────────────────────────────────

/// Configuration for creating a [`RinchContext`].
pub struct RinchContextConfig {
    /// Initial viewport width in physical pixels.
    pub width: u32,
    /// Initial viewport height in physical pixels.
    pub height: u32,
    /// Display scale factor (e.g. 2.0 for Retina).
    pub scale_factor: f64,
    /// Optional theme configuration. When `None`, the default theme is used
    /// (if the `theme` feature is enabled).
    pub theme: Option<ThemeProviderProps>,
    /// Fonts (TTF/OTF bytes) to register **before** the component mounts, so the
    /// very first layout/paint pass has glyphs.
    ///
    /// This is the correct hook for environments with no system fonts — most
    /// importantly **wasm32/WebGPU**, where the platform provides no fallback
    /// font and text would otherwise render as zero glyphs. (Registering a font
    /// *after* [`RinchContext::new`] via [`register_font`](RinchContext::register_font)
    /// is too late for the initial mount.)
    ///
    /// Each is font data that declares nothing
    /// ([`RinchApp::register_font_data`]): reachable by its own family name,
    /// a last-resort fallback for every script, and the answer to the generic
    /// slots of its own class **only where the platform left them empty** —
    /// on wasm, the first sans-serif face becomes `sans-serif`; on a desktop,
    /// whose platform fills every slot, no generic changes (#2102). A face
    /// meant to answer a generic the platform already fills is claimed with
    /// [`RinchContext::register_app_font`].
    ///
    /// The bytes may be `'static` (`BYTES.into()`) or owned — a `Vec<u8>`, an
    /// `Arc<[u8]>`, a `Blob<u8>` ([`FontData`]) — and an owned face is dropped
    /// with the context (#2101).
    pub fonts: Vec<FontData>,
}

// ── RinchContext ──────────────────────────────────────────────────────────────

/// The next [`RinchContext::overlay_frame`] stamp, shared by every context so
/// that a stamp names one frame of one context (#1976). Starts at 1: `0` is
/// "no frame".
static NEXT_SLICED_STAMP: AtomicU64 = AtomicU64::new(1);

/// Handle to an embedded rinch UI.
///
/// Created once during game initialization. The game loop calls [`update`]
/// each frame with platform events, then reads the Vello [`Scene`] via
/// [`scene`] for compositing.
///
/// [`update`]: RinchContext::update
/// [`scene`]: RinchContext::scene
pub struct RinchContext {
    app: RinchApp,
    size: (u32, u32),
    scale_factor: f64,
    dirty: Arc<AtomicBool>,
    /// When the focused editor's caret next toggles, as of the last
    /// [`update`](RinchContext::update) — see [`RinchContext::next_wake`].
    next_wake: Option<rinch_platform::Instant>,
    /// The IME state [`take_ime_change`](RinchContext::take_ime_change) last
    /// reported, which its next answer is the change from.
    ime_reported: ImeState,
    /// The `RenderSurface` ids in this context's document, as of the last
    /// [`scene`](RinchContext::scene): what its surface pass drives, and what
    /// `update` / `needs_update` ask about a new frame for.
    surface_ids: Vec<usize>,
    /// How many `scene()` calls ran the surface pass — see
    /// [`RinchContext::surface_pass_count`].
    surface_passes: u64,
    /// The stamp of the last frame [`overlay_frame`](Self::overlay_frame)
    /// painted, `0` before the first: unique across every context, so a
    /// [`RinchOverlayRenderer`] that holds a different one holds another
    /// frame, or none (#1976).
    sliced_stamp: u64,
    /// The scale, logical size and surface size of the last overlay frame: a
    /// partial frame is one of the same three (#3933).
    overlay_geometry: Option<scene::OverlayGeometry>,
    /// The GPU textures the host registered for `data-host-texture`
    /// elements, by name (#2082).
    host_textures: crate::host_texture::HostTextures,
    /// The host's waker, while it has one ([`RinchContext::set_waker`]).
    waker: Option<rinch_core::HostWaker>,
    /// This context's signal-change subscription. Multi-subscriber: several
    /// concurrent contexts (plus a mounted shell/web root) each hold their own,
    /// and dropping this context detaches only its own callback — creating or
    /// dropping context B never silences context A (issue #134).
    _signal_change_sub: rinch_core::SignalChangeSubscription,
}

/// Cross-thread dispatcher for an embedded context: queue only.
///
/// An embedded host's frame loop is usually turning — it calls
/// [`RinchContext::update`] every frame, which drains the queue — and one that
/// sleeps is woken by the queue itself ([`RinchContext::set_waker`]).
fn queue_on_main_thread(f: Box<dyn FnOnce() + Send>) {
    rinch_core::queue_main_callback(f);
}

impl Drop for RinchContext {
    fn drop(&mut self) {
        // Clear this context's store/context namespace so its stores don't
        // outlive it (issue #136). The thread-global root 0 — and every other
        // context's namespace — is untouched.
        let key = self.app.doc_key();
        if key != 0 {
            rinch_core::clear_context_for_root(key);
        }
    }
}

// ── Debug integration ───────────────────────────────────────────────────────

/// Re-export screenshot utilities for game engine integration.
///
/// The two gates differ because the items do: `encode_png` is plain CPU work,
/// while `capture_texture_rgba` reads back a wgpu texture and is
/// `#[cfg(feature = "gpu-renderer")]`. Re-exporting both on `debug` alone meant `rinch`
/// with `debug` + `embed` and *without* `gpu` did not compile at all — a
/// combination nothing in the workspace or CI had ever built, because
/// `cargo test --workspace` unifies `rinch/gpu` on from `examples/game-embed`.
/// Found by naming `debug` on CI's gated-test line for #401's pins.
#[cfg(all(feature = "debug", feature = "gpu-renderer"))]
pub use crate::shell::screenshot::capture_texture_rgba;
#[cfg(feature = "debug")]
pub use crate::shell::screenshot::encode_png;

// ── GameViewport component ───────────────────────────────────────────────────

/// A transparent placeholder that marks a region for game rendering.
///
/// Place this component in your rinch UI layout wherever you want the game
/// scene to show through. Use [`RinchContext::viewport_rect`] to query
/// the computed layout rect and render your game into that region.
///
/// The viewport is the **base layer** (#1866): its box (its own
/// `border-radius`, clipped and transformed as the element is) is
/// transparent in [`RinchOverlayRenderer::render`]'s texture, so nothing
/// painted beneath it — ancestor backgrounds, earlier siblings — covers the
/// game, and anything painted after it — its children, later siblings,
/// popups — draws over it. ([`RinchContext::scene`] clears it in the
/// scene.) A debug build warns once
/// where that cannot hold: the viewport inside an `opacity < 1`, `mask-image`
/// or `filter` group, or under a rotation, scale or skew.
///
/// The component renders as a transparent, **hittable** `div`. Hittability is
/// what routes input: [`RinchContext::wants_mouse`] hit-tests the DOM and walks
/// up from the hit node looking for `data-viewport`, so a pointer that lands on
/// the hole answers "the game owns this" (issue #207). The transparent
/// background and `pointer-events: auto` come from the UA stylesheet rule for
/// `[data-viewport]`, not from an inline style, so passing `style:` (which
/// *replaces* the style attribute) can neither restore nor break them.
///
/// To hand a region back to the UI, declare `pointer-events: none` on the
/// viewport yourself — an author declaration still wins over the UA default.
///
/// # Example
///
/// ```ignore
/// use rinch::prelude::*;
/// use rinch::embed::GameViewport;
///
/// #[component]
/// fn game_ui() -> NodeHandle {
///     rsx! {
///         div { style: "display: flex; flex-direction: column; height: 100%;",
///             div { class: "toolbar", "Tools here" }
///             div { style: "display: flex; flex: 1;",
///                 div { style: "width: 200px;", "Side panel" }
///                 GameViewport { name: "main", style: "flex: 1;" }
///             }
///             div { class: "status-bar", "Status" }
///         }
///     }
/// }
/// ```
pub fn game_viewport(__scope: &mut RenderScope, name: &str) -> NodeHandle {
    let div = __scope.create_element("div");
    div.set_attribute("class", "rinch-game-viewport");
    div.set_attribute("data-viewport", name);
    div
}

/// Component struct for `GameViewport` — use in RSX as `GameViewport { name: "main" }`.
#[derive(Debug, Default)]
pub struct GameViewport {
    /// Name used to query this viewport's rect via [`RinchContext::viewport_rect`].
    pub name: String,
    /// `true` has the viewport's render surface, made before or after, set the
    /// pace of its window, as
    /// [`RenderSurfaceHandle::set_pace`](crate::render_surface::RenderSurfaceHandle::set_pace)
    /// does. `false` leaves the handle's own setting alone. No effect in an
    /// embedded context. A literal outside `rsx!` that does not name it ends
    /// in `..Default::default()`.
    pub pace: bool,
}

impl rinch_core::Component for GameViewport {
    fn render(&self, scope: &mut RenderScope, _children: &[NodeHandle]) -> NodeHandle {
        if self.pace {
            crate::render_surface::mount_pacing_viewport(&self.name);
            let name = self.name.clone();
            scope.on_cleanup(move || crate::render_surface::unmount_pacing_viewport(&name));
        }
        game_viewport(scope, &self.name)
    }
}
