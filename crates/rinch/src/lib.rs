#![allow(clippy::collapsible_if)]
// See the identical attribute (and its rationale) in `rinch-core/src/lib.rs`
// (#598, #372): Android's target spec has no native ELF thread-local support,
// so `std::sys::thread_local` erases the const/non-const distinction
// `missing_const_for_thread_local` checks for before the lint ever runs, and it
// fires on this target on statics that are already `const { .. }`.
#![cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]
//! Rinch - A lightweight cross-platform GUI library for Rust.
//!
//! Rinch provides a reactive GUI framework using HTML/CSS for layout
//! and Vello for rendering. It uses fine-grained reactive rendering -
//! only the affected DOM nodes are updated when signals change.
//!
//! # Quick Start
//!
//! ```ignore
//! use rinch::prelude::*;
//!
//! #[component]
//! fn app() -> NodeHandle {
//!     let count = Signal::new(0);
//!
//!     rsx! {
//!         div {
//!             // Closure syntax {|| ...} creates reactive Effects
//!             p { "Count: " {|| count.get().to_string()} }
//!             button {
//!                 onclick: move || count.update(|n| *n += 1),
//!                 "Increment"
//!             }
//!         }
//!     }
//! }
//! ```
//!
//! # State Management
//!
//! Rinch uses fine-grained reactive primitives for state management.
//! Components run **once** to build the DOM, and reactive Effects
//! handle all subsequent updates surgically.
//!
//! | Primitive | Purpose |
//! |-----------|---------|
//! | [`Signal`] | Reactive state that triggers effects |
//! | [`Effect`] | Side effects that auto-track signal dependencies |
//! | [`Memo`] | Memoized computed values with auto-tracking |
//! | [`derived`] | Shorthand for creating a Memo |
//! | `create_context` | Share state across components |
//! | `use_context` | Access shared context values |

#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub mod app;

/// xdg-activation tokens for programs the app starts (#2501); the API is
/// re-exported through [`windows`](mod@windows).
#[cfg(any(feature = "windowing", feature = "android"))]
mod activation;

/// The xdg-activation token of the input a tray or notification callback
/// answers (#3115); re-exported through [`windows`](mod@windows) and
/// `notification`.
#[cfg(any(feature = "windowing", feature = "android", feature = "notifications"))]
mod input_token;
#[cfg(all(test, feature = "testing", feature = "windowing"))]
mod input_token_window_tests;

#[cfg(all(test, feature = "gpu-renderer", target_os = "linux"))]
mod release_tier_tests;

/// Per-frame performance counters (`RINCH_PERF`, the `perf_stats` debug
/// command, [`app::RinchApp::last_frame_perf`]): rinch-dom's, and on the
/// desktop each window's ([`perf::windows`], #2657). Guide:
/// `docs/src/guide/performance.md`.
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub mod perf {
    #[cfg(feature = "windowing")]
    pub use crate::window_perf::{PassPerf, WindowPerf, pass, reset_windows, windows};
    pub use rinch_dom::perf::*;
}

/// The [`App`] builder — the single entry point that composes every startup
/// option (issue #493). Also built for `wasm32`, where `rinch_web::AppExt`
/// runs it in the browser (issue #1769).
#[cfg(any(
    feature = "windowing",
    all(feature = "android", target_os = "android"),
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub mod app_builder;

