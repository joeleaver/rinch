use super::*;

fn props(non_activating: bool, skip_taskbar: bool) -> WindowProps {
    WindowProps {
        non_activating,
        skip_taskbar,
        ..Default::default()
    }
}

#[test]
fn an_ordinary_window_takes_no_step_on_any_backend() {
    for b in [
        Backend::Windows,
        Backend::MacOs,
        Backend::X11,
        Backend::Wayland,
        Backend::Other,
    ] {
        assert_eq!(
            WindowSteps::plan(&props(false, false), false, b),
            WindowSteps::default(),
            "{b:?}"
        );
    }
}

#[test]
fn a_non_activating_window_is_shown_inactive() {
    let w = WindowSteps::plan(&props(true, false), false, Backend::Windows);
    assert!(w.inactive && w.create_hidden && w.win_no_activate && !w.win_tool_window);
    let m = WindowSteps::plan(&props(true, false), false, Backend::MacOs);
    // Not created hidden: winit-appkit's `set_visible(true)` is
    // `makeKeyAndOrderFront`, which would make the panel key (review F1).
    assert!(m.inactive && !m.create_hidden && m.mac_panel);
    let x = WindowSteps::plan(&props(true, false), false, Backend::X11);
    assert!(x.inactive && x.create_hidden && x.x11_no_input && !x.x11_skip_taskbar);
}

#[test]
fn skip_taskbar_alone_does_not_make_a_window_non_activating() {
    let w = WindowSteps::plan(&props(false, true), false, Backend::Windows);
    assert!(w.win_tool_window && w.create_hidden && !w.win_no_activate && !w.inactive);
    let x = WindowSteps::plan(&props(false, true), false, Backend::X11);
    assert!(x.x11_skip_taskbar && !x.x11_no_input && !x.inactive);
    // macOS has no per-window Dock entry to skip.
    let m = WindowSteps::plan(&props(false, true), false, Backend::MacOs);
    assert!(!m.mac_panel && !m.create_hidden);
}

/// Wayland (#1523): a non-activating window is a layer surface, which
/// also has no taskbar entry; `skip_taskbar` alone keeps the decorated
/// toplevel and warns, and so does a non-activating window told never to
/// be a layer surface.
#[test]
fn wayland_makes_a_layer_surface_or_warns_instead_of_pretending() {
    let w = WindowSteps::plan(&props(true, true), true, Backend::Wayland);
    assert!(w.wayland_layer && !w.wayland_unsupported);
    assert!(!w.create_hidden, "nothing to adjust before showing");
    assert!(w.click_through, "an empty input region works on Wayland");
    let skip = WindowSteps::plan(&props(false, true), false, Backend::Wayland);
    assert!(!skip.wayland_layer && skip.wayland_unsupported);
    let never = WindowProps {
        wayland_layer_shell: Some(false),
        ..props(true, false)
    };
    let n = WindowSteps::plan(&never, false, Backend::Wayland);
    assert!(!n.wayland_layer && n.wayland_unsupported);
    assert!(!WindowSteps::plan(&props(false, false), true, Backend::Wayland).wayland_unsupported);
}

#[test]
fn click_through_follows_the_runtime_state_not_the_props() {
    let p = WindowProps {
        click_through: true,
        ..Default::default()
    };
    assert!(!WindowSteps::plan(&p, false, Backend::X11).click_through);
    assert!(WindowSteps::plan(&props(false, false), true, Backend::X11).click_through);
}

#[test]
fn x11_is_forced_only_when_asked_and_reachable() {
    use std::ffi::OsStr;
    assert!(forces_x11(true, Some(OsStr::new(":0"))));
    assert!(!forces_x11(true, None));
    assert!(!forces_x11(true, Some(OsStr::new(""))));
    assert!(!forces_x11(false, Some(OsStr::new(":0"))));
}

#[test]
fn the_attributes_carry_inactive_and_hidden() {
    let steps = WindowSteps::plan(&props(true, false), false, Backend::X11);
    let attrs = apply_to_attributes(
        WindowAttributes::default(),
        steps,
        Backend::X11,
        None,
        None,
        None,
        None,
        None,
    );
    assert!(!attrs.active);
    assert!(!attrs.visible);
    let plain = apply_to_attributes(
        WindowAttributes::default(),
        WindowSteps::default(),
        Backend::X11,
        None,
        None,
        None,
        None,
        None,
    );
    assert!(plain.active && plain.visible);
}

