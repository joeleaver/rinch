//! Shell module - window management and event loop.

#[cfg(feature = "windowing")]
pub mod activation;
// xdg-activation token requests awaiting the compositor (#2501).
#[cfg(feature = "windowing")]
pub(crate) mod activation_tokens;
#[cfg(feature = "gpu-renderer")]
pub(crate) mod compositor;
// `GameViewport` base layers' frame and their fallback (#1866).
#[cfg(feature = "gpu-renderer")]
pub(crate) mod base_fallback;
#[cfg(feature = "gpu-renderer")]
pub mod desktop;
pub mod devtools_css;
pub mod devtools_panel;
pub mod devtools_store;
// The seam to the operating system's event loop (#3893). `lib.rs` declares it
// for a build without windows, whose dialogs go through it too.
pub(crate) mod event_host;
// GPU presents paced by Wayland frame callbacks (#2669).
#[cfg(feature = "gpu-renderer")]
pub(crate) mod frame_pacing;
#[cfg(feature = "gpu-renderer")]
pub(crate) mod frame_upload;
// The shared GPU device and its replacement after a loss (#1788).
#[cfg(feature = "gpu-renderer")]
pub(crate) mod gpu_device;
pub mod html_parser;
// A window sized by its content: the shell's decisions (#2552).
#[cfg(feature = "windowing")]
pub(crate) mod content_sizing;
// A window's surface and what presents to it (#3894).
#[cfg(feature = "gpu-renderer")]
pub(crate) mod presenter;
// Whether the app asked for presenter threads (#3894).
#[cfg(feature = "windowing")]
pub(crate) mod presenter_choice;
// Whether a mouse button is held, by the OS's account (#381).
#[cfg(feature = "windowing")]
pub(crate) mod held_buttons;
#[cfg(feature = "windowing")]
pub(crate) mod interface_thread;
#[cfg(feature = "windowing")]
pub(crate) mod layer_gesture;
#[cfg(feature = "windowing")]
pub(crate) mod layer_shell;
pub mod memory_profile;
#[cfg(feature = "windowing")]
pub(crate) mod os_file_drag;
#[cfg(feature = "windowing")]
pub(crate) mod popup_positioner;
// The connected monitors, for placing windows and for `rinch::outputs` (#2414).
#[cfg(feature = "windowing")]
pub(crate) mod outputs;
#[cfg(feature = "windowing")]
pub(crate) mod overlay_window;
// The main window's pointer lock and raw motion (#2092).
#[cfg(feature = "windowing")]
pub(crate) mod pointer_lock;
#[cfg(feature = "windowing")]
pub mod renderer;
#[cfg(feature = "windowing")]
pub mod rinch_runtime;
// How the event loop ended other than normally (#2531).
#[cfg(feature = "windowing")]
pub(crate) mod run_error;
pub mod screenshot;
#[cfg(feature = "windowing")]
pub mod softbuffer_renderer;
// The software renderer's presents paced to the display (#3317).
#[cfg(feature = "windowing")]
pub(crate) mod soft_pacing;
// The split-layer compositor (#1865), used by `split_frame`. Crate-level
// modules since the embed overlay composites with them too (#1866).
#[cfg(feature = "gpu-renderer")]
pub(crate) use crate::split_compositor;
#[cfg(all(test, feature = "gpu-renderer"))]
mod split_compositor_1865_tests;
#[cfg(feature = "gpu-renderer")]
pub(crate) use crate::split_frame;
#[cfg(all(test, feature = "gpu-renderer"))]
mod split_pages_1865_oracle;
#[cfg(all(test, feature = "gpu-renderer"))]
mod split_pages_1865_tests;
#[cfg(all(test, feature = "gpu-renderer"))]
mod split_slices_1865_tests;
#[cfg(feature = "windowing")]
pub mod window;
#[cfg(feature = "windowing")]
pub(crate) mod window_geometry;

#[cfg(all(feature = "android", target_os = "android"))]
pub mod android_runtime;

// One Android frame's app-level work, host-compiled for the same reason as the
// IME translator below: what a frame *is* — turn the clock, then decide what
// still has to happen before the surface is presented — is where the loop's
// ordering is decided, and it is testable without a phone.
#[cfg(any(all(feature = "android", target_os = "android"), test))]
pub(crate) mod android_frame;

// When a GPU device lost on screen is replaced (#3887): a policy, testable
// without a phone. It needs the desktop's rule, so the host tests of a build
// with the GPU renderer compile it.
#[cfg(any(
    all(feature = "android-gpu", target_os = "android"),
    all(feature = "gpu-renderer", test)
))]
pub(crate) mod android_gpu_recovery;

// The Android IME composition translator. `android_runtime` compiles only for
// `target_os = "android"`, but the composing region is a state machine over
// `InputConnection` calls — pure, and the part that has to be pinned down by
// tests — so it is compiled for the host test build too.
#[cfg(any(all(feature = "android", target_os = "android"), test))]
pub(crate) mod android_ime;

