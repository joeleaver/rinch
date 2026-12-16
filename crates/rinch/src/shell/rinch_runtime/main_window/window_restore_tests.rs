use super::window_geometry::{MonitorRect, WindowReading, published_test_guard};
use super::*;
use crate::windows::{WindowRestore, current_window_restore};
use rinch_core::element::WindowProps;
use winit::dpi::{PhysicalPosition, PhysicalSize};

fn component(scope: &mut RenderScope) -> NodeHandle {
    scope.create_element("div")
}

fn one_monitor() -> Vec<MonitorRect> {
    vec![MonitorRect {
        position: PhysicalPosition::new(0, 0),
        size: PhysicalSize::new(1920, 1080),
        scale: 1.0,
        name: None,
    }]
}

fn runtime(props: WindowProps) -> RinchRuntime {
    build_runtime(
        component,
        &WindowProps {
            width: 800,
            height: 600,
            ..props
        },
        None,
        &[],
    )
}

fn attributes(runtime: &mut RinchRuntime, first_appearance: bool) -> WindowAttributes {
    let steps = runtime.main.main_window_steps(Backend::X11, true);
    runtime
        .main
        .main_window_attributes(steps, Backend::X11, false, first_appearance)
}

/// #2095's runtime wiring, without a surface: a renderer that starts
/// publishes what it does (software: `Unsupported`), `apply_vsync`
/// publishes the request against it, hiding and shutting down return to
/// `Pending`.
#[test]
fn the_runtime_publishes_its_windows_pacing_2095() {
    use crate::window::{Presentation, presentation, set_vsync};
    let _lock = crate::window::VSYNC_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    set_vsync(true);
    crate::window::publish_pacing(None);
    let mut rt = runtime(WindowProps::default());
    assert_eq!(presentation(), Presentation::Pending);

    // The software renderer (no GPU renderer started).
    #[cfg(feature = "gpu-renderer")]
    rt.main.renderer_started(None);
    #[cfg(not(feature = "gpu-renderer"))]
    rt.main.note_renderer_pacing();
    assert_eq!(presentation(), Presentation::Unsupported);
    assert_eq!(set_vsync(false), Presentation::Unsupported);

    // A GPU surface with Mailbox, as `pacing_outcomes` reports one.
    rt.main.pacing = Some(crate::window::PacingOutcomes {
        on: Presentation::Vsync,
        off: Presentation::Mailbox,
    });
    rt.apply_vsync();
    assert_eq!(presentation(), Presentation::Mailbox, "off, as applied");

    rt.hide_window();
    assert_eq!(presentation(), Presentation::Pending, "hidden");
    assert_eq!(set_vsync(true), Presentation::Pending);

    rt.main.pacing = Some(crate::window::PacingOutcomes::UNSUPPORTED);
    crate::window::publish_pacing(rt.main.pacing);
    drop(rt);
    assert_eq!(set_vsync(true), Presentation::Pending, "shut down");
    crate::window::publish_pacing(None);
}

impl RinchRuntime {
    fn take_reading_unnamed(&mut self, r: WindowReading) {
        self.main.take_reading(r, None);
    }
}

fn reading(maximized: bool, pos: (i32, i32), size: (u32, u32)) -> WindowReading {
    WindowReading {
        maximized,
        minimized: false,
        scale: 1.0,
        position: Some(PhysicalPosition::new(pos.0, pos.1)),
        surface: PhysicalSize::new(size.0, size.1),
    }
}

