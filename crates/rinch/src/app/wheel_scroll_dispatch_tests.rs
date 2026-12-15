use super::*;
use rinch_core::events::{ScrollCallback, ScrollEvent, register_scroll_handler};

/// A mounted scroll container and everything a test needs to poke it: its
/// node id, a point inside it, and every `scrollTop` its `onscroll` handler
/// has been handed.
struct Scroller {
    app: RinchApp,
    id: u64,
    centre: (f32, f32),
    fired: Rc<RefCell<Vec<ScrollEvent>>>,
}

/// A scroll container with `data-onscroll` wired to a recorder, sized by the
/// caller so one fixture covers "scrolls sideways", "scrolls down" and
/// "scrolls both ways".
fn mount_scroller(container_style: &str, content_style: &str) -> Scroller {
    let fired: Rc<RefCell<Vec<ScrollEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let fired_in = fired.clone();
    let handler_id = register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
        fired_in.borrow_mut().push(ev);
    }));
    let container_style = container_style.to_string();
    let content_style = content_style.to_string();
    let id: Rc<RefCell<Option<u64>>> = Rc::new(RefCell::new(None));
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let container = scope.create_element("div");
        container.set_attribute("style", &container_style);
        container.set_attribute("data-onscroll", &handler_id.0.to_string());
        let content = scope.create_element("div");
        content.set_attribute("style", &content_style);
        container.append_child(&content);
        *id_in.borrow_mut() = Some(container.node_id().0);
        container
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let container_id = id.borrow().expect("node id captured at mount");
    let centre = {
        let d = app.doc.as_ref().unwrap().borrow();
        let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, container_id);
        (ax + ax_w / 2.0, ay + ay_h / 2.0)
    };
    Scroller {
        app,
        id: container_id,
        centre,
        fired,
    }
}

/// Wheel deltas are the *content's* movement, so a negative delta_x scrolls
/// right — the same sign convention the touch recogniser emits with.
///
/// `pub(super)` so `overlay_scroll_lock_tests` drives its wheel through the
/// same two lines rather than a second copy that could drift in its sign
/// convention or its viewport.
pub(super) fn wheel(app: &mut RinchApp, (x, y): (f32, f32), delta_x: f64, delta_y: f64) {
    app.handle_event(
        PlatformEvent::MouseWheel {
            x,
            y,
            delta_x,
            delta_y,
        },
        (800, 600),
        1.0,
    );
}

/// `(scroll_left, scroll_top)` of one container. See [`wheel`] for why this
/// is `pub(super)`.
pub(super) fn offsets(app: &RinchApp, id: u64) -> (f64, f64) {
    let d = app.doc.as_ref().unwrap().borrow();
    d.tree.get(id).unwrap().scroll_offset
}

/// The gap this fixes: a container scrolled sideways moved its content and
/// told nobody, while the identical vertical gesture fired `onscroll`. On a
/// phone that is half of every scroll going unreported.
#[test]
fn a_horizontal_scroll_dispatches_its_onscroll_handler() {
    let Scroller {
        mut app,
        id,
        centre,
        fired,
    } = mount_scroller(
        "width: 100px; height: 50px; overflow-x: auto",
        "width: 500px; height: 20px",
    );

    wheel(&mut app, centre, -30.0, 0.0);

    assert_eq!(offsets(&app, id).0, 30.0, "precondition: the strip moved");
    assert_eq!(
        fired.borrow().len(),
        1,
        "the handler fires for the axis that moved"
    );
    // #177: the payload carries the axis that actually moved. Before
    // `ScrollEvent` this was a bare `scroll_top` and a horizontal-only
    // scroller fired an event that said nothing — the listener learned that
    // *something* happened and had to go back to the DOM to find out what.
    assert_eq!(
        fired.borrow()[0],
        ScrollEvent::new(0.0, 30.0),
        "scroll_left is the news; scroll_top is unchanged because this \
             container only scrolls sideways"
    );
}

