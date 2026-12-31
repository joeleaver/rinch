use super::*;
use std::cell::Cell;

/// #145: a pure window resize must refresh bounds signals. `resize_layout`
/// drains the dirty set, so the subsequent paint never reaches
/// `resolve_and_repaint` — the resize path has to refresh the signals
/// itself or a full-size element keeps reporting pre-resize geometry.
#[test]
fn resize_layout_refreshes_bounds_signals() {
    use rinch_core::reactive::{ElementBounds, Signal};

    let captured: Rc<Cell<Option<Signal<ElementBounds>>>> = Rc::new(Cell::new(None));
    let captured_in = captured.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 100%; height: 100%");
        captured_in.set(Some(root.bounds_signal()));
        root
    });
    app.mount_component(800.0, 600.0);
    let bounds = captured.get().expect("bounds signal captured at mount");

    // Pure resize, no other interaction: the signal must report the new
    // viewport size.
    app.resize_layout(400, 300);
    let b = bounds.get();
    assert_eq!(
        (b.width, b.height),
        (400.0, 300.0),
        "bounds signal must track the resized viewport, got {b:?}"
    );

    // And again — a second resize keeps tracking.
    app.resize_layout(640, 480);
    let b = bounds.get();
    assert_eq!((b.width, b.height), (640.0, 480.0));
}

/// #4021: the mount publishes every measure, whichever a component asked for:
/// with no `bounds_signal` beside it, a scroll size kept the zero it was made
/// with until something else changed.
#[test]
fn the_mount_publishes_a_scroll_size_with_no_bounds_signal() {
    let captured = Rc::new(Cell::new(None));
    let captured_in = captured.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 200px; height: 100px; overflow: auto");
        let content = scope.create_element("div");
        content.set_attribute("style", "height: 500px");
        root.append_child(&content);
        captured_in.set(Some(root.scroll_size_signal()));
        root
    });
    app.mount_component(800.0, 600.0);
    let size = captured.get().expect("captured at mount");
    assert_eq!(size.get(), (200.0, 500.0));
}

/// #1781: asking for the same node's bounds signal again from one owner
/// hands back the same signal, which the layout still refreshes; another
/// owner's call gets its own.
#[test]
fn repeated_bounds_signal_calls_share_one_signal() {
    use rinch_core::reactive::{ElementBounds, Scope, Signal};

    type Three = (
        Signal<ElementBounds>,
        Signal<ElementBounds>,
        Signal<ElementBounds>,
    );
    let captured: Rc<Cell<Option<Three>>> = Rc::new(Cell::new(None));
    let captured_in = captured.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 100%; height: 100%");
        let a = root.bounds_signal();
        let b = root.bounds_signal();
        let other = Scope::new();
        let c = other.run(|| root.bounds_signal());
        std::mem::forget(other);
        captured_in.set(Some((a, b, c)));
        root
    });
    app.mount_component(800.0, 600.0);
    let (a, b, c) = captured.get().expect("captured at mount");
    assert_eq!(a.identity(), b.identity(), "one owner, one signal");
    assert_ne!(a.identity(), c.identity(), "another owner gets its own");
    app.resize_layout(420, 310);
    assert_eq!((a.get().width, a.get().height), (420.0, 310.0));
    assert_eq!((c.get().width, c.get().height), (420.0, 310.0));
}

/// #144: a layout-time scroll clamp must fire the container's
/// `data-onscroll` handler — exactly once, with the clamped offset —
/// through the deferred queue drained after layout.
#[test]
fn layout_scroll_clamp_fires_onscroll_handler() {
    use rinch_core::events::{ScrollCallback, ScrollEvent, register_scroll_handler};

    let fired: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
    let fired_in = fired.clone();
    let handler_id = register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
        let top = ev.scroll_top;
        fired_in.borrow_mut().push(top);
    }));

    let nodes: Rc<RefCell<Option<(NodeHandle, NodeHandle)>>> = Rc::new(RefCell::new(None));
    let nodes_in = nodes.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let container = scope.create_element("div");
        container.set_attribute("style", "height: 100px; overflow-y: auto");
        container.set_attribute("data-onscroll", &handler_id.0.to_string());
        let content = scope.create_element("div");
        content.set_attribute("style", "height: 500px");
        container.append_child(&content);
        *nodes_in.borrow_mut() = Some((container.clone(), content));
        container
    });
    app.mount_component(800.0, 600.0);
    let (container, content) = nodes.borrow().clone().expect("nodes captured at mount");

    // Scroll to max (500 content - 100 visible = 400): the write's own
    // event fires once, and a valid offset adds no clamp event.
    if let Some(doc) = &app.doc {
        doc.borrow_mut().set_scroll_top(container.node_id(), 400.0);
    }
    app.resolve_and_repaint(800.0, 600.0);
    assert_eq!(
        *fired.borrow(),
        vec![400.0],
        "the write's event, and no clamp event while the offset is valid"
    );

    // Shrink the content: layout clamps 400 → 150 and must notify once.
    content.set_attribute("style", "height: 250px");
    app.resolve_and_repaint(800.0, 600.0);
    assert_eq!(*fired.borrow(), vec![400.0, 150.0]);

    // Settled — a further frame must not re-fire.
    app.resolve_and_repaint(800.0, 600.0);
    assert_eq!(
        fired.borrow().len(),
        2,
        "clamp event must fire exactly once"
    );
}