/// The X11 hints on a real X server: needs `DISPLAY` (Xvfb or XWayland).
/// `cargo test -p rinch --lib overlay_window -- --ignored`.
#[cfg(freedesktop)]
#[test]
#[ignore = "needs an X server (DISPLAY)"]
fn x11_hints_land_on_the_window() {
    use x11rb::connection::Connection;
    use x11rb::properties::WmHints;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, WindowClass};

    let (conn, screen) = x11rb::connect(None).expect("an X server");
    let root = conn.setup().roots[screen].root;
    let xid = conn.generate_id().unwrap();
    conn.create_window(
        0,
        xid,
        root,
        0,
        0,
        10,
        10,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new(),
    )
    .unwrap();
    // A hint the window already had survives (the property is merged).
    let mut pre = WmHints::new();
    pre.urgent = true;
    pre.set(&conn, xid).unwrap();
    // So does a state already written (APPEND, not REPLACE).
    let state = conn
        .intern_atom(false, b"_NET_WM_STATE")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let above = conn
        .intern_atom(false, b"_NET_WM_STATE_ABOVE")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    {
        use x11rb::protocol::xproto::PropMode;
        use x11rb::wrapper::ConnectionExt as _;
        conn.change_property32(PropMode::REPLACE, xid, state, AtomEnum::ATOM, &[above])
            .unwrap();
    }

    event_host::platform::x11::set_hints_on(&conn, xid, true, true, true).unwrap();

    let hints = WmHints::get(&conn, xid).unwrap().reply().unwrap().unwrap();
    assert_eq!(hints.input, Some(false));
    assert!(hints.urgent);
    let skip = conn
        .intern_atom(false, b"_NET_WM_STATE_SKIP_TASKBAR")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let value = conn
        .get_property(false, xid, state, AtomEnum::ATOM, 0, 16)
        .unwrap()
        .reply()
        .unwrap();
    let atoms: Vec<u32> = value.value32().unwrap().collect();
    assert!(atoms.contains(&skip), "{atoms:?}");
    assert!(atoms.contains(&above), "{atoms:?}");
    // #1549: sticky, on every desktop.
    let sticky = conn
        .intern_atom(false, b"_NET_WM_STATE_STICKY")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    assert!(atoms.contains(&sticky), "{atoms:?}");
    let desktop = conn
        .intern_atom(false, b"_NET_WM_DESKTOP")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let d: Vec<u32> = conn
        .get_property(false, xid, desktop, AtomEnum::CARDINAL, 0, 1)
        .unwrap()
        .reply()
        .unwrap()
        .value32()
        .unwrap()
        .collect();
    assert_eq!(d, vec![0xFFFF_FFFF]);
}

/// The X11 window id behind a winit window, for the X tests.
#[cfg(freedesktop)]
fn test_xid(w: &dyn Window) -> u32 {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match w.window_handle().unwrap().as_raw() {
        RawWindowHandle::Xlib(h) => h.window as u32,
        RawWindowHandle::Xcb(h) => h.window.get(),
        other => panic!("not an X11 window: {other:?}"),
    }
}

/// Real winit X11 windows (never mapped: this may run on someone's
/// desktop), created by an `ApplicationHandler` that hands each one to
/// `make`. Built from the review of PR #1525.
#[cfg(freedesktop)]
fn with_x11_windows(
    make: impl FnMut(&dyn ActiveEventLoop) -> Vec<std::sync::Arc<dyn Window>> + 'static,
) -> Vec<std::sync::Arc<dyn Window>> {
    use std::time::Duration;
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::pump_events::EventLoopExtPumpEvents;
    use winit::platform::x11::EventLoopBuilderExtX11;
    use winit::window::WindowId;

    struct P<F> {
        make: F,
        wins: Vec<std::sync::Arc<dyn Window>>,
        done: bool,
    }
    impl<F: FnMut(&dyn ActiveEventLoop) -> Vec<std::sync::Arc<dyn Window>>> ApplicationHandler
        for P<F>
    {
        fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
            if !self.done {
                assert_eq!(Backend::of(el), Backend::X11);
                self.wins = (self.make)(el);
                self.done = true;
            }
        }
        fn window_event(&mut self, _: &dyn ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }
    let mut el = EventLoop::builder()
        .with_x11()
        .with_any_thread(true)
        .build()
        .expect("an X server");
    let mut p = P {
        make,
        wins: Vec::new(),
        done: false,
    };
    for _ in 0..20 {
        el.pump_app_events(Some(Duration::from_millis(20)), &mut p);
        if p.done {
            break;
        }
    }
    // Let winit flush its own connection's requests.
    for _ in 0..3 {
        el.pump_app_events(Some(Duration::from_millis(20)), &mut p);
    }
    assert!(p.done, "the event loop never offered to create surfaces");
    std::mem::take(&mut p.wins)
}