/// A scroll that moves nothing — already hard against the edge — is not a
/// scroll, and must not fire. The vertical half has always worked this way.
#[test]
fn a_horizontal_scroll_that_moves_nothing_does_not_dispatch() {
    let Scroller {
        mut app,
        id,
        centre,
        fired,
    } = mount_scroller(
        "width: 100px; height: 50px; overflow-x: auto",
        "width: 500px; height: 20px",
    );

    wheel(&mut app, centre, 30.0, 0.0);

    assert_eq!(offsets(&app, id).0, 0.0, "already at the left edge");
    assert!(fired.borrow().is_empty());
}

/// The behaviour that already worked, asserted so the rewrite of the
/// dispatch bookkeeping cannot quietly drop it.
#[test]
fn a_vertical_scroll_still_dispatches_with_its_new_top() {
    let Scroller {
        mut app,
        id,
        centre,
        fired,
    } = mount_scroller(
        "width: 100px; height: 50px; overflow-y: auto",
        "width: 20px; height: 500px",
    );

    wheel(&mut app, centre, 0.0, -40.0);

    assert_eq!(offsets(&app, id).1, 40.0);
    // The number `virtual_list` keys off, in the field it now reads.
    assert_eq!(*fired.borrow(), vec![ScrollEvent::new(40.0, 0.0)]);
    assert_eq!(fired.borrow()[0].scroll_top, 40.0);
}

/// A diagonal flick moves one container on both axes. `onscroll` means "this
/// element scrolled", not "this element scrolled vertically", so it fires
/// once — twice would make a handler that counts, or that starts an
/// animation, do it double on the diagonal frames of every flick.
#[test]
fn a_diagonal_scroll_of_one_container_dispatches_once() {
    let Scroller {
        mut app,
        id,
        centre,
        fired,
    } = mount_scroller(
        "width: 100px; height: 50px; overflow: auto",
        "width: 500px; height: 500px",
    );

    wheel(&mut app, centre, -30.0, -40.0);

    assert_eq!(
        offsets(&app, id),
        (30.0, 40.0),
        "precondition: both axes moved"
    );
    assert_eq!(
        *fired.borrow(),
        vec![ScrollEvent::new(40.0, 30.0)],
        "one event, carrying BOTH new offsets — the payload is read back \
             after both axes have been applied, so neither is stale"
    );
}

/// A diagonal wheel over a sideways strip inside a vertically scrolling
/// page goes to one container, the nearest that can move toward it: the
/// strip, which takes the sideways part and drops the rest — measured in
/// Chrome and Firefox (Playwright builds), a `(30, 40)` wheel over such a
/// strip moves it `(30, 0)` and the page not at all. Until the review of
/// #2084 the two axes went to two containers here, each with its event.
#[test]
fn a_diagonal_scroll_over_two_containers_goes_to_the_nearer_one() {
    let outer_fired: Rc<RefCell<Vec<ScrollEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let inner_fired: Rc<RefCell<Vec<ScrollEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let outer_in = outer_fired.clone();
    let inner_in = inner_fired.clone();
    let outer_handler = register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
        outer_in.borrow_mut().push(ev);
    }));
    let inner_handler = register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
        inner_in.borrow_mut().push(ev);
    }));
    let ids: Rc<RefCell<Option<(u64, u64)>>> = Rc::new(RefCell::new(None));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let page = scope.create_element("div");
        page.set_attribute("style", "width: 300px; height: 100px; overflow-y: auto");
        page.set_attribute("data-onscroll", &outer_handler.0.to_string());
        let strip = scope.create_element("div");
        strip.set_attribute("style", "width: 100px; height: 400px; overflow-x: auto");
        strip.set_attribute("data-onscroll", &inner_handler.0.to_string());
        let wide = scope.create_element("div");
        wide.set_attribute("style", "width: 500px; height: 400px");
        strip.append_child(&wide);
        page.append_child(&strip);
        *ids_in.borrow_mut() = Some((page.node_id().0, strip.node_id().0));
        page
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (page_id, strip_id) = ids.borrow().expect("node ids captured at mount");
    // A point inside both boxes. Not the strip's centre: the strip is 400
    // tall inside a 100-tall page, so its middle is clipped away and the
    // wheel would land on the page instead.
    let point = {
        let d = app.doc.as_ref().unwrap().borrow();
        let (ax, ay, _, _) = painted_element_box(&d.tree, strip_id);
        (ax + 50.0, ay + 25.0)
    };

    wheel(&mut app, point, -30.0, -40.0);

    assert_eq!(offsets(&app, strip_id).0, 30.0, "the strip took the wheel");
    assert_eq!(offsets(&app, page_id).1, 0.0, "the page did not move");
    assert_eq!(*outer_fired.borrow(), vec![], "the page did not scroll");
    assert_eq!(
        *inner_fired.borrow(),
        vec![ScrollEvent::new(0.0, 30.0)],
        "the strip scrolled sideways, and reports its own offsets"
    );

    // A vertical wheel, which the strip cannot follow, scrolls the page.
    wheel(&mut app, point, 0.0, -40.0);
    assert_eq!(offsets(&app, page_id).1, 40.0);
    assert_eq!(*outer_fired.borrow(), vec![ScrollEvent::new(40.0, 0.0)]);
}

