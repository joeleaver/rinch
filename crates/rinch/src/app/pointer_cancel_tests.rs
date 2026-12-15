use super::*;
use std::cell::Cell;

/// A `draggable` div carrying a live click handler, which is the shape that
/// makes the trap visible: `MouseDown` on a draggable arms a *pending* drag
/// rather than clicking, and it is `MouseUp` that later decides between
/// "the threshold was never crossed, so this was a click" and "this was a
/// drag". A cancel has to reach in between those two.
fn mount_draggable() -> (RinchApp, (f32, f32), Rc<Cell<usize>>) {
    let clicks: Rc<Cell<usize>> = Rc::new(Cell::new(0));
    let clicks_in = clicks.clone();
    let id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let row = scope.create_element("div");
        row.set_attribute("style", "width: 200px; height: 40px");
        row.set_attribute("draggable", "true");
        let rid = scope.register_handler({
            let clicks = clicks_in.clone();
            move || clicks.set(clicks.get() + 1)
        });
        row.set_attribute("data-rid", &rid.0.to_string());
        root.append_child(&row);
        id_in.set(Some(row.node_id().0));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let row_id = id.get().expect("node id captured at mount");
    let centre = {
        let d = app.doc.as_ref().unwrap().borrow();
        let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, row_id);
        (ax + ax_w / 2.0, ay + ay_h / 2.0)
    };
    (app, centre, clicks)
}

fn send(app: &mut RinchApp, event: PlatformEvent) -> Vec<AppAction> {
    app.handle_event(event, (800, 600), 1.0)
}

fn press(x: f32, y: f32) -> PlatformEvent {
    PlatformEvent::MouseDown {
        x,
        y,
        button: MouseButton::Left,
    }
}

fn release(x: f32, y: f32) -> PlatformEvent {
    PlatformEvent::MouseUp {
        x,
        y,
        button: MouseButton::Left,
    }
}

/// The whole point of the event, stated as the difference between two
/// otherwise identical gestures. Press and release is a click; press,
/// cancel, release is nothing at all.
///
/// This is the trap stage 3 walks into without it: once a moving finger
/// emits a real `MouseDown`/`MouseUp` pair, every flick through a list ends
/// in a click on whichever row it started on, because `MouseUp` is where
/// `handle_click` fires. The cancel is what takes the press off the table
/// while the finger is still moving.
#[test]
fn a_cancel_between_press_and_release_leaves_no_click_behind() {
    let (mut app, (x, y), clicks) = mount_draggable();

    // Control: the same two events, uninterrupted, are a click.
    send(&mut app, press(x, y));
    send(&mut app, release(x, y));
    assert_eq!(clicks.get(), 1, "precondition: press+release clicks");

    send(&mut app, press(x, y));
    assert!(
        app.pending_drag.is_some(),
        "precondition: a press on a draggable arms a pending drag"
    );

    send(&mut app, PlatformEvent::PointerCancel);
    assert!(
        app.pending_drag.is_none(),
        "the cancel drops the pending drag rather than deferring it"
    );
    assert!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .interaction
            .active_node
            .is_none(),
        ":active must not stick to an element that is no longer pressed"
    );

    send(&mut app, release(x, y));
    assert_eq!(
        clicks.get(),
        1,
        "the release after a cancel completes nothing"
    );
}

/// The gesture after a cancelled one is an ordinary gesture. A cancel is a
/// teardown, not a mode.
#[test]
fn a_press_after_a_cancelled_one_clicks_normally() {
    let (mut app, (x, y), clicks) = mount_draggable();

    send(&mut app, press(x, y));
    send(&mut app, PlatformEvent::PointerCancel);
    send(&mut app, release(x, y));
    assert_eq!(clicks.get(), 0);

    send(&mut app, press(x, y));
    send(&mut app, release(x, y));
    assert_eq!(clicks.get(), 1, "the next press is just a press");
}

/// Most gestures start over something that is not draggable and holds
/// nothing, and on Android every scroll now sends one of these. A cancel
/// with nothing in flight must therefore be free — no repaint asked for, no
/// state disturbed.
#[test]
fn a_cancel_with_nothing_in_flight_asks_for_no_repaint() {
    let (mut app, (x, y), clicks) = mount_draggable();

    let actions = send(&mut app, PlatformEvent::PointerCancel);
    assert!(
        actions.is_empty(),
        "nothing was released, so nothing needs redrawing, got {actions:?}"
    );

    send(&mut app, press(x, y));
    send(&mut app, release(x, y));
    assert_eq!(clicks.get(), 1, "and the document is untouched");
}
