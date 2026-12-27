//! Overlay window behaviour: non-activating, click-through and skip-taskbar
//! windows (issue #1519).
//!
//! An overlay — a status pill, a HUD, a dictation indicator — sits on top of
//! another application while the user keeps typing into that application. It
//! must never take keyboard focus or activation: not when it is created, not
//! when it is shown, and not when it is clicked. [`WindowProps::non_activating`],
//! [`WindowProps::click_through`] and [`WindowProps::skip_taskbar`] ask for
//! that, and this module turns them into what each windowing system offers.
//!
//! The work is split in two so that the decision is testable without a
//! display: [`WindowSteps::plan`] is pure and says what to do on a backend,
//! and [`apply_to_attributes`] / [`after_create`] do it.
//!
//! | | non-activating | click-through | skip taskbar |
//! |---|---|---|---|
//! | Windows | `WS_EX_NOACTIVATE`, `WM_MOUSEACTIVATE` → `MA_NOACTIVATE`, shown with `SW_SHOWNOACTIVATE` | `set_cursor_hittest(false)` (`WS_EX_TRANSPARENT \| WS_EX_LAYERED`) | `WS_EX_TOOLWINDOW` (no taskbar button, no Alt+Tab) and winit's `with_skip_taskbar` |
//! | macOS | non-activating `NSPanel`, `becomesKeyOnlyIfNeeded`, `hidesOnDeactivate = NO`, ordered front at creation without becoming key | `ignoresMouseEvents` (through `set_cursor_hittest`) | no Dock entry to skip; `ignoresCycle \| stationary` (#1549) |
//! | X11 | `WM_HINTS.input = False` (ICCCM "no input" model) | an empty `ShapeInput` region set by rinch over its own x11rb connection (winit's `set_cursor_hittest` never negotiates XFixes and is refused) | `_NET_WM_STATE_SKIP_TASKBAR`, `_NET_WM_STATE_SKIP_PAGER` |
//! | Wayland | a `wlr-layer-shell` surface with no keyboard interactivity (#1523, [`super::layer_shell`]); **not available** where the compositor has no layer shell (GNOME) | an empty input region (through `set_cursor_hittest`) | a layer surface has no taskbar entry; an xdg-toplevel **cannot refuse one** |
//!
//! [`WindowProps::level`] and [`WindowProps::visible_on_all_workspaces`]
//! (issue #1549) place an overlay among windows and workspaces:
//!
//! | | raised level | all workspaces |
//! |---|---|---|
//! | Windows | `HWND_TOPMOST` (winit's `AlwaysOnTop`) for every raised level | **not available** |
//! | macOS | winit's `AlwaysOnTop` (`NSFloatingWindowLevel`), then `setLevel:` 25 or 1000 for `StatusBar` / `ScreenSaver` | `canJoinAllSpaces \| fullScreenAuxiliary` collection behavior |
//! | X11 | `_NET_WM_STATE_ABOVE` (winit) for every raised level | `_NET_WM_DESKTOP = 0xFFFFFFFF` and `_NET_WM_STATE_STICKY`, before the map |
//! | Wayland | **not available** (a layer-shell surface could: #1523) | **not available** |
//!
//! On macOS `skip_taskbar` also adds `ignoresCycle | stationary` to the
//! collection behavior: out of window cycling (Cmd-`) and Mission Control.
//!
//! On Windows and X11 a window that needs a tweak winit cannot make at
//! creation is created hidden, adjusted, and then shown, so it is never on
//! screen in a state that could take focus. Not on macOS, where showing later
//! (`set_visible`) is `makeKeyAndOrderFront`: the panel is shown at creation
//! with `orderFront` and adjusted right after. A window that asks for none of
//! this takes no step at all.

use std::sync::atomic::{AtomicBool, Ordering};

use peniko::kurbo::Rect;
use rinch_core::element::{WindowLevel, WindowProps};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowAttributes};

use super::event_host;

/// The windowing system a window is created on. Each target constructs only
/// its own variants outside the tests.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Backend {
    Windows,
    MacOs,
    X11,
    Wayland,
    Other,
}

