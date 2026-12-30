//! Layer-shell gestures and surfaces on the main window (#1523, #2413).

use super::*;
use rinch_core::element::WindowProps;

fn component(scope: &mut RenderScope) -> NodeHandle {
    scope.create_element("div")
}

/// The runtime's half of a layer drag (#1523), with no window: each
/// pointer position is followed against where the compositor has the
/// surface, which only `layer_moved` changes. The compositor here holds
/// `lag` margin commits before it processes the oldest and reports it.
fn drag(lag: usize) -> (f64, f64) {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    let start = (80.0, 60.0);
    let grab = (16.0, 22.0);
    let mut layer = LayerState::new(Some(start));
    layer.gesture = Some(Gesture::start(
        GestureKind::Move,
        1,
        grab,
        start,
        (84.0, 84.0),
    ));
    runtime.main.layer = Some(layer);
    let mut origin = start;
    let mut commits = std::collections::VecDeque::new();
    let mut pointer = (start.0 + grab.0, start.1 + grab.1);
    for _ in 0..60 {
        pointer = (pointer.0 + 10.0, pointer.1 + 6.0);
        let before = runtime.main.layer.unwrap().position;
        let resize = runtime
            .main
            .follow_layer_gesture((pointer.0 - origin.0, pointer.1 - origin.1));
        assert_eq!(resize, Some(None), "a move asks for no size");
        let after = runtime.main.layer.unwrap().position;
        if after != before {
            commits.push_back(after.unwrap());
        }
        while commits.len() > lag {
            origin = commits.pop_front().unwrap();
            runtime.main.layer_moved((origin.0 as i32, origin.1 as i32));
        }
    }
    while let Some(o) = commits.pop_front() {
        origin = o;
        runtime.main.layer_moved((o.0 as i32, o.1 as i32));
    }
    assert_eq!(runtime.main.layer.unwrap().position, Some(origin));
    origin
}

#[test]
fn a_layer_drag_lands_under_the_pointer_at_every_lag() {
    for lag in [0, 1, 4, 60] {
        assert_eq!(drag(lag), (680.0, 420.0), "lag {lag}");
    }
}

#[test]
fn no_gesture_follows_nothing() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    assert_eq!(
        runtime.main.follow_layer_gesture((5.0, 5.0)),
        None,
        "no layer"
    );
    runtime.main.layer = Some(LayerState::new(Some((10.0, 10.0))));
    assert_eq!(
        runtime.main.follow_layer_gesture((5.0, 5.0)),
        None,
        "no gesture"
    );
    assert_eq!(runtime.main.layer.unwrap().position, Some((10.0, 10.0)));
}

#[test]
fn a_layer_resize_asks_for_its_size() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    let mut layer = LayerState::new(Some((100.0, 100.0)));
    layer.gesture = Some(Gesture::start(
        GestureKind::Resize(rinch_platform::ResizeDirection::East),
        1,
        (84.0, 40.0),
        (100.0, 100.0),
        (84.0, 84.0),
    ));
    runtime.main.layer = Some(layer);
    assert_eq!(
        runtime.main.follow_layer_gesture((94.0, 40.0)),
        Some(Some((94.0, 84.0)))
    );
}

fn bar_props() -> WindowProps {
    use rinch_core::element::{LayerAnchor, LayerAxes, LayerExclusiveZone, LayerSurface};
    WindowProps {
        height: 32,
        wayland_layer: Some(LayerSurface {
            anchor: LayerAnchor::BOTTOM | LayerAnchor::LEFT | LayerAnchor::RIGHT,
            exclusive_zone: LayerExclusiveZone::Reserve(32),
            compositor_size: LayerAxes::WIDTH,
            ..Default::default()
        }),
        // The shorthand would give a top-left overlay; the surface wins.
        non_activating: true,
        x: Some(40),
        y: Some(50),
        ..Default::default()
    }
}

/// An app's own layer surface (#2413) is placed by its anchors and
/// margins: no move or resize gesture starts on it, and a position set
/// on it re-anchors nothing. The request is taken (`true`), so it does
/// not fall through to the compositor's move either.
#[test]
fn an_app_placed_layer_surface_takes_no_gesture_and_no_position() {
    let mut runtime = RinchRuntime::new("t", 800, 32, component, &[]);
    runtime.main.app.window_props = Some(bar_props());
    runtime
        .main
        .take_surface_kind(WindowSurfaceKind::LayerShell, true);
    assert_eq!(runtime.main.layer, Some(LayerState::app_placed()));
    assert!(runtime.main.start_layer_gesture(GestureKind::Move));
    assert!(
        runtime
            .main
            .start_layer_gesture(GestureKind::Resize(rinch_platform::ResizeDirection::West))
    );
    assert_eq!(runtime.main.layer.unwrap().gesture, None);
    runtime.main.place_layer((300.0, 200.0));
    assert_eq!(runtime.main.layer.unwrap().position, None);
    assert_eq!(
        runtime.main.saved_geometry.position, None,
        "x/y are not its margins"
    );
}

/// An overlay keeps its gestures and its position, as before #2413.
#[test]
fn an_overlay_layer_surface_keeps_its_position() {
    let mut runtime = RinchRuntime::new("t", 800, 32, component, &[]);
    runtime.main.app.window_props = Some(WindowProps {
        wayland_layer: None,
        ..bar_props()
    });
    runtime
        .main
        .take_surface_kind(WindowSurfaceKind::LayerShell, true);
    let layer = runtime.main.layer.unwrap();
    assert!(!layer.app_placed);
    assert_eq!(layer.position, Some((40.0, 50.0)));
}

/// GNOME (no layer shell): the window asked for a layer surface and got
/// an ordinary toplevel. The decision is the layer role, its check warns,
/// and the toplevel keeps no layer state, so moves and resizes go to the
/// compositor as for any window.
#[test]
fn without_layer_shell_an_explicit_surface_is_an_ordinary_toplevel() {
    use super::overlay_window::{AfterCreate, WindowSteps, after_create_actions};
    let props = bar_props();
    let steps = WindowSteps::plan(&props, false, Backend::Wayland);
    assert!(steps.wayland_layer);
    assert!(!steps.wayland_unsupported);
    assert!(after_create_actions(steps, false).contains(&AfterCreate::CheckLayerShell));
    let mut runtime = RinchRuntime::new("t", 800, 32, component, &[]);
    runtime.main.app.window_props = Some(props);
    runtime
        .main
        .take_surface_kind(WindowSurfaceKind::Toplevel, true);
    assert_eq!(runtime.main.layer, None);
    assert!(!runtime.main.start_layer_gesture(GestureKind::Move));
}

#[test]
fn only_a_transparent_window_gets_a_blending_gpu_surface() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    assert!(!runtime.main.gpu_surface_transparent());
    runtime.main.app.window_props = Some(WindowProps {
        transparent: true,
        ..Default::default()
    });
    assert!(runtime.main.gpu_surface_transparent());
}