/// Real winit X11 windows, as the runtime creates them (one event loop:
/// winit allows one per process, so this is one test).
///
/// - F2 of the review of PR #1525: click-through must give the window an
///   empty input shape with rinch's software renderer attached. winit's
///   own `set_cursor_hittest` sends XFixes requests without negotiating
///   the version and is refused (the window kept 1 rectangle). Turning it
///   off restores the default (one rectangle, the window).
/// - An overlay carries `WM_HINTS.input = False` and its explicit
///   `app_id` as `WM_CLASS`; an ordinary window's `WM_CLASS` is left to
///   winit (`argv[0]`), as before #1519.
///
/// `cargo test -p rinch --lib overlay_window -- --ignored`.
#[cfg(freedesktop)]
#[test]
#[ignore = "needs an X server (DISPLAY)"]
fn x11_overlay_windows_on_a_real_server() {
    use std::sync::Arc;
    use x11rb::properties::WmHints;
    use x11rb::protocol::shape::{ConnectionExt as _, SK};
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

    let mut renderers = Vec::new();
    let wins = with_x11_windows(move |el| {
        let size = winit::dpi::PhysicalSize::new(100u32, 100u32);
        let a = WindowAttributes::default()
            .with_visible(false)
            .with_surface_size(size);
        let soft: Arc<dyn Window> = Arc::from(el.create_window(a).unwrap());
        renderers.push(crate::shell::softbuffer_renderer::SoftbufferRenderer::new(
            soft.clone(),
            100,
            100,
            false,
        ));

        let steps = WindowSteps::plan(&props(true, true), false, Backend::X11);
        let a = apply_to_attributes(
            WindowAttributes::default().with_surface_size(size),
            steps,
            Backend::X11,
            Some("ignored-on-x11"),
            Some("probe-app-id"),
            None,
            None,
            None,
        );
        assert!(!a.visible, "created hidden");
        let overlay: Arc<dyn Window> = Arc::from(el.create_window(a).unwrap());
        event_host::platform::x11::set_hints(
            &*overlay,
            steps.x11_no_input,
            steps.x11_skip_taskbar,
            steps.x11_sticky,
        )
        .unwrap();

        let plain = apply_to_attributes(
            WindowAttributes::default()
                .with_surface_size(size)
                .with_visible(false),
            WindowSteps::default(),
            Backend::X11,
            Some("resolved-app-id"),
            None,
            None,
            None,
            None,
        );
        let plain: Arc<dyn Window> = Arc::from(el.create_window(plain).unwrap());
        vec![soft, overlay, plain]
    });
    let (conn, _) = x11rb::connect(None).unwrap();

    let w = &*wins[0];
    let rects = || {
        conn.get_input_focus().unwrap().reply().unwrap();
        conn.shape_get_rectangles(test_xid(w), SK::INPUT)
            .unwrap()
            .reply()
            .unwrap()
            .rectangles
            .len()
    };
    assert_eq!(rects(), 1, "a new window takes the pointer everywhere");
    set_click_through(w, true);
    assert_eq!(rects(), 0, "click-through: an empty input shape");
    set_click_through(w, false);
    assert_eq!(rects(), 1, "off again: the window's own shape");
    set_click_through(w, true);
    assert_eq!(rects(), 0, "and on again");

    let wm_class = |id| {
        let c = conn
            .get_property(false, id, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)
            .unwrap()
            .reply()
            .unwrap();
        String::from_utf8_lossy(&c.value).into_owned()
    };
    let overlay = test_xid(&*wins[1]);
    assert_eq!(wm_class(overlay), "probe-app-id\0probe-app-id\0");
    let plain = wm_class(test_xid(&*wins[2]));
    assert!(
        !plain.is_empty() && !plain.contains("resolved-app-id"),
        "{plain:?}"
    );
    let hints = WmHints::get(&conn, overlay)
        .unwrap()
        .reply()
        .unwrap()
        .unwrap();
    assert_eq!(hints.input, Some(false));
}

