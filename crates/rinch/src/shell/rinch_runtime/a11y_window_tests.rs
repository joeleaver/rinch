//! The bridge as each window's shell half drives it (#3677): the window's
//! focus seeded when the bridge is made, its screen bounds sent then and on
//! every `Moved`/`SurfaceResized`, and an action on a second window's node
//! rendered in that window.

use std::sync::{Arc, Mutex};

use accesskit::{Action, ActionRequest, NodeId, Rect, TreeId};
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::element::WindowProps;
use rinch_core::reactive::Signal;
use rinch_macros::rsx;
use winit::dpi::PhysicalPosition;
use winit::window::WindowType;

use super::fake_os_window::{FakeOsWindow, FakePlace};
use super::layer_drain_2829_tests::NoOsLoop;
use super::*;
use crate::a11y::{WindowA11y, WindowBounds};

fn page(__scope: &mut RenderScope) -> NodeHandle {
    rsx! { div { "Page" } }
}

/// A runtime whose main window has an OS window at `place`, 800x600 px.
fn runtime_at(place: FakePlace) -> (RinchRuntime, Arc<Mutex<FakePlace>>) {
    let mut rt = RinchRuntime::new("t", 800, 600, page, &[]);
    rt.main.app.mount_component(800.0, 600.0);
    rt.main.app.resolve_and_repaint(800.0, 600.0);
    let os = FakeOsWindow::new(1.0, (800, 600));
    *os.place.lock().unwrap() = place;
    let shared = Arc::clone(&os.place);
    rt.main.window = Some(WinitWindow::new(Box::new(os)));
    (rt, shared)
}

/// A decorated X11-like window: its frame at (100, 50), 820x640, the
/// surface 10 px in and under a 30 px title bar.
fn decorated() -> FakePlace {
    FakePlace {
        outer: Some((100, 50)),
        outer_size: (820, 640),
        surface: (10, 30),
        window_type: WindowType::Window,
        resized: None,
    }
}

fn bounds(outer: (f64, f64, f64, f64), inner: (f64, f64, f64, f64)) -> WindowBounds {
    WindowBounds {
        outer: Rect::new(outer.0, outer.1, outer.2, outer.3),
        inner: Rect::new(inner.0, inner.1, inner.2, inner.3),
    }
}

fn record(rt: &RinchRuntime) -> (Option<bool>, Vec<WindowBounds>) {
    let (focused, sent) = rt.main.a11y.as_ref().expect("a bridge").adapter_record();
    (focused, sent.to_vec())
}

#[test]
fn the_bridge_is_seeded_with_the_windows_focus_when_it_is_made() {
    for focused in [false, true] {
        let (mut rt, _) = runtime_at(decorated());
        rt.main.app.window_focused = focused;
        assert!(rt.main.a11y.is_none());
        rt.main.sync_a11y();
        assert_eq!(record(&rt).0, Some(focused), "seeded from the app's record");
    }
}

#[test]
fn the_bridge_is_sent_the_windows_screen_bounds_when_made_and_when_it_moves() {
    let (mut rt, place) = runtime_at(decorated());
    rt.main.sync_a11y();
    let first = bounds((100.0, 50.0, 920.0, 690.0), (110.0, 80.0, 910.0, 680.0));
    assert_eq!(
        record(&rt).1,
        [first],
        "the frame, and the surface inside it"
    );

    // The window manager moves it: `Moved` carries the frame's new corner.
    place.lock().unwrap().outer = Some((300, 200));
    rt.window_event_for(
        WindowRole::Main,
        &NoOsLoop,
        WindowEvent::Moved(PhysicalPosition::new(300, 200)),
    );
    let moved = bounds((300.0, 200.0, 1120.0, 840.0), (310.0, 230.0, 1110.0, 830.0));
    assert_eq!(record(&rt).1, [first, moved]);

    // A turn with neither sends nothing: the bounds cost nothing per frame.
    rt.main.sync_a11y();
    assert_eq!(record(&rt).1.len(), 2);
}

