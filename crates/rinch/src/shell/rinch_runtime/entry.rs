//! The desktop entry points that build the runtime and run the event loop.

use super::*;

// ── Public entry points ──────────────────────────────────────────────────────

/// Run a rinch application using the rinch-dom rendering pipeline.
///
/// This is an alternative to [`run`](crate::shell::run) that uses rinch-dom
/// (Taffy + Parley + Vello) for layout and rendering.
///
/// # Example
///
/// ```ignore
/// use rinch::prelude::*;
///
/// fn app(__scope: &mut RenderScope) -> NodeHandle {
///     let count = Signal::new(0);
///     let count_inc = count.clone();
///     rsx! {
///         div { style: "display: flex; flex-direction: column; padding: 20px; gap: 10px;",
///             p { "Count: " {|| count.get().to_string()} }
///             button {
///                 onclick: move || count_inc.update(|n| *n += 1),
///                 style: "padding: 8px 16px; background-color: #007bff; color: white;",
///                 "Increment"
///             }
///         }
///     }
/// }
///
/// fn main() {
///     rinch::run_rinch("Counter", 800, 600, app);
/// }
/// ```
#[deprecated(
    since = "0.2.0",
    note = "use `App::new(component).title(title).size(width, height).run()`"
)]
pub fn run_rinch<F>(title: &str, width: u32, height: u32, component: F)
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    crate::logging::install_shell_subscriber();

    // Clear stale state
    events::clear_handlers();
    clear_context();

    // No display, or one gone before the loop is made (#2761): one line and
    // status 1, as for an error the running loop ends with.
    let event_loop = match overlay_window::new_event_loop() {
        Ok(event_loop) => event_loop,
        Err(error) => return crate::shell::run_error::exit_on_run_error(Err(error)),
    };

    let proxy = event_loop.create_proxy();

    // Register main thread and cross-thread dispatcher for Signal::send()
    // Dispatcher first: a worker sending between the two would otherwise be
    // classified "not the main thread" with no dispatcher to take its write,
    // and panic. In this order it is still unregistered there, and its write
    // is queued through the dispatcher (#1541).
    rinch_core::set_cross_thread_dispatcher(dispatch_to_main_thread);
    // The app's own interface is the main one, though a `RinchContext` may
    // have started before it on another thread (#3895).
    rinch_core::claim_main_thread();

    // Set up signal change notification
    rinch_core::set_on_signal_change(move || {
        send_native_event(RinchNativeEvent::ReRender);
    });

    let mut runtime = RinchRuntime::new(title, width, height, component, &[]);
    runtime.proxy = Some(proxy.clone());

    // Install push-based menu event handler (covers native + tray menus).
    // Without `native-menus` there is no muda to send a menu event.
    #[cfg(feature = "native-menus")]
    crate::menu::install_menu_event_handler();

    // Set native proxy for window control functions
    NATIVE_PROXY.with(|p| *p.borrow_mut() = Some(proxy.clone()));

    // Set global proxy so run_on_main_thread() works from any thread
    install_global_proxy(&proxy);

    // Start the debug IPC server when asked for (#2481): `RINCH_DEBUG`, else
    // `App::debug_interface`; off by default.
    #[cfg(feature = "debug")]
    {
        if debug_interface_wanted(
            std::env::var("RINCH_DEBUG").ok().as_deref(),
            DEBUG_INTERFACE_DEFAULT.load(std::sync::atomic::Ordering::Relaxed),
        ) {
            match rinch_debug::attach(title, move || {
                send_native_event(RinchNativeEvent::DebugCommand);
            }) {
                Ok((debug_server, cmd_rx)) => {
                    runtime.main.app._debug_server = Some(debug_server);
                    runtime.main.app.debug_cmd_rx = Some(cmd_rx);
                }
                Err(e) => {
                    tracing::warn!("Failed to start rinch-debug server: {}", e);
                }
            }
        }
    }

    crate::shell::run_error::exit_on_run_error(crate::shell::run_error::run_result(
        event_loop.run_app(runtime),
    ));
}