impl Backend {
    /// The backend `event_loop` runs on.
    pub(crate) fn of(event_loop: &dyn ActiveEventLoop) -> Self {
        event_host::platform::backend_of(event_loop)
    }
}

/// What to do for one window on one backend. Pure: built by
/// [`WindowSteps::plan`] from the props, read by the functions that act.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowSteps {
    /// Pass `with_active(false)`: shown without activation (Windows'
    /// `SW_SHOWNOACTIVATE`, macOS `orderFront` rather than
    /// `makeKeyAndOrderFront`).
    pub(crate) inactive: bool,
    /// Create the window hidden, adjust it, then show it.
    pub(crate) create_hidden: bool,
    /// Windows: subclass for `WS_EX_NOACTIVATE` and `MA_NOACTIVATE`.
    pub(crate) win_no_activate: bool,
    /// Windows: `WS_EX_TOOLWINDOW` (no taskbar button, no Alt+Tab) and
    /// winit's `with_skip_taskbar`.
    pub(crate) win_tool_window: bool,
    /// macOS: a non-activating `NSPanel` that becomes key only when needed.
    pub(crate) mac_panel: bool,
    /// X11: `WM_HINTS.input = False`.
    pub(crate) x11_no_input: bool,
    /// X11: `_NET_WM_STATE_SKIP_TASKBAR` + `_NET_WM_STATE_SKIP_PAGER`.
    pub(crate) x11_skip_taskbar: bool,
    /// X11: `_NET_WM_DESKTOP = 0xFFFFFFFF` + `_NET_WM_STATE_STICKY`.
    pub(crate) x11_sticky: bool,
    /// macOS: an exact `NSWindowLevel` winit has no value for (`StatusBar`,
    /// `ScreenSaver`; `Floating` is winit's `AlwaysOnTop`).
    pub(crate) mac_level: Option<isize>,
    /// macOS: `NSWindowCollectionBehavior` bits to add (0: leave it alone).
    pub(crate) mac_collection: u64,
    /// Wayland was asked for something it cannot do: warn once.
    pub(crate) wayland_unsupported: bool,
    /// Wayland: a `wlr-layer-shell` surface (#1523); warn once if the
    /// compositor gave an xdg-toplevel instead.
    pub(crate) wayland_layer: bool,
    /// Turn the pointer hit test off after creation.
    pub(crate) click_through: bool,
}

impl WindowSteps {
    /// Decide the steps for `props` on `backend`. `click_through` is the
    /// runtime's current click-through state, which starts at
    /// [`WindowProps::click_through`] and is changed by
    /// [`set_click_through_current_window`](crate::windows::set_click_through_current_window).
    pub(crate) fn plan(props: &WindowProps, click_through: bool, backend: Backend) -> Self {
        let non_activating = props.non_activating;
        let skip_taskbar = props.skip_taskbar;
        let all_workspaces = props.visible_on_all_workspaces;
        let mut steps = WindowSteps {
            inactive: non_activating,
            click_through,
            ..Default::default()
        };
        match backend {
            Backend::Windows => {
                steps.win_no_activate = non_activating;
                steps.win_tool_window = skip_taskbar;
                steps.create_hidden = non_activating || skip_taskbar;
            }
            Backend::MacOs => {
                // NOT created hidden: in winit-appkit `set_visible(true)` is
                // `makeKeyAndOrderFront`, whatever `active` says, and the
                // panel would take the keyboard. Only the creation-time show
                // honours `with_active(false)` (`orderFront`), and
                // `configure_panel` runs right after it, before any event.
                steps.mac_panel = non_activating;
                steps.mac_level = mac::level(props.effective_level());
                steps.mac_collection = mac::collection(all_workspaces, skip_taskbar);
            }
            Backend::X11 => {
                steps.x11_no_input = non_activating;
                steps.x11_skip_taskbar = skip_taskbar;
                steps.x11_sticky = all_workspaces;
                // EWMH: a client asks for its desktop by setting
                // `_NET_WM_DESKTOP` before mapping.
                steps.create_hidden = non_activating || skip_taskbar || all_workspaces;
            }
            Backend::Wayland => {
                steps.wayland_layer = super::layer_shell::uses_layer_shell(props, backend);
                // A layer surface takes no focus and has no taskbar entry; a
                // toplevel can do neither.
                steps.wayland_unsupported =
                    !steps.wayland_layer && (non_activating || skip_taskbar);
            }
            Backend::Other => {}
        }
        steps
    }
}