/// How often CSS animations draw, and whether they run in a hidden window
/// (#3328, #3329).
pub mod animation_policy;
/// The preferred colour scheme (#3277): the desktop's light/dark setting, the app's override.
pub mod color_scheme;
#[doc(hidden)]
pub use color_scheme::set_system_color_scheme_here;
pub use color_scheme::{ColorScheme, color_scheme, set_color_scheme, set_system_color_scheme};
/// The windows' accessibility trees, while an assistive technology listens.
#[cfg(feature = "a11y")]
mod a11y;
/// The window's composited frame handed to the app on the GPU (#2215); the
/// API is re-exported through [`window`].
#[cfg(feature = "gpu-renderer")]
mod composited_frame;
/// The ProseMirror-style desktop rich-text editor view. Part of the `windowing`
/// feature; implements `rinch_editor_core::EditorView` over rinch-dom primitives.
#[cfg(feature = "windowing")]
pub mod editor;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub mod embed;
pub use animation_policy::{
    animate_while_hidden, max_animation_rate, set_animate_while_hidden, set_max_animation_rate,
};
/// The antialiasing the GPU renderer draws a window's scene with (#2286).
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub mod gpu_antialiasing;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub use gpu_antialiasing::{GpuAntialiasing, gpu_antialiasing, set_gpu_antialiasing};
/// Present pacing by Wayland frame callbacks (#2669).
#[cfg(feature = "gpu-renderer")]
pub use shell::frame_pacing::{WaylandFramePacing, set_wayland_frame_pacing};
#[cfg(any(feature = "gpu-renderer", feature = "embed", feature = "android-gpu"))]
mod device_life;
#[cfg(any(
    feature = "gpu-renderer",
    all(feature = "android-gpu", target_os = "android"),
    web_gpu
))]
mod device_recovery;
/// Submitting to the shared device's queue while a surface is configured (#3891).
#[cfg(any(
    feature = "gpu-renderer",
    feature = "embed",
    feature = "android-gpu",
    web_gpu
))]
mod gpu_submit;
#[cfg(surface_gpu)]
pub use gpu_submit::{GpuSubmitGuard, gpu_submit_guard};
/// How many frames a GPU renderer lets the GPU work on at once (#2688).
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub mod gpu_frames_in_flight;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub use gpu_frames_in_flight::{gpu_frames_in_flight, set_gpu_frames_in_flight};
/// How long the GPU drew the interface's paints (#3894).
#[cfg(feature = "gpu-renderer")]
mod paint_gpu_time;
#[cfg(feature = "gpu-renderer")]
pub use paint_gpu_time::{PaintGpuTime, paint_gpu_time};
/// The threads a GPU renderer compiles its shaders on (#2468).
#[cfg(any(feature = "gpu-renderer", feature = "embed", feature = "android-gpu"))]
pub mod gpu_init;
#[cfg(any(feature = "gpu-renderer", feature = "embed", feature = "android-gpu"))]
pub use gpu_init::{gpu_init_threads, set_gpu_init_threads};
/// Files from the user on the desktop and the web (issue #1771): the
/// `FilePicker` and the `LocalFile`(file::LocalFile)s an
/// `ondropfiles` handler receives.
pub mod file;
/// Focus-target registration for custom keyboard-owning components (issue #147).
/// Gated with [`app`], whose focus arbiter it serves.
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub mod focus_registry;
/// App-bundled fonts: the bytes a build carries and the CSS names they answer to.
/// Built on every target (a web build accepts them in `App::fonts` and ignores
/// them, #1769); only the desktop, Android and embed hosts register them.
pub mod font;
#[cfg(feature = "windowing")]
mod font_warmup;
/// The device configuration of the GPU render callback, shared by the desktop
/// (`shell::desktop`) and the web (`web_gpu`) halves (#1768).
#[cfg(surface_gpu)]
mod gpu_device;
/// Which GPU rinch draws with when there is more than one (#3364).
#[cfg(surface_gpu)]
mod gpu_preference;
#[cfg(surface_gpu)]
pub use gpu_preference::GpuPreference;
/// Host-owned GPU textures shown by embedded elements (#2082); the API is
/// re-exported through [`embed`].
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod host_texture;
/// `Menu`(menu::Menu) / `MenuItem`(menu::MenuItem) and the DOM menu bar.
///
/// Deliberately **not** gated on `windowing`: the declaration types and the
/// DOM renderer are platform-independent, which is what lets a `rinch-web` app
/// mount the same menus in a browser. The `muda` builders inside it are gated
/// on `native-menus` instead. See the module docs.
pub mod menu;
/// The connected outputs (monitors) and their changes (issue #2414):
/// [`outputs`], reactive.
#[cfg(feature = "windowing")]
pub mod outputs;
/// Pointer lock and raw pointer motion (#2092); the API is re-exported through
/// [`window`].
mod pointer_lock;
/// Popup windows (#2552): [`open_popup`], [`popups_supported`],
/// [`PopupProps`], [`PopupAnchor`].
#[cfg(feature = "windowing")]
pub mod popup;
pub mod raw_input;
/// Reduced motion (#2209): the OS's setting, the app's override
/// ([`App::reduced_motion`]) and the reactive
/// [`prefers_reduced_motion`].
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub mod reduced_motion;
pub mod render_surface;
#[cfg(any(feature = "windowing", feature = "android"))]
pub mod shell;
/// A build without windows has no shell, but its native dialogs, hotkeys and
/// notifications still belong to the operating system's main thread.
#[cfg(all(
    not(any(feature = "windowing", feature = "android")),
    any(desktop_dialogs, feature = "global-hotkeys", feature = "notifications")
))]
mod shell {
    pub(crate) mod event_host;
}
/// Partial frames on the GPU (#1718), shared by the desktop window and the
/// embed overlay (#3933).
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub(crate) mod partial_frame;
#[cfg(feature = "windowing")]
pub(crate) mod size_limits;
/// The split-layer compositor and a window's split surfaces (#1865), shared
/// by the desktop GPU window and the embed overlay (#1866).
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub(crate) mod split_compositor;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub(crate) mod split_frame;
#[cfg(feature = "windowing")]
mod startup_pages;
/// The system font watch behind [`font::watch_system_fonts`] (#2486, #2537).
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
mod system_font_watch;
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub use reduced_motion::{prefers_reduced_motion, set_reduced_motion};
#[doc(hidden)]
pub mod text_menu;
/// Text rasterization: the app's choice ([`App::text_rasterization`](app_builder::App::text_rasterization))
/// and the OS's text settings it follows (#2286).
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub mod text_rasterization;
/// The GPU render callback's WebGPU device in the browser (#1768).
#[cfg(web_gpu)]
pub mod web_gpu;
/// Window-level facts and acts that work on the desktop and in the browser
/// alike (issue #1770): [`open_url`],
/// [`set_window_title`], and the reactive
/// [`scale_factor`], [`window_size`], [`window_physical_size`],
/// [`safe_area_insets`], [`keyboard_inset`] and [`window_focused`], and the user's zoom ([`set_zoom`], [`zoom()`]).
pub mod window;
/// The app's windows (#2416): [`open_window`], [`WindowHandle`], [`windows`](fn@windows),
/// [`ExitWhen`] and [`exit`].
#[cfg(feature = "windowing")]
mod window_handle;
#[cfg(feature = "windowing")]
pub use popup::{PopupAnchor, PopupError, PopupProps, open_popup, popups_supported};
#[cfg(feature = "windowing")]
mod window_perf;
// The request type `rinch::testing` and `rinch::embed` hand out (#2801).
#[cfg(all(
    feature = "windowing",
    any(feature = "testing", feature = "embed", feature = "gpu-renderer")
))]
mod window_request;
/// Which window roles the display offers (#2659); the API is re-exported
/// through [`window`].
mod window_roles;
#[cfg(feature = "windowing")]
pub mod windows;
/// The user's zoom; the API is re-exported through [`window`].
mod zoom;
/// What `rsx!`'s `Window { … }` element calls (#2416).
#[cfg(feature = "windowing")]
#[doc(hidden)]
pub use window_handle::window_component as __window_component;
#[cfg(feature = "windowing")]
pub use window_handle::{ExitWhen, WindowHandle, exit, open_window, windows};
#[cfg(all(feature = "android", not(feature = "windowing")))]
pub mod windows_stub;