/// F4 of the review: a `DISPLAY` that names no server falls back to the
/// default backend instead of aborting.
#[test]
fn a_refused_x11_connection_falls_back_to_the_default_backend() {
    let refused = build_event_loop(
        true,
        true,
        || Err::<&str, _>("XOpenDisplayFailed"),
        || Ok("default"),
    );
    assert_eq!(refused, Ok("default"));
    assert_eq!(
        build_event_loop(true, true, || Ok::<_, &str>("x11"), || Ok("default")),
        Ok("x11")
    );
    assert_eq!(
        build_event_loop(false, true, || Ok::<_, &str>("x11"), || Ok("default")),
        Ok("default"),
        "not asked: X11 is not even tried"
    );
}

/// #2761: the default backend failing too is answered, not a panic, and
/// it is the default's error that is answered (X11 was a preference).
#[test]
fn both_backends_refused_answer_the_default_backends_error() {
    assert_eq!(
        build_event_loop(
            true,
            true,
            || Err::<(), _>("x11 refused"),
            || Err("no compositor")
        ),
        Err("no compositor")
    );
    assert_eq!(
        build_event_loop(false, false, || Ok("x11"), || Err("no compositor")),
        Err("no compositor")
    );
}

/// #2761 review: with no Wayland display named the default backend is
/// X11 again, which winit refuses to build twice; X11's own error is the
/// answer and the default is not tried.
#[test]
fn x11_refused_with_no_wayland_answers_x11s_error() {
    let mut default_tried = false;
    assert_eq!(
        build_event_loop(
            true,
            false,
            || Err::<(), _>("XOpenDisplayFailed"),
            || {
                default_tried = true;
                Err("EventLoop can't be recreated")
            }
        ),
        Err("XOpenDisplayFailed")
    );
    assert!(!default_tried);
}

fn placed(level: WindowLevel, all_workspaces: bool, skip_taskbar: bool) -> WindowProps {
    WindowProps {
        level,
        visible_on_all_workspaces: all_workspaces,
        skip_taskbar,
        ..Default::default()
    }
}

/// #1549: each level's macOS number. `Floating` is winit's own
/// `AlwaysOnTop` (`kCGFloatingWindowLevel`), so rinch sets nothing.
#[test]
fn mac_levels_are_appkits_numbers() {
    assert_eq!(mac::level(WindowLevel::Normal), None);
    assert_eq!(mac::level(WindowLevel::Floating), None);
    assert_eq!(mac::level(WindowLevel::StatusBar), Some(25));
    assert_eq!(mac::level(WindowLevel::ScreenSaver), Some(1000));
    // `always_on_top` is `Floating`, and does not lower a raised level.
    let p = WindowProps {
        always_on_top: true,
        ..Default::default()
    };
    assert_eq!(p.effective_level(), WindowLevel::Floating);
    let p = WindowProps {
        always_on_top: true,
        level: WindowLevel::ScreenSaver,
        ..Default::default()
    };
    assert_eq!(p.effective_level(), WindowLevel::ScreenSaver);
    assert_eq!(
        WindowProps::default().effective_level(),
        WindowLevel::Normal
    );
}

