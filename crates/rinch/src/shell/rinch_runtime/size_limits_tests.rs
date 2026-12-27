//! A window's size limits in the shell (#3296): the attributes it is made
//! with, the size it is shown at after a hide, a layer surface's resize
//! gesture, `set_current_window_size`, and a limit changed while it is open,
//! at the app's zoom. Driven without a compositor, with a fake OS window.

use super::super::fake_os_window::{FakeOsWindow, with_fake};
use super::*;
use crate::shell::event_host::test_host::over_host_window;
use rinch_core::element::WindowProps;
use winit::dpi::{LogicalSize, Size};

/// The zoom is the thread's: put it back for the next test this thread runs.
struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        crate::zoom::set_zoom(1.0);
    }
}

fn component(scope: &mut RenderScope) -> NodeHandle {
    scope.create_element("div")
}

fn runtime(props: WindowProps) -> RinchRuntime {
    let mut rt = build_runtime(component, &props, None, &[]);
    rt.main.app.set_device_pixel_ratio(1.0);
    rt
}

fn limited(min: (f32, f32), max: Option<(f32, f32)>) -> WindowProps {
    WindowProps {
        min_size: Some(min),
        max_size: max,
        ..Default::default()
    }
}

fn logical(width: f64, height: f64) -> Option<Size> {
    Some(Size::Logical(LogicalSize::new(width, height)))
}

/// Give `rt`'s main window a fake OS window at display scale `os` with a
/// surface of `size` physical px.
fn with_os_window(rt: &mut RinchRuntime, os: f64, size: (u32, u32)) {
    rt.main.window = Some(FakeOsWindow::new(os, size).into_window());
}

/// What `rt`'s fake OS window was asked: `f` reads it.
fn fake<R: Send + 'static>(
    rt: &RinchRuntime,
    f: impl FnOnce(&FakeOsWindow) -> R + Send + 'static,
) -> R {
    with_fake(rt.main.window.as_ref().expect("a window").raw(), f)
}

fn attributes(rt: &mut RinchRuntime, first: bool) -> WindowAttributes {
    let steps = rt.main.main_window_steps(Backend::X11, first);
    rt.main
        .main_window_attributes(steps, Backend::X11, first, first)
}

/// The issue's window: a 1180 x 1060 minimum at zoom 0.9 is made with a
/// 1062 x 954 minimum of the display's logical px, and its 800 x 600 is
/// raised to it.
#[test]
fn the_window_is_made_with_its_limits_at_the_zoom() {
    let _reset = Reset;
    crate::zoom::set_zoom(0.9);
    let mut rt = runtime(limited((1180.0, 1060.0), Some((2000.0, 1500.0))));
    let attrs = attributes(&mut rt, true);
    assert_eq!(attrs.min_surface_size, logical(1062.0, 954.0));
    assert_eq!(attrs.max_surface_size, logical(1800.0, 1350.0));
    assert_eq!(attrs.surface_size, logical(1062.0, 954.0));
    // Without limits: none set, the props' size.
    let mut plain = runtime(WindowProps::default());
    let attrs = attributes(&mut plain, true);
    assert_eq!(attrs.min_surface_size, None);
    assert_eq!(attrs.max_surface_size, None);
    assert_eq!(attrs.surface_size, logical(800.0, 600.0));
}

/// A window hidden at a size its limits no longer allow (they changed while
/// it was hidden) comes back inside them, and is prepared at that size.
#[test]
fn a_hidden_window_comes_back_inside_its_limits() {
    let mut rt = runtime(limited((640.0, 480.0), Some((1000.0, 700.0))));
    rt.main.saved_geometry.size = logical(300.0, 900.0);
    let attrs = attributes(&mut rt, false);
    assert_eq!(attrs.surface_size, logical(640.0, 700.0));
    assert_eq!(rt.main.hidden_size(1.0), (640, 700));
}

/// `set_current_window_size` asks the window for a size inside its limits;
/// hidden, that is the size it keeps for its show.
#[test]
fn a_size_asked_for_is_kept_inside_the_limits() {
    let _reset = Reset;
    crate::zoom::set_zoom(1.5);
    let mut rt = runtime(limited((400.0, 300.0), Some((800.0, 600.0))));
    // Hidden: kept, in the display's logical px (the limits times 1.5).
    assert_eq!(rt.main.ask_window_size(100.0, 5000.0), None);
    assert_eq!(rt.main.saved_geometry.size, logical(600.0, 900.0));
    // Live: asked of winit.
    with_os_window(&mut rt, 2.0, (1600, 1200));
    assert_eq!(rt.main.ask_window_size(5000.0, 700.0), None);
    assert_eq!(
        fake(&rt, |w| w.requested.lock().unwrap().clone()),
        vec![Size::Logical(LogicalSize::new(1200.0, 700.0))]
    );
}