/// The macOS numbers behind [`WindowLevel`] and the collection behavior
/// (issue #1549). Pure, and compiled everywhere, so the mapping is tested on
/// any host.
pub(crate) mod mac;

/// Whether [`App::prefer_x11`](crate::App::prefer_x11) asked for X11.
static PREFER_X11: AtomicBool = AtomicBool::new(false);

/// Record [`App::prefer_x11`](crate::App::prefer_x11) for the event loop
/// [`new_event_loop`] is about to build.
pub(crate) fn set_prefer_x11(prefer: bool) {
    PREFER_X11.store(prefer, Ordering::Relaxed);
}

/// Whether to try X11 first: asked for, and `DISPLAY` set. Whether the
/// server then accepts the connection is [`build_event_loop`]'s question.
#[cfg(any(freedesktop, test))]
pub(crate) fn forces_x11(prefer: bool, display: Option<&std::ffi::OsStr>) -> bool {
    prefer && display.is_some_and(|d| !d.is_empty())
}

/// Build the desktop event loop, on X11 when the app prefers it and an X
/// server accepts the connection (XWayland under a Wayland session).
///
/// An error is answered, never a panic (#2761): it used to be
/// `.expect("Failed to create event loop")`, so an app started with no
/// display, or whose compositor went away before the loop was made, panicked
/// where `try_run` answers [`RunError`](crate::RunError) once the loop runs.
pub(crate) fn new_event_loop() -> Result<EventLoop, crate::RunError> {
    let display_named = super::run_error::display_named();
    let start_error = move |e| crate::RunError::from_event_loop_start(e, display_named);
    #[cfg(freedesktop)]
    {
        let display = std::env::var_os("DISPLAY");
        let try_x11 = forces_x11(PREFER_X11.load(Ordering::Relaxed), display.as_deref());
        // winit picks Wayland first when either variable names one, as
        // `display_named` reads them; otherwise its default is X11 again.
        let wayland_named = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()));
        return build_event_loop(
            try_x11,
            wayland_named,
            event_host::platform::new_x11_event_loop,
            EventLoop::new,
        )
        .map_err(start_error);
    }
    // Elsewhere the backend is fixed; macOS takes the activation policy
    // (#1528) when the loop is built.
    #[allow(unreachable_code)]
    super::activation::new_event_loop().map_err(start_error)
}

/// X11 when `try_x11` and it builds; otherwise the default backend, with a
/// warning when X11 was asked for and refused (a stale `DISPLAY`: an ssh or
/// tmux leftover, XWayland turned off). The default backend's error is the
/// answer: X11's was only a preference.
///
/// Except when no Wayland display is named (`wayland_named` false): the
/// default backend would be X11 again, and winit-x11 marks its one event
/// loop as made before it opens the display, so a second try answers
/// "EventLoop can't be recreated" rather than why X11 refused (#2761
/// review). X11's own error is the answer then.
#[cfg(any(freedesktop, test))]
pub(crate) fn build_event_loop<T, E: std::fmt::Display>(
    try_x11: bool,
    wayland_named: bool,
    x11: impl FnOnce() -> Result<T, E>,
    default: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    if try_x11 {
        match x11() {
            Ok(event_loop) => return Ok(event_loop),
            Err(e) if !wayland_named => return Err(e),
            Err(e) => tracing::warn!(
                "App::prefer_x11: the X server would not take the connection ({e}); \
                 using the default backend"
            ),
        }
    }
    default()
}