/// The tray-app path: `visible: false` + `maximized: true`. The first
/// show is the first appearance, so it publishes the geometry the window
/// is created with; without it the restore answered the maximized size
/// and no position (Windows maximizes at creation, so the first reading
/// is already maximized).
#[test]
fn a_hidden_start_publishes_the_restore_geometry_at_its_first_show() {
    let _guard = published_test_guard();
    let mut rt = runtime(WindowProps {
        visible: false,
        maximized: true,
        x: Some(100),
        y: Some(80),
        ..Default::default()
    });
    assert!(
        !rt.main.begin_appearance(one_monitor(), false),
        "the sizing window"
    );
    assert_eq!(current_window_restore(), None, "nothing on screen yet");
    assert!(
        rt.main.begin_appearance(one_monitor(), true),
        "the first show"
    );
    let attrs = attributes(&mut rt, true);
    assert!(attrs.maximized);
    assert_eq!(
        attrs.position,
        Some(Position::Physical(PhysicalPosition::new(100, 80)))
    );
    rt.main.maximize_wait =
        window_geometry::MaximizeWait::after_create(&attrs, false, std::time::Instant::now());
    rt.take_reading_unnamed(reading(true, (0, 0), (1920, 1050)));
    assert_eq!(
        current_window_restore(),
        Some(WindowRestore {
            position: Some((100.0, 80.0)),
            size: (800.0, 600.0),
            maximized: true,
            monitor: None,
        })
    );
    // A later show is no first appearance and publishes nothing new.
    rt.main.shown_once = true;
    assert!(!rt.main.begin_appearance(one_monitor(), true));
}

/// X11: the window manager maximizes later, and a resize can come while
/// the window does not say it is maximized yet. The restore keeps the
/// creation geometry and `maximized: true`.
#[test]
fn a_resize_before_the_maximize_is_reported_is_not_the_restore_geometry() {
    let _guard = published_test_guard();
    let mut rt = runtime(WindowProps {
        maximized: true,
        x: Some(100),
        y: Some(80),
        ..Default::default()
    });
    assert!(rt.main.begin_appearance(one_monitor(), true));
    let attrs = attributes(&mut rt, true);
    rt.main.maximize_wait =
        window_geometry::MaximizeWait::after_create(&attrs, false, std::time::Instant::now());
    rt.take_reading_unnamed(reading(false, (100, 80), (800, 600)));
    rt.take_reading_unnamed(reading(false, (0, 0), (1920, 1050)));
    assert_eq!(
        current_window_restore(),
        Some(WindowRestore {
            position: Some((100.0, 80.0)),
            size: (800.0, 600.0),
            maximized: true,
            monitor: None,
        })
    );
    assert_eq!(
        rt.main.saved_geometry.size, None,
        "no normal geometry recorded"
    );
}

/// `WindowProps::x`/`y` out of reach (a monitor unplugged since it was
/// saved) is not given to winit; in reach it is.
#[test]
fn a_requested_position_out_of_reach_is_left_to_the_system() {
    let _guard = published_test_guard();
    let mut gone = runtime(WindowProps {
        x: Some(5000),
        y: Some(100),
        ..Default::default()
    });
    gone.main.begin_appearance(one_monitor(), true);
    assert_eq!(gone.main.requested_position(), None);
    assert_eq!(attributes(&mut gone, true).position, None);
    assert_eq!(current_window_restore().and_then(|r| r.position), None);
}

/// And one in reach is, in desktop pixels, and is what the restore
/// answers.
#[test]
fn a_requested_position_in_reach_is_taken() {
    let _guard = published_test_guard();
    let mut here = runtime(WindowProps {
        x: Some(300),
        y: Some(200),
        ..Default::default()
    });
    here.main.begin_appearance(one_monitor(), true);
    assert_eq!(
        attributes(&mut here, true).position,
        Some(Position::Physical(PhysicalPosition::new(300, 200)))
    );
    assert_eq!(
        current_window_restore().and_then(|r| r.position),
        Some((300.0, 200.0))
    );
}

/// A show after a hide drops a saved position out of reach on the
/// monitors connected now, and keeps one in reach.
#[test]
fn a_show_drops_a_saved_position_out_of_reach() {
    let _guard = published_test_guard();
    let mut rt = runtime(WindowProps::default());
    rt.main.shown_once = true;
    let gone = Position::Physical(PhysicalPosition::new(5000, 100));
    rt.main.saved_geometry.position = Some(gone);
    assert!(!rt.main.begin_appearance(one_monitor(), true));
    assert_eq!(rt.main.saved_geometry.position, None);

    let kept = Position::Physical(PhysicalPosition::new(300, 200));
    rt.main.saved_geometry.position = Some(kept);
    rt.main.begin_appearance(one_monitor(), true);
    assert_eq!(rt.main.saved_geometry.position, Some(kept));
    // With no saved size, the window's own size decides: 800 wide at
    // x = 1880 leaves 40 columns on screen.
    let sliver = Position::Physical(PhysicalPosition::new(1880, 200));
    rt.main.saved_geometry.position = Some(sliver);
    rt.main.begin_appearance(one_monitor(), true);
    assert_eq!(rt.main.saved_geometry.position, None);
}