/// A limit changed while the window is open reaches winit at the zoom now,
/// and a window outside it is asked for the nearest size inside; cleared,
/// winit's limit is cleared too. A zoom change gives the same window a
/// larger minimum of the display.
#[test]
fn a_live_window_takes_its_limits_and_is_resized_into_them() {
    let _reset = Reset;
    let mut rt = runtime(WindowProps::default());
    // 800 x 600 logical at the display's 2x.
    with_os_window(&mut rt, 2.0, (1600, 1200));
    assert_eq!(
        rt.main.apply_size_limits(),
        None,
        "no limits: nothing to ask"
    );
    SizeLimit::Min.store(
        rt.main.app.window_props.as_mut().unwrap(),
        Some((1000.0, 500.0)),
    );
    assert_eq!(rt.main.apply_size_limits(), Some((1000.0, 600.0)));
    crate::zoom::set_zoom(1.5);
    assert_eq!(rt.main.apply_size_limits(), Some((1500.0, 750.0)));
    SizeLimit::Min.store(rt.main.app.window_props.as_mut().unwrap(), None);
    SizeLimit::Max.store(
        rt.main.app.window_props.as_mut().unwrap(),
        Some((400.0, 1000.0)),
    );
    assert_eq!(rt.main.apply_size_limits(), Some((600.0, 600.0)));
    let (min_sizes, max_sizes) = fake(&rt, |w| {
        let sizes = (w.min_sizes.lock().unwrap(), w.max_sizes.lock().unwrap());
        (sizes.0.clone(), sizes.1.clone())
    });
    assert_eq!(
        min_sizes,
        vec![None, logical(1000.0, 500.0), logical(1500.0, 750.0), None]
    );
    assert_eq!(max_sizes, vec![None, None, None, logical(600.0, 1500.0)]);
}

/// A window that is not resizable keeps winit's hold on its size (its size
/// as both minimum and maximum): the window manager is never given the
/// limits, while rinch still makes and resizes it inside them.
#[test]
fn a_window_that_is_not_resizable_keeps_winits_hold_on_its_size() {
    let _reset = Reset;
    let mut props = limited((1000.0, 500.0), None);
    props.resizable = false;
    let mut rt = runtime(props);
    let attrs = attributes(&mut rt, true);
    assert_eq!(attrs.min_surface_size, None);
    assert_eq!(attrs.max_surface_size, None);
    assert_eq!(attrs.surface_size, logical(1000.0, 600.0));
    with_os_window(&mut rt, 1.0, (800, 600));
    assert_eq!(rt.main.apply_size_limits(), Some((1000.0, 600.0)));
    let (min_sizes, max_sizes) = fake(&rt, |w| {
        let sizes = (w.min_sizes.lock().unwrap(), w.max_sizes.lock().unwrap());
        (sizes.0.clone(), sizes.1.clone())
    });
    assert!(min_sizes.is_empty());
    assert!(max_sizes.is_empty());
}

/// rinch's own resize path: a layer surface's resize edge (a borderless
/// overlay's `resize_inset`) stops at the window's limits, at the zoom.
#[test]
fn a_layer_surfaces_resize_gesture_stops_at_the_limits() {
    let _reset = Reset;
    crate::zoom::set_zoom(1.5);
    let mut rt = runtime(limited((100.0, 100.0), Some((300.0, 200.0))));
    // 300 x 300 logical at 1x, its top-left at (100, 100).
    with_os_window(&mut rt, 1.0, (300, 300));
    rt.main.layer = Some(LayerState::new(Some((100.0, 100.0))));
    rt.main
        .pressed_pointers
        .note(0, Some(MouseButton::Left), true);
    // Grabbed at the bottom-right corner: CSS (200, 200), display (300, 300).
    rt.main.app.cursor_pos = Some((200.0, 200.0));
    assert!(rt.main.start_layer_gesture(GestureKind::Resize(
        rinch_platform::ResizeDirection::SouthEast
    )));
    // Dragged far out: the maximum, 450 x 300 of the display.
    assert_eq!(
        rt.main.follow_layer_gesture((2000.0, 2000.0)),
        Some(Some((450.0, 300.0)))
    );
    // Dragged far in: the minimum, 150 x 150.
    assert_eq!(
        rt.main.follow_layer_gesture((-2000.0, -2000.0)),
        Some(Some((150.0, 150.0)))
    );
}

over_host_window! {
    a_size_asked_for_is_kept_inside_the_limits,
    a_live_window_takes_its_limits_and_is_resized_into_them,
    a_window_that_is_not_resizable_keeps_winits_hold_on_its_size,
    a_layer_surfaces_resize_gesture_stops_at_the_limits,
}