/// Fold the overlay steps, and the platform attributes rinch always sets on
/// Linux and the BSDs, into `attrs`: the Wayland `app_id` (`wayland_app_id`, always
/// resolved) and the X11 `WM_CLASS` (`x11_class`: only an explicit
/// `WindowProps::app_id`; without one winit's default — `argv[0]`'s file
/// name, `RESOURCE_NAME` for the instance — is kept, as it always was).
/// `initial_scale` is the scale a Wayland surface starts at, before the
/// compositor sends one (#2652; the winit fork's
/// `WindowAttributesWayland::with_initial_scale_factor`). `activation_token`
/// is the xdg-activation token a Wayland window is created with (#2817,
/// `with_activation_token`): winit activates the surface before its initial
/// commit. The caller leaves it out where it does not apply.
#[allow(clippy::too_many_arguments)] // one per platform attribute it folds in
pub(crate) fn apply_to_attributes(
    mut attrs: WindowAttributes,
    steps: WindowSteps,
    backend: Backend,
    wayland_app_id: Option<&str>,
    x11_class: Option<&str>,
    layer: Option<&super::layer_shell::LayerSpec>,
    initial_scale: Option<f64>,
    activation_token: Option<&str>,
) -> WindowAttributes {
    let _ = (
        backend,
        wayland_app_id,
        x11_class,
        layer,
        initial_scale,
        activation_token,
    );
    if steps.inactive {
        attrs = attrs.with_active(false);
    }
    if steps.create_hidden {
        attrs = attrs.with_visible(false);
    }
    // One platform-attributes box per window, read by whichever backend the
    // event loop runs on — X11 discards a Wayland box, which is how an
    // explicit app_id used to miss WM_CLASS.
    #[cfg(freedesktop)]
    if backend == Backend::X11 {
        if let Some(class) = x11_class {
            use winit::platform::x11::WindowAttributesX11;
            let x11 = WindowAttributesX11::default().with_name(class, class);
            attrs = attrs.with_platform_attributes(Box::new(x11));
        }
    } else if wayland_app_id.is_some()
        || layer.is_some()
        || initial_scale.is_some()
        || activation_token.is_some()
    {
        use winit::platform::wayland::WindowAttributesWayland;
        let mut wayland = WindowAttributesWayland::default();
        if let Some(app_id) = wayland_app_id {
            wayland = wayland.with_name(app_id, app_id);
        }
        if let Some(layer) = layer {
            wayland = wayland.with_layer_shell(layer.to_winit());
        }
        if let Some(scale) = initial_scale {
            wayland = wayland.with_initial_scale_factor(scale);
        }
        // Activated before the surface's initial commit, as winit does with
        // a launch token (#2817).
        if let Some(token) = activation_token {
            wayland = wayland
                .with_activation_token(winit::window::ActivationToken::from_raw(token.into()));
        }
        attrs = attrs.with_platform_attributes(Box::new(wayland));
    }
    #[cfg(target_os = "windows")]
    if steps.win_tool_window {
        use winit::platform::windows::WindowAttributesWindows;
        let win = WindowAttributesWindows::default().with_skip_taskbar(true);
        attrs = attrs.with_platform_attributes(Box::new(win));
    }
    #[cfg(target_os = "macos")]
    if steps.mac_panel {
        use winit::platform::macos::WindowAttributesMacOS;
        // A click on the inactive panel acts at once: winit 0.31.0-beta.3+
        // always accepts the first mouse (`acceptsFirstMouse:` answers yes and
        // tags the press `is_macos_activation_click`, which rinch does not
        // filter), so `with_accepts_first_mouse(true)` is gone (#1962).
        let mac = WindowAttributesMacOS::default().with_panel(true);
        attrs = attrs.with_platform_attributes(Box::new(mac));
    }
    attrs
}

/// Warned once per process: Wayland cannot keep a window from taking focus.
static WAYLAND_WARNED: AtomicBool = AtomicBool::new(false);