// The Android hardware-key translator. What a key event becomes — a press, a
// release, how each is spelled, what a dead key leaves pending — is decided
// over plain data, so it is compiled for the host test build too (issue #479).
#[cfg(any(all(feature = "android", target_os = "android"), test))]
pub(crate) mod android_key;

// Android's key codes as `KeyboardEvent.code` names (#3876): a table, so host
// tests compile it too.
#[cfg(any(all(feature = "android", target_os = "android"), test))]
pub(crate) mod android_key_codes;

// What the Android shell answers the system for each key event (#3062): a key
// rinch does not map, and a Back nothing used, are handed back. Plain data, so
// host tests compile it too.
#[cfg(any(all(feature = "android", target_os = "android"), test))]
pub(crate) mod android_key_status;

// The Android touch recogniser. `android_runtime` compiles only for
// `target_os = "android"`, but the translation from finger to pointer events is
// pure and is the part that has to be pinned down by tests, so it is compiled
// for the host test build too. The winit shell takes it on iOS
// (`rinch_runtime::touch_input`), without the clock that reads Android's event
// times.
#[cfg(any(
    all(feature = "android", target_os = "android"),
    all(feature = "windowing", target_os = "ios"),
    test
))]
#[cfg_attr(target_os = "ios", allow(dead_code, unused_imports))]
pub(crate) mod touch_gesture;

// The text iOS's keyboard reads and edits, kept in step with the focused
// field. No UIKit in it, so host tests compile it too.
#[cfg(all(feature = "windowing", any(target_os = "ios", test)))]
pub(crate) mod typing_mirror;

pub use devtools_store::DevToolsStore;
#[cfg(feature = "windowing")]
pub use rinch_runtime::inject_platform_event;
#[cfg(feature = "windowing")]
#[allow(deprecated)]
pub use rinch_runtime::{run_on_main_thread, run_rinch, run_rinch_with_window_props};
#[cfg(feature = "windowing")]
pub use run_error::RunError;

#[cfg(feature = "windowing")]
use rinch_core::dom::{NodeHandle, RenderScope};
#[cfg(feature = "windowing")]
use rinch_core::element::ThemeProviderProps;

// ── Entry points ─────────────────────────────────────────────────────────────
//
// Every function below is a thin shim over [`crate::App`] (issue #493), which
// holds the actual startup logic. They are deprecated because they cannot
// express their own combinations — `run_with_menu` takes no window props,
// `run_with_window_props` takes no menu without a second function, and neither
// can take whatever feature lands next. `App` composes all of it.

/// Run a rinch application with fine-grained reactive rendering.
///
/// # Example
///
/// ```ignore
/// use rinch::prelude::*;
///
/// fn app(__scope: &mut RenderScope) -> NodeHandle {
///     let count = Signal::new(0);
///     rsx! {
///         div {
///             p { "Count: " {|| count.get().to_string()} }
///             button { onclick: move || count.update(|n| *n += 1), "+" }
///         }
///     }
/// }
///
/// fn main() {
///     App::new(app).title("My App").size(800, 600).run();
/// }
/// ```
#[cfg(feature = "windowing")]
#[deprecated(
    since = "0.3.0",
    note = "use `App::new(component).title(title).size(width, height).run()`"
)]
pub fn run<F>(title: &str, width: u32, height: u32, component: F)
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    crate::App::new(component)
        .title(title)
        .size(width, height)
        .run();
}

/// Run a rinch application with theme configuration.
///
/// This sets up theme CSS variables before running the application, making them
/// available throughout the component tree.
#[cfg(feature = "windowing")]
#[deprecated(
    since = "0.3.0",
    note = "use `App::new(component).title(title).size(width, height).theme(theme).run()`"
)]
pub fn run_with_theme<F>(
    title: &str,
    width: u32,
    height: u32,
    component: F,
    theme: ThemeProviderProps,
) where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    crate::App::new(component)
        .title(title)
        .size(width, height)
        .theme(theme)
        .run();
}

#[cfg(feature = "windowing")]
use rinch_core::element::WindowProps;

/// Run a rinch application with a native menu bar.
///
/// Each `(label, Menu)` pair becomes a top-level submenu in the window menu bar.
///
/// # Example
///
/// ```ignore
/// use rinch::prelude::*;
/// use rinch::menu::{Menu, MenuItem};
///
/// let file_menu = Menu::new()
///     .item(MenuItem::new("New").shortcut("Ctrl+N").on_click(|| println!("New!")))
///     .separator()
///     .item(MenuItem::new("Quit").on_click(|| std::process::exit(0)));
///
/// App::new(app)
///     .title("My App")
///     .size(800, 600)
///     .menu(vec![("File", file_menu)])
///     .run();
/// ```
#[cfg(feature = "windowing")]
#[deprecated(
    since = "0.3.0",
    note = "use `App::new(component).title(title).size(width, height).menu(menus).run()`"
)]
pub fn run_with_menu<F>(
    title: &str,
    width: u32,
    height: u32,
    component: F,
    menus: Vec<(&str, crate::menu::Menu)>,
) where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    crate::App::new(component)
        .title(title)
        .size(width, height)
        .menu(menus)
        .run();
}