#[cfg(feature = "image-network")]
pub mod image_loader;
mod logging;
pub use logging::{init_logging, init_logging_with_filter};

// A headless harness for an app's own tests (#2553): mount, send input
// through the shell's dispatch, read the document.
#[cfg(all(feature = "testing", feature = "windowing"))]
pub mod testing;

/// The browser's timer backend, task scheduler and poll drain (issue #1956).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web_runtime;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use web_runtime::install_web_runtime;

/// Install the browser's runtime (timers, tasks, poll drain) for a page that
/// mounts no rinch DOM. On native targets there is nothing to install — the
/// timer thread, the main-thread queue and the host's per-frame poll drain are
/// built in — so this is a no-op, there so a cross-platform app can call it at
/// startup with no `#[cfg(target_arch = "wasm32")]` of its own.
///
/// A WASI guest (`wasm32-wasip1`) is not a browser either: rinch's browser
/// halves are gated on `target_os = "unknown"`, so a guest that embeds rinch's
/// components links no wasm-bindgen, and this is a no-op there too. Its host
/// has no rinch frame loop of its own to lend, so the guest installs the hooks
/// itself, through `rinch_core::set_timer_backend`,
/// `rinch_core::task::set_task_scheduler` and
/// `rinch_core::reactive::set_poll_waker`, as the web runtime does.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn install_web_runtime() {}