/// #1884: `WindowProps::monitor` settles a mixed-scale position — A
/// (scale 1) at x 0..1920, B (scale 2) at 1920..5760; (1050, 50) is on
/// both — and the restore answers the monitor it was placed on.
#[test]
fn the_requested_monitor_places_the_window_and_is_published() {
    let _guard = published_test_guard();
    let mons = || {
        vec![
            MonitorRect {
                position: PhysicalPosition::new(0, 0),
                size: PhysicalSize::new(1920, 1080),
                scale: 1.0,
                name: Some("A".to_string()),
            },
            MonitorRect {
                position: PhysicalPosition::new(1920, 0),
                size: PhysicalSize::new(3840, 2160),
                scale: 2.0,
                name: Some("B".to_string()),
            },
        ]
    };
    let mut rt = runtime(WindowProps {
        x: Some(1050),
        y: Some(50),
        monitor: Some("B".to_string()),
        ..Default::default()
    });
    assert!(rt.main.begin_appearance(mons(), true));
    assert_eq!(
        attributes(&mut rt, true).position,
        Some(Position::Physical(PhysicalPosition::new(2100, 100)))
    );
    let restore = current_window_restore().unwrap();
    assert_eq!(
        (restore.position, restore.monitor.as_deref()),
        (Some((1050.0, 50.0)), Some("B"))
    );
}

/// A position the app sets while the window is hidden is on no monitor
/// rinch can name: the published name goes with the old position.
#[test]
fn a_position_set_while_hidden_drops_the_monitor_name() {
    let _guard = published_test_guard();
    window_geometry::publish_window(
        None,
        &reading(false, (100, 80), (800, 600)),
        Some("A".to_string()),
    );
    assert_eq!(
        current_window_restore().unwrap().monitor.as_deref(),
        Some("A")
    );
    window_geometry::publish_hidden(None, Some((300.0, 200.0)), None);
    assert_eq!(current_window_restore().unwrap().monitor, None);
}

/// #1884 re-review (D1): the window manager never maximizes a window
/// created maximized; it is dragged inside the grace and then left
/// alone, so no event reads it again. The reading taken when the grace
/// ends records the move and that it is not maximized; after it the
/// wait has no deadline, so no timed wake is armed for it again.
#[test]
fn the_reading_at_the_end_of_the_grace_records_a_refused_maximize() {
    let _guard = published_test_guard();
    let mut rt = runtime(WindowProps {
        maximized: true,
        x: Some(100),
        y: Some(80),
        ..Default::default()
    });
    assert!(rt.main.begin_appearance(one_monitor(), true));
    let attrs = attributes(&mut rt, true);
    rt.main.maximize_wait =
        window_geometry::MaximizeWait::after_create(&attrs, false, std::time::Instant::now());
    rt.take_reading_unnamed(reading(false, (100, 80), (800, 600)));
    rt.take_reading_unnamed(reading(false, (700, 400), (800, 600)));
    let restore = current_window_restore().unwrap();
    assert!(restore.maximized, "inside the grace: still waiting");
    assert!(rt.main.maximize_wait.deadline().is_some(), "a wake is due");
    rt.main
        .settle_maximize_wait_with(Some((reading(false, (700, 400), (800, 600)), None)));
    let restore = current_window_restore().unwrap();
    assert_eq!(
        (restore.maximized, restore.position),
        (false, Some((700.0, 400.0)))
    );
    assert_eq!(rt.main.maximize_wait.deadline(), None, "no wake after it");
    // A window that is not shown (or none) still ends the wait.
    rt.main.maximize_wait =
        window_geometry::MaximizeWait::after_create(&attrs, false, std::time::Instant::now());
    rt.main.window = None;
    rt.main.settle_maximize_wait();
    assert_eq!(rt.main.maximize_wait.deadline(), None);
}