/// `virtual_list` is the in-tree consumer that *keys off* the payload: it
/// mounts the row range covering `scroll_top`. The `ScrollEvent` change
/// moved that number out of the callback's only argument and into a field,
/// so this drives the whole wire — wheel, dispatch, `ev.scroll_top`, window
/// recompute — rather than asserting on the payload alone.
#[test]
fn virtual_list_still_windows_off_the_vertical_offset() {
    let list_id: Rc<RefCell<Option<u64>>> = Rc::new(RefCell::new(None));
    let list_in = list_id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let outer = scope.create_element("div");
        outer.set_attribute("style", "width: 200px; height: 100px");
        let list = rinch_core::virtual_list(
            scope,
            20.0,
            || (0..1000).collect::<Vec<i32>>(),
            |i: &i32| *i,
            0,
            |i: i32, scope: &mut RenderScope| {
                let row = scope.create_element("div");
                row.set_attribute("style", "height: 20px");
                row.set_attribute("data-row", &i.to_string());
                row
            },
        );
        *list_in.borrow_mut() = Some(list.node_id().0);
        outer.append_child(&list);
        outer
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let list = list_id.borrow().expect("list captured at mount");
    // The window div is the container's second child (spacer first).
    let win = {
        let d = app.doc.as_ref().unwrap().borrow();
        let kids = &d.tree.get(list).unwrap().children;
        assert_eq!(
            &d.tree.get(kids[1]).unwrap().attributes()["class"],
            "rinch-vlist__window"
        );
        kids[1]
    };

    let first_row = |app: &RinchApp| -> i32 {
        let d = app.doc.as_ref().unwrap().borrow();
        let kids = &d.tree.get(win).unwrap().children;
        assert!(!kids.is_empty(), "the window renders rows");
        d.tree.get(kids[0]).unwrap().attributes()["data-row"]
            .parse()
            .unwrap()
    };
    assert_eq!(first_row(&app), 0, "precondition: windowed at the top");

    let centre = {
        let d = app.doc.as_ref().unwrap().borrow();
        let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, list);
        (ax + ax_w / 2.0, ay + ay_h / 2.0)
    };
    wheel(&mut app, centre, 0.0, -400.0);

    assert_eq!(offsets(&app, list).1, 400.0, "the list scrolled down");
    assert_eq!(
        first_row(&app),
        20,
        "the window re-mounted from row 400/20 — `scroll_top` reached the \
             list unchanged"
    );
}