/// Run a rinch-dom application with full window configuration.
#[deprecated(
    since = "0.2.0",
    note = "use `App::new(component).window_props(props).run()`"
)]
pub fn run_rinch_with_window_props<F>(component: F, props: rinch_core::element::WindowProps)
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    crate::shell::run_error::exit_on_run_error(try_run_rinch_with_window_props_and_menu(
        component,
        props,
        None,
        &[],
    ));
}

/// Assemble the runtime from everything that is **not** the event loop.
///
/// Extracted so this assembly can be unit-tested: [`RinchRuntime::new`] opens
/// no window, so window props, the native menu and the bundled faces can all be
/// pinned without a display. Its caller cannot be tested at all — it creates the
/// winit event loop and then never returns — which is exactly why as little as
/// possible happens there.
///
/// What that leaves untested is the caller forwarding its own four arguments
/// into this call. That residue is structural and shared with every other
/// terminal path in the crate (issue #493): a *new* call site cannot silently
/// drop the fonts, because the parameter is required and has no default.
pub(super) fn build_runtime<F>(
    component: F,
    props: &rinch_core::element::WindowProps,
    native_menu: Option<crate::menu::NativeMenuBar>,
    fonts: &[crate::font::AppFont],
) -> RinchRuntime
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    let app = super::content_window::app_for_window(component, props);
    let mut runtime = RinchRuntime::with_app(&props.title, props.width, props.height, app, fonts);
    runtime.main.app.set_window_props(props.clone());
    runtime.native_menu = native_menu;
    runtime
}

/// Run a rinch-dom application with full window configuration, an optional
/// native menu, and the app's own bundled typefaces.
///
/// The single desktop dispatch target: [`App::run`](crate::App::run) resolves
/// every builder option and lands here. `fonts` is a parameter rather than
/// something registered beforehand because the faces have to reach the
/// `RinchApp` at construction — ahead of the window, and therefore ahead of
/// the first layout pass. Pass `&[]` for a build that carries none.
///
/// An error the event loop ends with (the Wayland compositor going away,
/// #2531), or is built with (no display, #2761), is logged in one line and
/// the process exits with status 1; the app's state is dropped first. [`App::try_run`](crate::App::try_run)
/// returns it instead.
///
/// Takes muda's menu, so it exists only with `native-menus`; a build without
/// them runs through [`App`](crate::App), whose menu is the DOM bar (#2435).
#[cfg(feature = "native-menus")]
pub fn run_rinch_with_window_props_and_menu<F>(
    component: F,
    props: rinch_core::element::WindowProps,
    native_menu: Option<muda::Menu>,
    fonts: &[crate::font::AppFont],
) where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    crate::shell::run_error::exit_on_run_error(try_run_rinch_with_window_props_and_menu(
        component,
        props,
        // Kept by its key, like a menu rinch built.
        native_menu.map(crate::menu::NativeMenuBar::adopt),
        fonts,
    ));
}