/// Run a rinch application with full window configuration and theme.
#[cfg(feature = "windowing")]
#[deprecated(
    since = "0.3.0",
    note = "use `App::new(component).window_props(props).run()`, adding `.theme(theme)` if there is one"
)]
pub fn run_with_window_props<F>(component: F, props: WindowProps, theme: Option<ThemeProviderProps>)
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    let mut app = crate::App::new(component).window_props(props);
    app.theme = theme;
    app.run();
}

/// Run a rinch application with full window configuration, theme, and optional native menu.
#[cfg(feature = "windowing")]
#[deprecated(
    since = "0.3.0",
    note = "use `App::new(component).window_props(props).menu(menus).run()`, adding `.theme(theme)` if there is one"
)]
pub fn run_with_window_props_and_menu<F>(
    component: F,
    props: WindowProps,
    theme: Option<ThemeProviderProps>,
    menus: Option<Vec<(&str, crate::menu::Menu)>>,
) where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    let mut app = crate::App::new(component).window_props(props);
    app.theme = theme;
    if let Some(menus) = menus {
        app = app.menu(menus);
    }
    app.run();
}

/// Run a rinch application, raising the compositor GPU device's features/limits.
///
/// By default rinch requests its wgpu device with `Features::default()` /
/// `Limits::default()`. When an embedding application's own renderer needs a
/// higher-capability device — so it can create its pipelines and textures on
/// **rinch's** device and hand back a `TextureView` for zero-copy present (see
/// [`create_render_surface`](crate::render_surface::create_render_surface) and
/// [`GpuTextureRegistrar`](crate::render_surface::GpuTextureRegistrar)) — pass a
/// [`RinchGpuConfig`](crate::shell::desktop::RinchGpuConfig).
///
/// rinch still owns the instance, picks a surface-compatible adapter, and
/// creates the device, so window presentation is always correct. After startup,
/// obtain the shared device via `gpu_handle`.
///
/// # Example
///
/// ```ignore
/// use rinch::prelude::*;
///
/// let mut limits = wgpu::Limits::default();
/// limits.max_storage_buffers_per_shader_stage = 32;
/// App::new(app)
///     .window_props(WindowProps::default())
///     .gpu_config(RinchGpuConfig {
///         required_features: wgpu::Features::FLOAT32_FILTERABLE,
///         required_limits: limits,
///         ..Default::default()
///     })
///     .run();
/// ```
#[cfg(feature = "gpu-renderer")]
#[deprecated(
    since = "0.3.0",
    note = "use `App::new(component).window_props(props).gpu_config(gpu).run()`"
)]
pub fn run_with_gpu_config<F>(
    component: F,
    props: WindowProps,
    theme: Option<ThemeProviderProps>,
    gpu: crate::shell::desktop::RinchGpuConfig,
) where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    let mut app = crate::App::new(component)
        .window_props(props)
        .gpu_config(gpu);
    app.theme = theme;
    app.run();
}

/// Run a rinch application on an embedder-provided GPU device.
///
/// The embedder creates the whole GPU stack with its own `DeviceDescriptor` and
/// hands it to rinch via [`ExternalGpu`](crate::shell::desktop::ExternalGpu).
/// rinch creates only the window surface (from the provided `instance`),
/// validates that the adapter can present to it, and composites directly onto
/// the provided device — no `request_device`, no CPU readback. The provided
/// device is published through `gpu_handle`.
///
/// Prefer this when the embedder must keep its exact device descriptor; prefer
/// [`App::gpu_config`](crate::App::gpu_config) when it only needs to raise
/// features/limits and would rather let rinch own device creation (which
/// guarantees surface compatibility).
///
/// # Panics
///
/// Panics if the supplied adapter cannot present to rinch's window surface. The
/// adapter/device must be created from an adapter that supports the target
/// window (on multi-GPU systems, create the adapter with a compatible surface).
#[cfg(feature = "gpu-renderer")]
#[deprecated(
    since = "0.3.0",
    note = "use `App::new(component).window_props(props).external_gpu(gpu).run()`"
)]
pub fn run_with_external_device<F>(
    component: F,
    props: WindowProps,
    theme: Option<ThemeProviderProps>,
    gpu: crate::shell::desktop::ExternalGpu,
) where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    let mut app = crate::App::new(component)
        .window_props(props)
        .external_gpu(gpu);
    app.theme = theme;
    app.run();
}