/// Image loading: the `ImageLoader` an app implements to
/// answer for its own URL schemes (`register_image_scheme`,
/// or [`App::image_scheme`](crate::App::image_scheme) on the builder), and
/// `reload_image` to have a source that failed, or
/// changed, loaded again; `release_unused_images` to let go at once of the
/// pictures no element shows; and `register_rgba` to show decoded pixels the app
/// holds under a name (`<img src="rinch-image:name">`).
pub mod image {
    pub use rinch_core::image::{
        DecodedImageError, ImageLoadResult, ImageLoader, MAX_DECODED_IMAGE_BYTES, RGBA_SCHEME,
        check_rgba, register_image_scheme, register_image_scheme_arc, register_rgba,
        release_unused_images, reload_image, rgba_src, scheme_of, unregister_image_scheme,
        unregister_rgba,
    };
    /// Colour management of ICC-tagged pictures at decode (#2779): on by
    /// default; `set_color_management(false)` turns it off for the process.
    #[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
    pub use rinch_dom::image_color::{color_management, set_color_management};
}

/// Video playback (enable with `video` feature).
#[cfg(feature = "video")]
pub mod video {
    pub use rinch_video::*;
}

/// Node-and-wire editors: the graph model (`graph::model`) and the canvas
/// (`graph::graph_canvas`, `graph::GraphView`). Enable with the `graph`
/// feature; see `docs/src/guide/node-graphs.md`.
#[cfg(feature = "graph")]
pub mod graph {
    pub use rinch_graph_view::*;
}

// File and message dialogs: natively behind the `file-dialogs` feature
// (`rfd`); in the browser (wasm32) the message dialogs need no feature (#1821).
// Not a doc comment: one here makes rustdoc look up the links of the module's
// own docs in this file, where they name nothing.
#[cfg(any(desktop_dialogs, all(target_arch = "wasm32", target_os = "unknown")))]
pub mod dialogs;

#[cfg(feature = "clipboard")]
pub mod clipboard;

#[cfg(feature = "system-tray")]
pub mod tray;

#[cfg(feature = "notifications")]
pub mod notification;

#[cfg(feature = "global-hotkeys")]
pub mod hotkey;

#[cfg(feature = "worker")]
pub mod worker;

#[cfg(surface_worker)]
pub mod surface_worker;
// `tests/support/surface_worker_script.rs` is compiled here and in rinch-web.
#[cfg(all(test, surface_worker))]
extern crate self as rinch;

/// Memory profiling utilities (enable with `memory-profile` feature).
#[cfg(any(feature = "windowing", feature = "android"))]
pub mod memory {
    pub use crate::shell::memory_profile::*;
    #[cfg(feature = "windowing")]
    pub use crate::startup_pages::{DELAY_MS, ReleasedPages, release_startup_pages};
}