#[test]
fn a_resize_sends_the_new_size() {
    let (mut rt, place) = runtime_at(decorated());
    rt.main.sync_a11y();
    {
        let mut place = place.lock().unwrap();
        place.outer_size = (1020, 790);
        place.resized = Some((1000, 750));
    }
    rt.window_event_for(
        WindowRole::Main,
        &NoOsLoop,
        WindowEvent::SurfaceResized(winit::dpi::PhysicalSize::new(1000, 750)),
    );
    let sent = record(&rt).1;
    assert_eq!(
        sent.last(),
        Some(&bounds(
            (100.0, 50.0, 1120.0, 840.0),
            (110.0, 80.0, 1110.0, 830.0)
        )),
        "{sent:?}"
    );
}

/// Wayland reports no position for a toplevel, and a popup's is relative to
/// its parent: neither is a screen position, so the origin sent is zero
/// (screen coordinates equal window coordinates) and only the sizes are
/// real, as `accesskit_winit` sends them.
#[test]
fn a_zero_origin_is_sent_where_the_screen_position_is_unknown() {
    let wayland = FakePlace {
        outer: None,
        ..decorated()
    };
    let popup = FakePlace {
        window_type: WindowType::Popup,
        ..decorated()
    };
    let unplaced = bounds((0.0, 0.0, 820.0, 640.0), (0.0, 0.0, 800.0, 600.0));
    for place in [wayland, popup] {
        let (mut rt, _) = runtime_at(place);
        rt.main.sync_a11y();
        rt.window_event_for(
            WindowRole::Main,
            &NoOsLoop,
            WindowEvent::Moved(PhysicalPosition::new(100, 50)),
        );
        assert_eq!(record(&rt).1, [unplaced, unplaced], "{place:?}");
    }
}

// --- An action in a second window.

thread_local! {
    static BUTTON: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static CLICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A button that changes the text beside it.
fn second(__scope: &mut RenderScope) -> NodeHandle {
    let count = Signal::new(0);
    let button = rsx! {
        button {
            onclick: move || {
                CLICKS.with(|c| c.set(c.get() + 1));
                count.update(|n| *n += 1);
            },
            "More"
        }
    };
    BUTTON.with(|b| b.set(button.node_id().0));
    let root = rsx! { div { p { {|| format!("Clicked {}", count.get())} } } };
    root.append_child(&button);
    root
}

/// What `open_pending_window` does, mounted without an OS window and laid
/// out for its first frame.
fn open_second(rt: &mut RinchRuntime) -> u64 {
    let props = WindowProps {
        width: 400,
        height: 300,
        ..WindowProps::default()
    };
    let handle = rinch_core::reactive::unowned(|| crate::open_window(props, second));
    let id = handle.id();
    let pending = crate::window_handle::take_pending(id).expect("waiting to be made");
    let mut window = RinchRuntime::new_other_window(pending, &rt.fonts);
    crate::window_handle::mounting(id, || window.mount_before_window(1.0));
    crate::window_handle::note_mounted(id, window.app.doc_key());
    window.app.resolve_and_repaint(400.0, 300.0);
    rt.others.push(window);
    id
}

#[test]
fn an_action_in_a_second_window_renders_that_window() {
    let mut rt = RinchRuntime::new("t", 800, 600, page, &[]);
    rt.main.app.mount_component(800.0, 600.0);
    rt.main.app.resolve_and_repaint(800.0, 600.0);
    let id = open_second(&mut rt);
    let other = WindowRole::Other(id);
    let a11y = WindowA11y::attached_for_tests(id, &rt.w(other).app);
    rt.w(other).a11y = Some(a11y);
    assert!(!rt.w(other).app.has_pending_layout());

    let button = BUTTON.with(|b| b.get());
    let click = ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: NodeId(button + 1),
        data: None,
    };
    rt.apply_a11y_action(other, click, &NoOsLoop);
    assert_eq!(CLICKS.with(|c| c.get()), 1, "the click reached the button");
    assert!(
        !rt.w(other).app.has_pending_layout(),
        "the click's change was laid out in the window it was for"
    );
}