/// #1549: the collection behavior bits, NSWindowCollectionBehavior's
/// values (AppKit headers), and the excluded bits a merge drops.
#[test]
fn mac_collection_behavior_bits() {
    assert_eq!(mac::collection(false, false), 0);
    // canJoinAllSpaces (1) | fullScreenAuxiliary (256).
    assert_eq!(mac::collection(true, false), 1 | 256);
    // ignoresCycle (64) | stationary (16).
    assert_eq!(mac::collection(false, true), 64 | 16);
    assert_eq!(mac::collection(true, true), 1 | 256 | 64 | 16);

    // Nothing to add: the window keeps what it has.
    assert_eq!(mac::merge(0b10_0110, 0), 0b10_0110);
    // moveToActiveSpace (2), managed (4), transient (8),
    // participatesInCycle (32), fullScreenPrimary (128) and
    // fullScreenNone (512) are each excluded by a bit added; an unrelated
    // bit (fullScreenAllowsTiling, 1 << 11) is kept.
    let current = 2 | 4 | 8 | 32 | 128 | 512 | (1 << 11);
    assert_eq!(
        mac::merge(current, mac::collection(true, true)),
        1 | 16 | 64 | 256 | (1 << 11)
    );
    // Each exclusion only on its own trigger.
    assert_eq!(mac::merge(2 | 4, mac::CAN_JOIN_ALL_SPACES), 1 | 4);
    assert_eq!(mac::merge(2 | 4 | 32, mac::STATIONARY), 2 | 16 | 32);
    assert_eq!(mac::merge(32 | 128, mac::IGNORES_CYCLE), 64 | 128);
    assert_eq!(mac::merge(32 | 128, mac::FULL_SCREEN_AUXILIARY), 32 | 256);
}

/// #1549: what each backend does with a level and all workspaces.
#[test]
fn placement_steps_per_backend() {
    let p = placed(WindowLevel::StatusBar, true, false);
    let m = WindowSteps::plan(&p, false, Backend::MacOs);
    assert_eq!(m.mac_level, Some(25));
    assert_eq!(m.mac_collection, 1 | 256);
    assert!(!m.create_hidden && !m.mac_panel);
    assert_eq!(
        after_create_actions(m, true),
        vec![AfterCreate::MacPlacement {
            level: Some(25),
            collection: 1 | 256
        }]
    );
    // A plain always-on-top window on macOS is winit's alone.
    let top = WindowProps {
        always_on_top: true,
        ..Default::default()
    };
    assert!(after_create_actions(WindowSteps::plan(&top, false, Backend::MacOs), true).is_empty());

    let x = WindowSteps::plan(&p, false, Backend::X11);
    assert!(x.x11_sticky && x.create_hidden && !x.x11_skip_taskbar);
    assert_eq!(
        after_create_actions(x, true),
        vec![
            AfterCreate::X11Hints {
                no_input: false,
                skip_taskbar: false,
                sticky: true
            },
            AfterCreate::Show,
            AfterCreate::ReassertOnTop,
        ]
    );
    // Windows and Wayland: the level is winit's `AlwaysOnTop` at
    // creation; all workspaces is not available, and takes no step.
    for b in [Backend::Windows, Backend::Wayland] {
        let s = WindowSteps::plan(&p, false, b);
        assert_eq!(s, WindowSteps::default(), "{b:?}");
    }
}

#[test]
fn after_create_does_what_the_steps_say_in_order() {
    // An ordinary window: nothing at all (no hit-test call either).
    assert!(after_create_actions(WindowSteps::default(), true).is_empty());
    let x = WindowSteps::plan(&props(true, true), true, Backend::X11);
    assert_eq!(
        after_create_actions(x, true),
        vec![
            AfterCreate::X11Hints {
                no_input: true,
                skip_taskbar: true,
                sticky: false
            },
            AfterCreate::ClickThrough,
            AfterCreate::Show,
            AfterCreate::ReassertOnTop,
        ]
    );
    let w = WindowSteps::plan(&props(true, false), false, Backend::Windows);
    assert_eq!(
        after_create_actions(w, false),
        vec![
            AfterCreate::Win32Install {
                no_activate: true,
                tool_window: false
            },
            AfterCreate::Show,
        ]
    );
    // macOS is never re-shown through set_visible (makeKeyAndOrderFront).
    let m = WindowSteps::plan(&props(true, true), false, Backend::MacOs);
    assert_eq!(
        after_create_actions(m, true),
        vec![
            AfterCreate::MacPanel,
            // skip_taskbar: out of window cycling and Mission Control.
            AfterCreate::MacPlacement {
                level: None,
                collection: 64 | 16
            },
        ]
    );
    let wl = WindowSteps::plan(&props(true, false), true, Backend::Wayland);
    assert_eq!(
        after_create_actions(wl, true),
        vec![AfterCreate::CheckLayerShell, AfterCreate::ClickThrough]
    );
}
