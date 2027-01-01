//! Common imports for rinch applications.
// The one entry point that composes every startup option (issue #493).
#[cfg(surface_gpu)]
pub use crate::GpuPreference;
// The colour scheme `App::color_scheme` and `rinch::color_scheme()` speak in (#3277).
pub use crate::ColorScheme;
#[cfg(any(
    feature = "windowing",
    all(feature = "android", target_os = "android"),
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub use crate::app_builder::App;
pub use crate::font::{AppFont, FontData, FontDefaults, GenericFamily};
#[cfg(feature = "gpu-renderer")]
pub use crate::gpu_antialiasing::GpuAntialiasing;
#[cfg(feature = "windowing")]
pub use crate::shell::activation::ActivationPolicy;
#[cfg(all(feature = "android", target_os = "android"))]
#[allow(deprecated)]
pub use crate::shell::android_runtime::{
    run as run_android, run_with_theme as run_android_with_theme,
};
#[cfg(feature = "windowing")]
pub use crate::shell::renderer::Renderer;
#[cfg(feature = "windowing")]
#[allow(deprecated)]
pub use crate::shell::{run, run_with_theme};
#[cfg(any(feature = "windowing", feature = "android"))]
pub use crate::text_rasterization::{
    LcdFilter, StemDarkening, SubpixelOrder, TextAntialias, TextHinting, TextRasterization,
};
#[cfg(all(feature = "android", target_os = "android"))]
pub use android_activity::AndroidApp;
pub use rinch_core::element::*;
pub use rinch_core::{Memo, Scope, Signal, batch, derived, untracked};
// Cross-platform timers (one-shot and repeating) and the
// helper to run a closure on the main (UI) thread from a background thread.
pub use rinch_core::{
    IntervalHandle, TimeoutHandle, clear_interval, clear_timeout, run_on_main_thread, set_interval,
    set_timeout,
};
// Where a worker's answer must run: the thread that started the work
// (the main thread, or a `TestApp`'s test thread; #3201).
pub use rinch_core::HostThread;
// Futures on the UI thread (issue #1767): `spawn_local(async { … })` and
// `sleep(duration).await`.
pub use rinch_core::{TaskHandle, sleep, spawn_local};
// A file the user picked or dropped (`ondropfiles`), read on demand (#1771).
pub use rinch_core::file::LocalFile;
// Context and stores for sharing state across components
pub use rinch_core::{
    create_context, create_store, try_use_context, try_use_store, use_context, use_store,
};
// Event handling - click context, drag support, input callbacks, file-drop callbacks
pub use rinch_core::{
    ClickContext, Drag, DragContext, FileDropCallback, InputCallback, ModifierState, MouseButton,
    ScrollEvent, SnapEvent, click_link, get_click_context, restore_drag_ghost, suppress_drag_ghost,
};
// Paste notification (issue #150): on the web this is the only place app paste
// logic can see content copied outside the app, because the browser's `paste`
// event carries it and arrives *after* the Ctrl+V keydown.
pub use rinch_core::{PasteEventData, clear_paste_interceptor, set_paste_interceptor};
// What an element's `onkeydown` / `onkeyup` handler is given (issue #1678).
pub use rinch_core::{KeyEventData, KeyEventKind};
// What an element's `onwheel` handler is given.
pub use rinch_core::WheelEvent;
// App-wide key listeners (issue #1784): every key the window receives that
// nothing ahead consumed, with or without a focused element; any number of
// parties, released with the registering scope.
pub use rinch_core::{AppKeyListener, on_app_key};
// The dismiss stack (issue #474): who gets Escape, topmost overlay first.
// A custom overlay joins it the way `Modal`, `Drawer` and `Popover` do, and
// should — a lone `set_keyboard_interceptor` is one slot per document, so
// two overlays registering there silently disable each other.
pub use rinch_core::{
    DismissHandle, dispatch_dismiss, push_dismiss_handler, push_dismiss_handler_within,
};
// A popup that owns the keyboard while it is open and focused (issue #434,
// the `Select` list): a key entry on the same stack, offered keys only
// while focus is inside its owner node.
pub use rinch_core::{push_key_handler, push_widget_key_handler};
// The same stage for a popup that owns the keyboard wherever the focus is: an
// open menu (issue #3090).
pub use rinch_core::{PopupKeyAnswer, PopupKeyPress, push_popup_key_handler};
// The platform saying that something the app read at mount is now stale —
// dark mode, the accent colour, the font scale, the insets. Deliberately
// *not* behind a `#[cfg]`: the Android shell is the only thing that
// dispatches it today, and the point of exporting it unconditionally is
// that an app registers its handler in one place, with no platform
// spelling, and a desktop build simply never has one delivered. See
// `rinch_core::events::set_configuration_change_handler` for why the slot
// lives in core rather than in `rinch-android`.
pub use rinch_core::{clear_configuration_change_handler, set_configuration_change_handler};
pub use rinch_macros::{component, rsx};
// Window facts and acts on every target (#1770)
pub use crate::window::{
    OpenUrlError, Presentation, SafeAreaInsets, keyboard_inset, open_url, safe_area_insets,
    scale_factor, set_vsync, set_window_title, set_zoom, window_focused, window_physical_size,
    window_size, zoom,
};
// Pointer lock and raw motion (#2092)
pub use crate::window::{
    PointerLockError, PointerLockMode, PointerMotion, exit_pointer_lock, on_pointer_motion,
    pointer_lock, request_pointer_lock, request_pointer_lock_on,
};
// Which window roles the display offers (#2659)
pub use crate::window::{WindowRoles, layer_shell_available, window_roles};
// The connected outputs and their changes (#2414)
#[cfg(feature = "windowing")]
pub use crate::outputs::{
    Output, OutputChange, OutputTracking, output, output_changes, output_ids, output_tracking,
    outputs,
};
pub use rinch_core::element::OutputId;
// The app's windows (#2416)
#[cfg(feature = "windowing")]
pub use crate::popup::{PopupAnchor, PopupError, PopupProps, open_popup, popups_supported};
#[cfg(feature = "windowing")]
pub use crate::window_handle::{ExitWhen, WindowHandle, exit, open_window, windows};
// Window control functions
#[cfg(feature = "windowing")]
pub use crate::windows::{
    ActivationToken, ActivationTokenError, ActivationTokenResult, WindowRestore,
    activate_current_window_with_token, close_current_window, current_window_position,
    current_window_restore, current_window_size, current_window_surface_kind, focus_current_window,
    hide_current_window, input_activation_token, minimize_current_window, prepare_current_window,
    prepare_current_window_at_scale, request_activation_token, set_click_through_current_window,
    set_current_window_layer, set_current_window_max_size, set_current_window_min_size,
    set_current_window_output, set_current_window_position, set_current_window_size,
    set_input_region_current_window, show_current_window, start_window_drag, start_window_resize,
    take_launch_activation_token, toggle_maximize_current_window,
};
#[cfg(all(feature = "android", not(feature = "windowing")))]
pub use crate::windows_stub::{
    ActivationToken, ActivationTokenError, ActivationTokenResult, WindowRestore,
    activate_current_window_with_token, close_current_window, current_window_position,
    current_window_restore, current_window_size, current_window_surface_kind, focus_current_window,
    hide_current_window, input_activation_token, minimize_current_window, prepare_current_window,
    prepare_current_window_at_scale, request_activation_token, set_click_through_current_window,
    set_current_window_layer, set_current_window_max_size, set_current_window_min_size,
    set_current_window_output, set_current_window_position, set_current_window_size,
    set_input_region_current_window, show_current_window, start_window_drag, start_window_resize,
    take_launch_activation_token, toggle_maximize_current_window,
};
// Fine-grained rendering types
pub use rinch_core::dom::{
    Cached, FocusOptions, NodeHandle, RenderScope, ScrollBehavior, SelectionDirection,
    has_render_scope, try_with_render_scope, with_render_scope,
};
// Component trait for fine-grained components
pub use rinch_core::Component;
// Show for reactive conditional rendering
pub use rinch_core::{FineShowBuilder, show_dom};
// For for reactive list rendering
pub use rinch_core::{FineForBuilder, ForItem, KeySource, for_each_dom, to_for_items};
// Virtual list for large datasets
pub use rinch_core::{ListItems, virtual_list};