/// Fine-grained reactive rendering.
///
/// This module provides primitives for surgical DOM updates where signal
/// changes only affect the specific nodes that depend on them.
pub mod fine_grained {
    #[cfg(feature = "theme")]
    pub use crate::update_theme;
    pub use rinch_core::dom::{
        Cached, DomContent, DomDocument, DomFocus, DomLayout, DomScroll, DomTree, DomUpdate,
        NodeHandle, NodeId, RenderScope, ScopeId, UpdateBatch, clear_render_scope,
        has_render_scope, set_render_scope, try_with_render_scope, with_render_scope,
    };
}

/// Theme system (enable with `theme` feature).
#[cfg(feature = "theme")]
pub mod theme {
    pub use rinch_theme::*;
}

/// Component library (enable with `components` feature).
#[cfg(feature = "components")]
pub mod components {
    pub use rinch_components::*;
}

/// Showing HTML you did not write (enable with the `html` feature): the
/// allow-list cleaner and the `HtmlView` component. See `rinch_html`.
#[cfg(feature = "html")]
pub mod html {
    pub use rinch_html::*;
}

/// Futures on the UI thread (issue #1767): `spawn_local`,
/// `sleep`. The same on desktop, Android, embed and the web.
pub mod task {
    pub use rinch_core::task::{Sleep, TaskHandle, sleep, spawn_local};
}

/// The clock `set_timeout` and `set_interval` run on (issue #2839): [`now`](crate::time::now)
/// is the wall clock in an app and the virtual clock under
/// `rinch::testing::TestApp`, which `advance_time` moves. Use it
/// for any elapsed-time judgement that has to agree with the timers.
pub mod time {
    pub use rinch_core::timer::{Instant, now};
}

/// Spellchecking (#2862): misspelled words in text fields and the rich-text
/// editor get a red squiggle, on by default as in Chrome. The app's switch
/// and settings are [`App::spellcheck`](crate::App::spellcheck) at startup
/// and [`configure`](spellcheck::configure) / [`set_enabled`](spellcheck::set_enabled) while it runs; a `spellcheck`
/// attribute (or component prop) turns it off for one field or a whole
/// subtree. The engine is [`rinch_spell`], re-exported here whole. See
/// `docs/src/guide/spellcheck.md`.
pub mod spellcheck {
    pub use rinch_spell::runtime::{
        Backend, DEFAULT_DEBOUNCE_MS, DEFAULT_MENU_SUGGESTIONS, DEFAULT_SLICE_BUDGET_MS,
        DEFAULT_SLICE_CHUNK_BYTES, DEFAULT_SLICE_MAX_FOUND, Dictionaries, Engine, SpellcheckConfig,
        add_to_dictionary, attribute_state, clear_config, config, input_type_is_checked,
        on_config_change, on_words_accepted, remove_config_listener, remove_words_listener,
        set_enabled,
    };
    pub use rinch_spell::*;

    /// Replace the app's spellcheck settings while it runs: every mark is
    /// dropped and the fields and editors the user has interacted with are
    /// checked again under the new settings. On the web it updates `<body>`'s
    /// `spellcheck`. Call on the UI thread.
    pub fn configure(config: impl Into<SpellcheckConfig>) {
        rinch_spell::runtime::set_config(config);
    }
}

pub mod prelude;

