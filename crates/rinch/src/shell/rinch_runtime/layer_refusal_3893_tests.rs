//! #3893: an app with an interface thread and the GPU renderer gets no Wayland
//! layer window, however it asks, and no toplevel in its place. With the
//! software renderer it gets them. The runtime runs
//! over a [`FakeDesktop`], the calling thread its interface. No window that
//! is made here is shown, so no renderer starts.

use super::*;
use crate::shell::event_host::loop_tests::FakeDesktop;
#[cfg(feature = "gpu-renderer")]
use crate::shell::layer_shell::uses_layer_shell;
use crate::shell::renderer::Renderer;
use crate::window_handle::WindowHandle;
use rinch_core::element::{LayerSurface, WindowProps};
use winit::application::ApplicationHandler;
use winit::event_loop::ActiveEventLoop;

const LAYER_SHELL: &[&str] = &["wl_compositor", "zwlr_layer_shell_v1"];

fn component(scope: &mut RenderScope) -> NodeHandle {
    scope.create_element("div")
}

fn hidden(props: WindowProps) -> WindowProps {
    WindowProps {
        title: "asked".into(),
        visible: false,
        ..props
    }
}

/// The two kinds of layer window: an app's own surface, and an overlay.
fn layer_windows() -> [WindowProps; 2] {
    [
        hidden(WindowProps {
            wayland_layer: Some(LayerSurface::default()),
            ..Default::default()
        }),
        hidden(WindowProps {
            non_activating: true,
            ..Default::default()
        }),
    ]
}

fn runtime(props: &WindowProps) -> RinchRuntime {
    super::entry::build_runtime(component, props, None, &[])
}

/// The renderer the calling test's app asks for, whatever the environment says.
fn renderer(choice: Renderer) {
    crate::shell::renderer::CHOSEN_BY_TEST.set(Some(choice));
}

/// A runtime whose main window, an ordinary one, was made hidden.
#[cfg(feature = "gpu-renderer")]
fn started(desktop: &FakeDesktop) -> RinchRuntime {
    let mut runtime = runtime(&hidden(WindowProps::default()));
    runtime.can_create_surfaces(&desktop.event_loop);
    assert_eq!(desktop.made(), ["asked"]);
    runtime
}

#[cfg(feature = "gpu-renderer")]
#[test]
fn a_main_window_ends_the_run_unmade() {
    renderer(Renderer::Auto);
    let desktop = FakeDesktop::start(Backend::Wayland, LAYER_SHELL);
    for props in layer_windows() {
        for visible in [true, false] {
            let props = WindowProps {
                visible,
                ..props.clone()
            };
            let mut runtime = runtime(&props);
            runtime.can_create_surfaces(&desktop.event_loop);
            assert!(desktop.event_loop.exiting());
            assert!(desktop.made().is_empty(), "no OS window");
            assert!(runtime.main.app.doc.is_none(), "its content is not built");
            match runtime.take_refused() {
                Some(crate::RunError::Unsupported(why)) => {
                    assert!(
                        why.contains("\"asked\"")
                            && why.contains("App::run")
                            && why.contains("Renderer::Software"),
                        "{why}"
                    );
                }
                other => panic!("refused as unsupported, not {other:?}"),
            }
        }
    }
}

/// Where the window would be a toplevel anyway it is one: X11, a compositor
/// without the layer shell, an overlay that opts out.
#[test]
fn what_is_no_layer_window_is_made() {
    let [surface, overlay] = layer_windows();
    let opted_out = WindowProps {
        wayland_layer_shell: Some(false),
        ..overlay.clone()
    };
    for (backend, interfaces, props) in [
        (Backend::X11, &[][..], &surface),
        (Backend::X11, &[][..], &overlay),
        (Backend::Wayland, &["wl_compositor"][..], &surface),
        (Backend::Wayland, LAYER_SHELL, &opted_out),
    ] {
        let desktop = FakeDesktop::start(backend, interfaces);
        let mut runtime = runtime(props);
        runtime.can_create_surfaces(&desktop.event_loop);
        assert!(!desktop.event_loop.exiting());
        assert_eq!(desktop.made(), ["asked"], "{backend:?} {interfaces:?}");
        assert!(runtime.take_refused().is_none());
    }
}

thread_local! {
    static HANDLE: std::cell::Cell<Option<WindowHandle>> = const { std::cell::Cell::new(None) };
    static CLOSED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static BUILT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "gpu-renderer")]
fn counted(scope: &mut RenderScope) -> NodeHandle {
    BUILT.with(|b| b.set(b.get() + 1));
    scope.create_element("div")
}

/// `open_window` and the `Window` element: the handle closes, `on_closed`
/// runs once and nothing is made.
#[cfg(feature = "gpu-renderer")]
#[test]
fn an_opened_window_closes_unmade() {
    renderer(Renderer::Auto);
    let desktop = FakeDesktop::start(Backend::Wayland, LAYER_SHELL);
    let mut runtime = started(&desktop);
    for (i, props) in layer_windows().into_iter().enumerate() {
        let doc = runtime.main.app.doc.clone().expect("mounted");
        let mut scope = RenderScope::new(doc, rinch_core::NodeId(0));
        crate::__window_component(
            &mut scope,
            props,
            |h| HANDLE.with(|c| c.set(Some(h))),
            || CLOSED.with(|c| c.set(c.get() + 1)),
            counted,
        );
        let handle = HANDLE.with(|c| c.get()).expect("opened");
        assert!(handle.is_open());
        runtime.open_pending_window(handle.id(), &desktop.event_loop);
        assert!(!handle.is_open());
        assert!(!crate::windows().contains(&handle));
        assert_eq!(CLOSED.with(|c| c.get()), i as u32 + 1, "on_closed once");
    }
    assert!(runtime.others.is_empty());
    assert_eq!(BUILT.with(|b| b.get()), 0, "content is not built");
    assert_eq!(desktop.made(), ["asked"], "only the main window");
}