// Embed API for game engine integration
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub use crate::embed::{
    GameViewport, HostTexture, ImeChange, ImeState, LayoutRect, RinchContext, RinchContextConfig,
    RinchOverlayRenderer,
};

// Focus lifecycle for custom keyboard-owning components (issue #147): a
// `tabindex` node registers here to hear focus / blur / keys — and, if it
// registers `on_ime`, IME composition (issue #176), whose events are the
// portable `ImeEvent` every text target consumes.
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub use crate::focus_registry::{FocusEntry, register_focus_target};
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub use rinch_platform::ImeEvent;

// A render surface's raw input (#3893)
pub use crate::raw_input::{
    RawButton, RawInput, RawInputControl, RawInputOptions, RawKeys, RawModifiers, RawTouchPhase,
};

// Render surface API for embedding external renderers
pub use crate::render_surface::{
    InSceneReason, RenderSurface, RenderSurfaceHandle, SurfaceEvent, SurfaceKeyData,
    SurfaceMouseButton, SurfaceStatus, SurfaceWriter, create_render_surface,
    invoke_render_callbacks,
};

// New ProseMirror-style rich-text editor (M5+)
#[cfg(feature = "windowing")]
pub use crate::editor::{
    CaretFrom, Editor, EditorHandle, EditorKey, ImageHover, LinkClick, LinkHover, LinkSpan,
    MarginAnchor, MarginAssoc, MarginAt, MarginLine, NodeViewCtx, NodeViewRegistration,
    NodeViewSpec, ScrollAlign, create_editor, create_editor_with_schema,
};

