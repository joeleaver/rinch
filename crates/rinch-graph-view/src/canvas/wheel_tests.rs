//! The canvas's wheel on an unmounted view: the canvas origin falls back to
//! (0, 0), so the pointer is in canvas pixels.

use super::*;
use rinch_core::ModifierState;
use rinch_graph_core::{AnyConnection, GraphState, Point};

type View = GraphView<&'static str, (), ()>;

fn view() -> View {
    GraphView::new(GraphState::new(), AnyConnection)
}

/// A wheel over a canvas with no element to ask (an unmounted view), at
/// once.
fn canvas_wheel(v: &View, w: &WheelEvent) -> bool {
    WheelGesture::new(None).wheel(v, w, Instant::now())
}

/// #2842: with no test clock set, the gesture clock is rinch's, which the
/// test harness's virtual clock drives: it moves by exactly what the
/// harness advances, and not with the wall clock.
#[test]
fn the_gesture_clock_follows_the_virtual_clock_2842() {
    use rinch_core::timer::virtual_time;
    struct Uninstall;
    impl Drop for Uninstall {
        fn drop(&mut self) {
            virtual_time::uninstall();
        }
    }
    virtual_time::install();
    let _clock = Uninstall;
    let t0 = wheel_now();
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!(wheel_now() - t0, Duration::ZERO, "the wall clock moved it");
    virtual_time::advance_to(WHEEL_GESTURE_GAP);
    assert_eq!(wheel_now() - t0, WHEEL_GESTURE_GAP);
}

fn mods(ctrl: bool, meta: bool, shift: bool) -> ModifierState {
    ModifierState {
        ctrl,
        meta,
        shift,
        ..ModifierState::default()
    }
}

#[test]
fn a_plain_wheel_pans_and_is_consumed() {
    let v = view();
    assert!(canvas_wheel(&v, &WheelEvent::new(10.0, 40.0, 50.0, 50.0)));
    let vp = untracked(|| v.viewport());
    assert_eq!((vp.x, vp.y, vp.zoom), (-10.0, -40.0, 1.0));
}

#[test]
fn shift_turns_a_vertical_wheel_sideways_where_the_platform_does() {
    // Linux and Windows.
    rinch_core::events::set_shift_wheel_turns_sideways(true);
    let v = view();
    let w = WheelEvent::new(0.0, 40.0, 0.0, 0.0).with_modifiers(mods(false, false, true));
    canvas_wheel(&v, &w);
    let vp = untracked(|| v.viewport());
    assert_eq!((vp.x, vp.y), (-40.0, 0.0));

    // macOS: the system turns a Shift mouse wheel itself; a trackpad with
    // Shift held stays vertical.
    rinch_core::events::set_shift_wheel_turns_sideways(false);
    let v = view();
    canvas_wheel(&v, &w);
    let vp = untracked(|| v.viewport());
    assert_eq!((vp.x, vp.y), (0.0, -40.0));
    rinch_core::events::set_shift_wheel_turns_sideways(!cfg!(target_os = "macos"));
}

#[test]
fn ctrl_or_cmd_wheel_and_pinch_zoom_around_the_pointer() {
    for (ctrl, meta) in [(true, false), (false, true)] {
        let v = view();
        let anchor = Point::new(120.0, 80.0);
        let before = untracked(|| v.viewport()).to_graph(anchor);
        // Wheel turned away from the user (negative delta_y): zoom in.
        let w =
            WheelEvent::new(0.0, -50.0, anchor.x, anchor.y).with_modifiers(mods(ctrl, meta, false));
        assert!(canvas_wheel(&v, &w));
        let vp = untracked(|| v.viewport());
        assert!(
            (vp.zoom - w.zoom_factor()).abs() < 1e-5 && vp.zoom > 1.0,
            "{}",
            vp.zoom
        );
        // The viewport is pixel-aligned, so the anchor holds to half a
        // screen pixel.
        let after = vp.to_graph(anchor);
        let tol = 0.5 / vp.zoom;
        assert!(
            (after.x - before.x).abs() <= tol && (after.y - before.y).abs() <= tol,
            "the point under the pointer stays put: {before:?} -> {after:?}"
        );
    }
}