// Re-export core types at crate root
pub use rinch_core::element::{Adjust, Align, Dismissal, Placement, PopupKind, PopupPlaced, Side};
pub use rinch_core::element::{
    BaseStyles, Children, CloseRequestCallback, ComponentStyles, ContentSizing, Element,
    INPUT_REGION_ATTRIBUTE, IdleTrim, InputRegion, LayerAnchor, LayerAxes, LayerExclusiveZone,
    LayerKeyboard, LayerMargins, LayerShellLayer, LayerSurface, OutputId, ThemeProviderProps,
    WindowLevel, WindowProps,
};
// `Owner` / `current_owner` / `unowned` sit at the crate root rather than in the
// prelude, alongside `Effect`, for the same reason: they are advanced tools, and
// `unowned` in particular is an attractive nuisance — it turns a lifetime bug
// into a permanent leak. Reach for `Signal::try_get` / `is_alive` first.
#[cfg(any(
    feature = "windowing",
    all(feature = "android", target_os = "android"),
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub use app_builder::App;
pub use rinch_core::{
    Effect, HostThread, Memo, Owner, Scope, Signal, batch, current_owner, derived, unowned,
    untracked,
};
pub use rinch_macros::{component, rsx};
#[cfg(feature = "windowing")]
pub use shell::RunError;
#[cfg(feature = "windowing")]
pub use shell::activation::ActivationPolicy;
#[cfg(feature = "windowing")]
pub use shell::interface_thread::{
    Unresponsive, run_on_interface_thread, try_run_on_interface_thread,
};
#[cfg(feature = "windowing")]
pub use shell::renderer::Renderer;
#[cfg(feature = "windowing")]
#[allow(deprecated)]
pub use shell::{
    inject_platform_event, run, run_on_main_thread, run_rinch, run_rinch_with_window_props,
    run_with_menu, run_with_theme, run_with_window_props, run_with_window_props_and_menu,
};
#[cfg(feature = "gpu-renderer")]
#[allow(deprecated)]
pub use shell::{run_with_external_device, run_with_gpu_config};
pub use window::{
    OpenUrlError, Presentation, SafeAreaInsets, keyboard_inset, open_url, safe_area_insets,
    scale_factor, set_vsync, set_window_title, set_zoom, window_focused, window_physical_size,
    window_size, zoom,
};

/// Re-export of the exact `wgpu` rinch links against.
///
/// Embedders that share a GPU device with rinch (see [`run_with_gpu_config`],
/// [`run_with_external_device`], `gpu_handle`, and
/// [`render_surface::GpuTextureRegistrar`]) must construct `wgpu` types from
/// **this** `wgpu` (wgpu 30) so the types match rinch's. Use
/// `rinch::wgpu::…` rather than a separate `wgpu` dependency; an app that
/// needs an extra wgpu feature (e.g. `webgpu`) keeps `wgpu = "30"` with just
/// that feature, and Cargo unifies it with rinch's. On the web it is there
/// with the `web-gpu` feature, for the GPU render callback (#1768).
#[cfg(any(feature = "gpu-renderer", feature = "embed", web_gpu))]
pub use wgpu;

/// Re-export of the exact `vello` rinch links against (#1955): Vello 0.11
/// from `joeleaver/vello-fork` at a pinned commit, whose `vello_encoding`
/// fixes two image-atlas bugs of stock Vello 0.11. Embedders that render
/// rinch's scene (`embed::RinchContext::scene`) or build Vello types for it
/// use `rinch::vello::…` (and `rinch::vello::peniko`, `rinch::vello::kurbo`),
/// so they share rinch's copy and never link a second, unpatched Vello.
#[cfg(any(feature = "gpu-renderer", feature = "embed", feature = "android-gpu"))]
pub use vello;

pub use rinch_core as core;
/// Reactive primitives (Signal, Effect, Memo, Scope).
///
/// Most reactive types are re-exported in the prelude. `Effect` is intentionally
/// excluded from the prelude — use `{|| expr}` in rsx for reactive DOM updates,
/// and store methods for side effects. Import `Effect` explicitly when needed:
///
/// ```ignore
/// use rinch::reactive::Effect;
/// ```
pub use rinch_core::reactive;
pub use rinch_platform as platform;
#[cfg(feature = "gpu-renderer")]
pub use rinch_renderer as renderer;

mod theme_css;
#[cfg(feature = "theme")]
pub use theme_css::{generate_theme, generate_theme_css_string};
pub use theme_css::{setup_theme_css, update_theme};