/// `set_current_window_layer`: the window stays what it is, shown or hidden,
/// and is no layer surface at its next show either.
#[cfg(feature = "gpu-renderer")]
#[test]
fn a_toplevel_stays_one() {
    renderer(Renderer::Auto);
    let desktop = FakeDesktop::start(Backend::Wayland, LAYER_SHELL);
    let mut runtime = started(&desktop);
    let shown = winit::window::WindowAttributes::default().with_title("shown");
    let shown = desktop.event_loop.create_window(shown).expect("a window");
    runtime.main.window = Some(crate::shell::window::WinitWindow::new(shown));
    for hide in [false, true] {
        if hide {
            runtime.hide_window();
        }
        // An output that is gone would close the window, were it asked first.
        let surface = LayerSurface {
            output_id: Some(rinch_core::element::OutputId::from_raw(4242)),
            ..Default::default()
        };
        runtime.run_native_events(
            vec![(
                EventFor::Window(runtime.main_handle),
                RinchNativeEvent::SetWindowLayer(Box::new(surface)),
            )],
            &desktop.event_loop,
        );
        assert_eq!(runtime.main.window.is_none(), hide);
        let props = runtime.main.app.window_props.as_ref().unwrap();
        assert!(props.wayland_layer.is_none(), "nothing is stored");
        assert!(!uses_layer_shell(props, Backend::Wayland));
        assert!(!desktop.event_loop.exiting());
    }
    assert_eq!(desktop.made(), ["asked", "shown"], "not made again");
}

/// `window_roles` says what an app here can have: no layer surfaces. With one
/// thread it says what the compositor offers, and nothing is refused.
#[cfg(feature = "gpu-renderer")]
#[test]
fn the_roles_offer_no_layer_surface() {
    renderer(Renderer::Auto);
    use crate::shell::layer_shell::{refusal, roles_to_publish};
    let desktop = FakeDesktop::start(Backend::Wayland, LAYER_SHELL);
    assert!(!roles_to_publish(&desktop.event_loop).layer_shell);
    let before = crate::shell::event_host::role_for_test();
    crate::shell::event_host::set_role(crate::shell::event_host::Role::OneThread);
    let offered = roles_to_publish(&desktop.event_loop).layer_shell;
    let refused = refusal(&layer_windows()[0], &desktop.event_loop);
    crate::shell::event_host::set_role(before);
    assert!(offered);
    assert_eq!(refused, None);
}

/// The software renderer: a main window and an opened one are layer windows,
/// the roles say so, and popups are offered.
#[test]
fn the_software_renderer_has_them() {
    use crate::shell::layer_shell::{refusal, roles_to_publish};
    renderer(Renderer::Software);
    for props in layer_windows() {
        let desktop = FakeDesktop::start(Backend::Wayland, LAYER_SHELL);
        assert!(roles_to_publish(&desktop.event_loop).layer_shell);
        assert_eq!(refusal(&props, &desktop.event_loop), None);
        let mut runtime = runtime(&props);
        runtime.can_create_surfaces(&desktop.event_loop);
        assert!(!desktop.event_loop.exiting());
        assert_eq!(desktop.made(), ["asked"]);
        assert!(crate::popup::popups_supported());
    }
}

/// The GPU renderer has popups all the same: each is presented by a thread of
/// its own, which a layer window cannot be.
#[cfg(feature = "gpu-renderer")]
#[test]
fn the_gpu_renderer_has_popups() {
    renderer(Renderer::Auto);
    for (backend, has) in [(Backend::Wayland, true), (Backend::X11, false)] {
        let desktop = FakeDesktop::start(backend, LAYER_SHELL);
        let _runtime = started(&desktop);
        assert_eq!(crate::popup::popups_supported(), has, "{backend:?}");
    }
}

/// An app that set the GPU up itself presents on it even when it asks for the
/// software renderer, so it is refused too. In a process of its own: that
/// setup is the process's.
#[cfg(feature = "gpu-renderer")]
#[test]
fn a_gpu_of_the_apps_own_counts_whatever_the_choice() {
    use crate::shell::desktop::{GpuInit, set_gpu_init};
    use crate::shell::layer_shell::{refusal, roles_to_publish};
    const ALONE: &str = "RINCH_TEST_OWN_GPU_3893";
    if std::env::var_os(ALONE).is_some() {
        renderer(Renderer::Software);
        set_gpu_init(GpuInit::Config(Box::default()));
        let desktop = FakeDesktop::start(Backend::Wayland, LAYER_SHELL);
        assert!(!roles_to_publish(&desktop.event_loop).layer_shell);
        for props in layer_windows() {
            assert!(refusal(&props, &desktop.event_loop).is_some());
        }
        let _runtime = started(&desktop);
        assert!(crate::popup::popups_supported());
        return;
    }
    let name = concat!(
        module_path!(),
        "::a_gpu_of_the_apps_own_counts_whatever_the_choice"
    );
    let name = name.split_once("::").map_or(name, |(_, rest)| rest);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--test-threads=1", "--nocapture"])
        .env(ALONE, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    // A filter that matched nothing also exits successfully.
    assert!(
        out.status.success() && stdout.contains("test result: ok. 1 passed"),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