// Collaborative editing (M9): the editor's collab error type + the thread-safe
// inbound route a network transport posts received deltas through.
#[cfg(feature = "collaboration")]
pub use crate::editor::{CollabError, OversizedTable, collab_receive_for, post_remote_delta};

// Reconciliation for poll/reconnect transports (`EditorHandle::collab_state_vector`
// / `collab_sync_diff`) needs no extra imports: state vectors and diffs are opaque
// `Vec<u8>`, and a diff is applied through the same `collab_receive` as a delta.

// Desktop-only GPU types for render surfaces
#[cfg(feature = "gpu-renderer")]
pub use crate::render_surface::{GpuTextureRegistrar, SurfaceTexture, TextureSource};
// The GPU render callback's frame, desktop and web (#1768)
#[cfg(surface_gpu)]
pub use crate::render_surface::GpuSurfaceFrame;
// Held around an app thread's own submits, desktop and web (#3891)
#[cfg(surface_gpu)]
pub use crate::{GpuSubmitGuard, gpu_submit_guard};
// The web's device configuration: the desktop's types (#1768)
#[cfg(web_gpu)]
pub use crate::web_gpu::{ExternalGpu, RinchGpuConfig};

// Shared GPU handle + device-sharing entry points for zero-copy compositing
#[cfg(feature = "gpu-renderer")]
#[allow(deprecated)]
pub use crate::shell::desktop::note_external_gpu_lost;
#[cfg(feature = "gpu-renderer")]
pub use crate::shell::desktop::{
    ExternalGpu, ExternalGpuLossReporter, GpuHandle, RinchGpuConfig, gpu_generation, gpu_handle,
    on_gpu_device_replaced, replace_external_gpu,
};
#[cfg(feature = "gpu-renderer")]
#[allow(deprecated)]
pub use crate::shell::{run_with_external_device, run_with_gpu_config};

// Re-export theme types when the theme feature is enabled
#[cfg(feature = "theme")]
pub use rinch_theme::*;

// Dynamic theme updates
#[cfg(feature = "theme")]
pub use crate::update_theme;

// Re-export components when the components feature is enabled
#[cfg(feature = "components")]
pub use rinch_components::*;

// Showing HTML you did not write
#[cfg(feature = "html")]
pub use rinch_html::HtmlView;

// Video playback
#[cfg(feature = "video")]
pub use rinch_video::{VideoControls, VideoPlayer, VideoViewport, use_video_player};