/// `run_rinch_with_window_props_and_menu`, answering how the event loop
/// ended rather than exiting on an error: what
/// [`App::try_run`](crate::App::try_run) runs.
pub(crate) fn try_run_rinch_with_window_props_and_menu<F>(
    component: F,
    props: rinch_core::element::WindowProps,
    native_menu: Option<crate::menu::NativeMenuBar>,
    fonts: &[crate::font::AppFont],
) -> Result<(), crate::RunError>
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    crate::logging::install_shell_subscriber();

    events::clear_handlers();
    clear_context();

    // No display, or one gone before the loop is made (#2761): answered as
    // the running loop's errors are, before anything of the app is built.
    let event_loop = overlay_window::new_event_loop()?;

    let proxy = event_loop.create_proxy();

    // Register main thread and cross-thread dispatcher for Signal::send()
    // Dispatcher first: a worker sending between the two would otherwise be
    // classified "not the main thread" with no dispatcher to take its write,
    // and panic. In this order it is still unregistered there, and its write
    // is queued through the dispatcher (#1541).
    rinch_core::set_cross_thread_dispatcher(dispatch_to_main_thread);
    // The app's own interface is the main one, though a `RinchContext` may
    // have started before it on another thread (#3895).
    rinch_core::claim_main_thread();

    rinch_core::set_on_signal_change(move || {
        send_native_event(RinchNativeEvent::ReRender);
    });

    // A stub entry rinch wrote earlier must not hide the app's packaged
    // launcher once one is installed (#3412).
    #[cfg(freedesktop)]
    retire_shadowing_stub(&resolved_app_id(props.app_id.as_deref()));
    #[cfg(all(freedesktop, feature = "system-tray"))]
    if let Some(id) = props.app_id.as_deref() {
        let _ = DECLARED_APP_ID.set(id.to_string());
    }
    let mut runtime = build_runtime(component, &props, native_menu, fonts);
    runtime.proxy = Some(proxy.clone());

    // Install push-based menu event handler (covers native + tray menus).
    // Without `native-menus` there is no muda to send a menu event.
    #[cfg(feature = "native-menus")]
    crate::menu::install_menu_event_handler();

    // Set native proxy for window control functions
    NATIVE_PROXY.with(|p| *p.borrow_mut() = Some(proxy.clone()));

    // Set global proxy so run_on_main_thread() works from any thread
    install_global_proxy(&proxy);

    #[cfg(feature = "debug")]
    {
        if debug_interface_wanted(
            std::env::var("RINCH_DEBUG").ok().as_deref(),
            DEBUG_INTERFACE_DEFAULT.load(std::sync::atomic::Ordering::Relaxed),
        ) {
            match rinch_debug::attach(&props.title, move || {
                send_native_event(RinchNativeEvent::DebugCommand);
            }) {
                Ok((debug_server, cmd_rx)) => {
                    runtime.main.app._debug_server = Some(debug_server);
                    runtime.main.app.debug_cmd_rx = Some(cmd_rx);
                }
                Err(e) => {
                    tracing::warn!("Failed to start rinch-debug server: {}", e);
                }
            }
        }
    }

    // An exit sent from another thread since `App::try_run` looked (while
    // the display was connected to and the app mounted, #3015), now queued
    // for this runtime, ends the run here, before its first window is made.
    // One sent from here on is the running loop's. When the run ends, what
    // it left queued is dropped with it.
    //
    // The runtime is dropped inside `run_app` whichever way it ends (its
    // `Drop` is the shutdown: windows closed, documents disposed), so an
    // error here finds nothing of the app left to clean up.
    run_unless_exit_asked(runtime, |runtime| {
        crate::shell::run_error::run_result(event_loop.run_app(runtime))
    })
}

/// [`App::debug_interface`](crate::App::debug_interface), stored before the
/// event loop starts.
static DEBUG_INTERFACE_DEFAULT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn set_debug_interface_default(on: bool) {
    DEBUG_INTERFACE_DEFAULT.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the shell starts the debug server (issue #2481): `RINCH_DEBUG`
/// when it is set and not empty (`0` off, anything else on), else the app's
/// choice, which is off unless it called `App::debug_interface(true)`. It used
/// to start unless `RINCH_DEBUG=0`, so every app built with the `debug`
/// feature was reachable from the moment it started.
#[cfg_attr(not(feature = "debug"), allow(dead_code))]
fn debug_interface_wanted(env: Option<&str>, app_default: bool) -> bool {
    match env {
        Some("") | None => app_default,
        Some(v) => v != "0",
    }
}

#[cfg(test)]
mod debug_interface_2481_tests {
    use super::debug_interface_wanted;

    #[test]
    fn off_unless_turned_on() {
        assert!(!debug_interface_wanted(None, false), "on with nothing set");
        assert!(!debug_interface_wanted(Some(""), false));
        assert!(debug_interface_wanted(Some("1"), false));
        assert!(!debug_interface_wanted(Some("0"), false));
    }

    #[test]
    fn the_variable_overrides_the_app_either_way() {
        assert!(debug_interface_wanted(None, true));
        assert!(!debug_interface_wanted(Some("0"), true));
        assert!(debug_interface_wanted(Some("1"), true));
    }
}