/// One thing [`after_create`] does to a new window, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterCreate {
    /// Log once that Wayland cannot do what was asked.
    WarnWayland,
    /// Log once if a window asked to be a layer surface got an
    /// xdg-toplevel (no `zwlr_layer_shell_v1`: GNOME).
    CheckLayerShell,
    /// Windows: subclass for no-activate / tool-window.
    Win32Install {
        no_activate: bool,
        tool_window: bool,
    },
    /// macOS: `becomesKeyOnlyIfNeeded`, `hidesOnDeactivate = NO`.
    MacPanel,
    /// macOS: an exact window level and collection behavior bits to add.
    MacPlacement {
        level: Option<isize>,
        collection: u64,
    },
    /// X11: input hint, skip-taskbar and sticky states, before the map.
    X11Hints {
        no_input: bool,
        skip_taskbar: bool,
        sticky: bool,
    },
    /// Let the pointer through. Only when asked for: an ordinary window
    /// takes no hit-test call at all, exactly as before #1519.
    ClickThrough,
    /// Show the window created hidden.
    Show,
    /// Ask for always-on-top again, now mapped.
    ReassertOnTop,
}

/// What [`after_create`] does for `steps`. Pure, so the order and the
/// conditions are tested without a window.
pub(crate) fn after_create_actions(steps: WindowSteps, always_on_top: bool) -> Vec<AfterCreate> {
    let mut actions = Vec::new();
    if steps.wayland_unsupported {
        actions.push(AfterCreate::WarnWayland);
    }
    if steps.wayland_layer {
        actions.push(AfterCreate::CheckLayerShell);
    }
    if steps.win_no_activate || steps.win_tool_window {
        actions.push(AfterCreate::Win32Install {
            no_activate: steps.win_no_activate,
            tool_window: steps.win_tool_window,
        });
    }
    if steps.mac_panel {
        actions.push(AfterCreate::MacPanel);
    }
    if steps.mac_level.is_some() || steps.mac_collection != 0 {
        actions.push(AfterCreate::MacPlacement {
            level: steps.mac_level,
            collection: steps.mac_collection,
        });
    }
    if steps.x11_no_input || steps.x11_skip_taskbar || steps.x11_sticky {
        actions.push(AfterCreate::X11Hints {
            no_input: steps.x11_no_input,
            skip_taskbar: steps.x11_skip_taskbar,
            sticky: steps.x11_sticky,
        });
    }
    if steps.click_through {
        actions.push(AfterCreate::ClickThrough);
    }
    if steps.create_hidden {
        actions.push(AfterCreate::Show);
        // A window level set on an unmapped X11 window is a client message
        // the window manager ignores (EWMH asks for the property instead).
        if always_on_top {
            actions.push(AfterCreate::ReassertOnTop);
        }
    }
    actions
}

/// Adjust a freshly created window, then show it if it was created hidden:
/// on the event thread, in one go.
pub(crate) fn after_create(window: &dyn Window, steps: WindowSteps, always_on_top: bool) {
    event_host::on_window(window, move |window| {
        after_create_here(window, steps, always_on_top);
    });
}

fn after_create_here(window: &dyn Window, steps: WindowSteps, always_on_top: bool) {
    for action in after_create_actions(steps, always_on_top) {
        match action {
            AfterCreate::WarnWayland => {
                if !WAYLAND_WARNED.swap(true, Ordering::Relaxed) {
                    tracing::warn!(
                        "WindowProps::non_activating / skip_taskbar have no effect on Wayland: \
                         xdg-toplevel cannot refuse keyboard focus or a taskbar entry. \
                         Use App::prefer_x11(true) to run under XWayland, where they work."
                    );
                }
            }
            AfterCreate::CheckLayerShell => {
                if event_host::platform::surface_kind_of(window)
                    != super::layer_shell::WindowSurfaceKind::LayerShell
                    && !WAYLAND_WARNED.swap(true, Ordering::Relaxed)
                {
                    tracing::warn!(
                        "This Wayland compositor has no wlr-layer-shell (GNOME/Mutter): the \
                         overlay window is an ordinary xdg-toplevel, which cannot refuse keyboard \
                         focus or a taskbar entry. Use App::prefer_x11(true) to run under \
                         XWayland, where WindowProps::non_activating works."
                    );
                }
            }
            AfterCreate::Win32Install {
                no_activate,
                tool_window,
            } => {
                #[cfg(target_os = "windows")]
                event_host::platform::win32::install(window, no_activate, tool_window);
                let _ = (no_activate, tool_window);
            }
            AfterCreate::MacPanel => {
                #[cfg(target_os = "macos")]
                event_host::platform::macos::configure_panel(window);
            }
            AfterCreate::MacPlacement { level, collection } => {
                #[cfg(target_os = "macos")]
                event_host::platform::macos::place(window, level, collection);
                let _ = (level, collection);
            }
            AfterCreate::X11Hints {
                no_input,
                skip_taskbar,
                sticky,
            } => {
                #[cfg(freedesktop)]
                if let Err(e) =
                    event_host::platform::x11::set_hints(window, no_input, skip_taskbar, sticky)
                {
                    tracing::warn!("Could not set the X11 overlay hints: {e}");
                }
                let _ = (no_input, skip_taskbar, sticky);
            }
            AfterCreate::ClickThrough => set_click_through(window, true),
            AfterCreate::Show => window.set_visible(true),
            AfterCreate::ReassertOnTop => {
                window.set_window_level(winit::window::WindowLevel::AlwaysOnTop);
            }
        }
    }
}

/// Let pointer events through to whatever is under the window, or stop doing so:
/// an empty input region, or the whole window ([`set_input_region`]), committed
/// at once (no frame need follow a toggle).
pub(crate) fn set_click_through(window: &dyn Window, click_through: bool) {
    let empty: &[Rect] = &[];
    set_input_region(
        window,
        click_through.then_some(empty),
        window.scale_factor(),
        true,
    );
}

/// Give the window an input region (#2741): the union of `rects` (logical px
/// in the window), the whole window for `None`, nothing at all for an empty
/// slice. Returns whether the windowing system took the region itself; where
/// it did not (Windows, macOS: no OS region for a list of rects), the window
/// takes the pointer everywhere and the shell drops presses outside the region
/// (`ShellWindow::takes_press_at`), and only an empty region still lets the
/// pointer through (winit's whole-window `set_cursor_hittest`).
///
/// - **X11**: the window's `ShapeInput` region, set over rinch's own x11rb
///   connection (winit's `set_cursor_hittest` sends XFixes requests without
///   negotiating the XFixes version, which the server refuses, so it did
///   nothing there), in physical px at `scale`, at once.
/// - **Wayland**: `wl_surface.set_input_region` through the winit fork
///   (`WindowExtWayland::set_input_region`), in surface-local logical px.
///   Double-buffered: with `commit: false` it goes with the surface's next
///   commit, the frame the caller is about to present; `commit: true` commits
///   the surface now, for a change no frame follows. Before #2741 click-through
///   went through `set_cursor_hittest`, which set the region and never
///   committed it, so a toggle waited for the next frame.
pub(crate) fn set_input_region(
    window: &dyn Window,
    rects: Option<&[Rect]>,
    scale: f64,
    commit: bool,
) -> bool {
    let (physical, logical) = event_host::platform::region_px(rects, scale);
    event_host::platform::set_input_region(window, physical, logical, commit)
}

/// The desktop rectangle of the X11 monitor whose RandR CRTC is `crtc`
/// (winit's `MonitorHandle::native_id` there), `(x, y, width, height)`; `None`
/// when it cannot be read.
#[cfg(freedesktop)]
pub(crate) fn x11_crtc_rect(crtc: u32) -> Option<(i32, i32, u32, u32)> {
    match event_host::platform::x11::crtc_rect(crtc) {
        Ok(rect) => rect,
        Err(e) => {
            tracing::debug!("Could not read the RandR CRTC {crtc}: {e}");
            None
        }
    }
}

/// #1884: the RandR CRTC rectangles off a live X server (`$DISPLAY`), as
/// `connected_monitors` reads them, against RandR's own monitor list. Read
/// only. `cargo test -p rinch --lib live_crtc -- --ignored`.
#[cfg(all(test, freedesktop))]
mod live_crtc;

#[cfg(test)]
mod tests;
