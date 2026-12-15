//! The desktop horizontal scrollbar (#178): hit-tested, dragged, and — with
//! both bars up — the corner that belongs to neither.

use super::hit_testing::{SCROLLBAR_HIT_THICKNESS, find_scrollbar_hit};
use super::*;
use rinch_core::events::{ScrollCallback, ScrollEvent, register_scroll_handler};

struct Bars {
    app: RinchApp,
    id: u64,
    /// Absolute origin and size of the scroll container.
    rect: (f32, f32, f32, f32),
    fired: Rc<RefCell<Vec<ScrollEvent>>>,
}

/// A scroll container with `data-onscroll` wired to a recorder and a single
/// child sized by the caller, so one fixture covers "overflows sideways",
/// "overflows down" and "overflows both ways".
fn mount(container_style: &str, content_style: &str) -> Bars {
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
    let rect = {
        let d = app.doc.as_ref().unwrap().borrow();
        let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, container_id);
        (ax, ay, ax_w, ay_h)
    };
    Bars {
        app,
        id: container_id,
        rect,
        fired,
    }
}

fn press(app: &mut RinchApp, (x, y): (f32, f32)) {
    app.handle_event(
        PlatformEvent::MouseDown {
            x,
            y,
            button: rinch_platform::MouseButton::Left,
        },
        (800, 600),
        1.0,
    );
}

fn drag_to(app: &mut RinchApp, (x, y): (f32, f32)) {
    app.handle_event(PlatformEvent::MouseMove { x, y }, (800, 600), 1.0);
}

fn offsets(app: &RinchApp, id: u64) -> (f64, f64) {
    let d = app.doc.as_ref().unwrap().borrow();
    d.tree.get(id).unwrap().scroll_offset
}

const WIDE: &str = "width: 200px; height: 100px; overflow-x: auto";
const TALL: &str = "width: 200px; height: 100px; overflow-y: auto";
const BOTH: &str = "width: 200px; height: 100px; overflow: auto";

/// The gap: a container that overflows sideways had no bar to hit, so a
/// user with an ordinary mouse could not pan it at all.
#[test]
fn the_bottom_edge_of_a_horizontal_scroller_hits_its_scrollbar() {
    let Bars { app, id, rect, .. } = mount(WIDE, "width: 800px; height: 40px");
    let (x, y, w, h) = rect;
    let d = app.doc.as_ref().unwrap().borrow();

    let hit = find_scrollbar_hit(&d.tree, x + w / 2.0, y + h - 2.0)
        .expect("the bottom strip is the horizontal scrollbar");
    assert_eq!(hit.node_id, id);
    assert_eq!(hit.axis, ScrollAxis::Horizontal);
    assert_eq!(hit.track.content, 800.0, "content extent along the axis");
    assert_eq!(hit.track.visible, 200.0, "visible extent along the axis");

    // And nothing on the right-hand edge: this container does not scroll
    // vertically, so there is no vertical bar to grab.
    assert!(
        find_scrollbar_hit(&d.tree, x + w - 2.0, y + h / 2.0).is_none(),
        "no vertical bar on a horizontal-only scroller"
    );
}

/// The behaviour that already worked, pinned so the axis generalisation
/// cannot quietly drop it.
#[test]
fn the_right_edge_of_a_vertical_scroller_still_hits_its_scrollbar() {
    let Bars { app, id, rect, .. } = mount(TALL, "width: 40px; height: 800px");
    let (x, y, w, h) = rect;
    let d = app.doc.as_ref().unwrap().borrow();

    let hit = find_scrollbar_hit(&d.tree, x + w - 2.0, y + h / 2.0)
        .expect("the right strip is the vertical scrollbar");
    assert_eq!(hit.node_id, id);
    assert_eq!(hit.axis, ScrollAxis::Vertical);
    assert_eq!(hit.track.content, 800.0);
    assert_eq!(hit.track.visible, 100.0);
    assert!(
        find_scrollbar_hit(&d.tree, x + w / 2.0, y + h - 2.0).is_none(),
        "no horizontal bar on a vertical-only scroller"
    );
}

/// The corner. With both bars up their strips would overlap in a square at
/// the bottom-right and one would silently win every click there. Neither
/// claims it — which also matches the paint pass, where both tracks give up
/// the same square so no thumb that fits its track is drawn in it (#444,
/// `scrollbar_corner_444_tests`; a thumb never outgrows its track, #1141).
#[test]
fn the_corner_between_two_scrollbars_belongs_to_neither() {
    let Bars { app, rect, .. } = mount(BOTH, "width: 800px; height: 800px");
    let (x, y, w, h) = rect;
    let d = app.doc.as_ref().unwrap().borrow();
    let t = SCROLLBAR_HIT_THICKNESS;

    assert!(
        find_scrollbar_hit(&d.tree, x + w - 2.0, y + h - 2.0).is_none(),
        "the corner square hits no scrollbar"
    );

    // Both bars still exist — they have merely given up the corner. Just
    // clear of it, each strip answers for its own axis.
    let above_corner = find_scrollbar_hit(&d.tree, x + w - 2.0, y + h - t - 2.0)
        .expect("the vertical bar runs up to the corner");
    assert_eq!(above_corner.axis, ScrollAxis::Vertical);
    let left_of_corner = find_scrollbar_hit(&d.tree, x + w - t - 2.0, y + h - 2.0)
        .expect("the horizontal bar runs left of the corner");
    assert_eq!(left_of_corner.axis, ScrollAxis::Horizontal);
}

/// Press then drag the horizontal thumb: `scroll_offset.0` follows the
/// pointer's *x*, and `.1` is untouched.
#[test]
fn dragging_the_horizontal_thumb_scrolls_sideways() {
    let Bars {
        mut app,
        id,
        rect,
        fired,
    } = mount(WIDE, "width: 800px; height: 40px");
    let (x, y, w, h) = rect;

    // Press at the left end of the track: jump-to-click lands at 0.
    press(&mut app, (x + 2.0, y + h - 2.0));
    assert_eq!(offsets(&app, id), (0.0, 0.0));

    // Drag half the thumb's travel. The thumb here is 196 * 200/800 = 49
    // long on a 196px track, so it can travel 147 over 600px of scroll —
    // and the scroll a drag produces is `moved * max_scroll / thumb_travel`
    // (#400). No border, no padding, and the thumb is clear of the 20px
    // minimum, which is the one case where the old
    // `moved / track * content` happened to agree: both give 400.
    let moved = (w - 4.0) / 2.0;
    drag_to(&mut app, (x + 2.0 + moved, y + h - 2.0));

    let (left, top) = offsets(&app, id);
    assert!(left > 0.0, "the container scrolled right, got {left}");
    assert_eq!(top, 0.0, "the vertical offset is untouched");
    let thumb_travel = 196.0 - 196.0 * 200.0 / 800.0;
    assert_eq!(
        left,
        moved as f64 * (800.0 - 200.0) / thumb_travel,
        "the thumb follows the pointer"
    );

    // And the app was told, on the axis that moved (#177).
    let last = *fired.borrow().last().expect("onscroll fired");
    assert_eq!(last, ScrollEvent::new(0.0, left));
}

/// The vertical drag, unchanged by the generalisation.
#[test]
fn dragging_the_vertical_thumb_still_scrolls_down() {
    let Bars {
        mut app,
        id,
        rect,
        fired,
    } = mount(TALL, "width: 40px; height: 800px");
    let (x, y, w, h) = rect;

    press(&mut app, (x + w - 2.0, y + 2.0));
    assert_eq!(offsets(&app, id), (0.0, 0.0));

    let moved = (h - 4.0) / 2.0;
    drag_to(&mut app, (x + w - 2.0, y + 2.0 + moved));

    let (left, top) = offsets(&app, id);
    assert_eq!(left, 0.0, "the horizontal offset is untouched");
    // 100px of an 800px document is a 12px thumb, which paint draws at the
    // 20px minimum — so it travels 76 of the 96px track, not 84. This used
    // to read `(moved / 96) * 800` = 400, which moved the thumb 43.4px for
    // a 48px drag; the thumb lagged the pointer (#400).
    let thumb_travel = 96.0 - 20.0;
    // Floored to the device pixel grid (scale 1 here), #1543.
    assert_eq!(top, (moved as f64 * (800.0 - 100.0) / thumb_travel).floor());
    assert_eq!(
        *fired.borrow().last().expect("onscroll fired"),
        ScrollEvent::new(top, 0.0)
    );
}

/// Jump-to-click at the far end of the track scrolls all the way. Pins
/// `ScrollbarTrack::scroll_for_click` against the same track paint draws
/// on: the press used to measure the track across the container's content
/// box, so on a padded or bordered container the end of the track was not
/// where the end of the thumb's travel was (#400).
#[test]
fn pressing_the_far_end_of_the_track_scrolls_to_the_end() {
    let Bars {
        mut app, id, rect, ..
    } = mount(TALL, "width: 40px; height: 800px");
    let (x, y, w, h) = rect;

    // The track runs from `margin` to `height - margin` in the container's
    // own space, so its far end is `h - 2`.
    press(&mut app, (x + w - 2.0, y + h - 2.0));
    assert_eq!(
        offsets(&app, id),
        (0.0, 800.0 - 100.0),
        "the end of the track is the end of the content"
    );
}

/// Jump-to-click in the *middle* of the track pins the mapping's slope,
/// not just its endpoints. The far-end pin above and the press-at-start
/// assertions in the drag tests both saturate the clamp, so a
/// `scroll_for_click` whose denominator is wrong — `thumb_travel` instead
/// of `track_len`, say — still lands them on 0 and `max_scroll` and
/// survives; review mutation-testing found exactly that mutant alive.
/// Halfway down a 96px track is halfway through 700px of scroll, and only
/// the correct denominator says so ((50-2)/76 * 700 ≈ 442 for the mutant).
#[test]
fn pressing_the_middle_of_the_track_scrolls_proportionally() {
    let Bars {
        mut app, id, rect, ..
    } = mount(TALL, "width: 40px; height: 800px");
    let (x, y, w, _h) = rect;

    // pos = 50 on a track running [2, 98): ratio (50-2)/96 = 0.5 exactly.
    press(&mut app, (x + w - 2.0, y + 50.0));
    assert_eq!(
        offsets(&app, id),
        (0.0, (50.0 - 2.0) / 96.0 * 700.0),
        "halfway along the track is halfway through the scroll range"
    );
}

/// A thumb that moves must dirty where it *was* as well as where it now is,
/// or the software renderer's dirty-region caching leaves the old thumb
/// painted — #173's failure mode. It does, because the thumb lives inside
/// the container's own layout rect and every scroll marks that whole rect
/// paint-dirty; this pins the property rather than the mechanism.
#[test]
fn a_moving_horizontal_thumb_dirties_its_old_rect_as_well_as_its_new_one() {
    let Bars {
        mut app, id, rect, ..
    } = mount(WIDE, "width: 800px; height: 40px");
    let (x, y, w, h) = rect;

    press(&mut app, (x + 2.0, y + h - 2.0));
    // Clear the frame's dirty bookkeeping, then move the thumb.
    app.resolve_and_repaint(800.0, 600.0);
    {
        let mut d = app.doc.as_ref().unwrap().borrow_mut();
        d.tree.damage.paint_dirty_nodes.clear();
    }
    drag_to(&mut app, (x + 2.0 + (w - 4.0) / 2.0, y + h - 2.0));

    let d = app.doc.as_ref().unwrap().borrow();
    assert!(
        d.tree.damage.paint_dirty_nodes.contains(&id),
        "the scroll container is paint-dirty after the thumb moved"
    );
    let region =
        rinch_dom::paint::compute_dirty_region(&d.tree, 1.0, 800.0, 600.0).expect("a dirty region");
    // The thumb travels along the bottom edge inside the container's box,
    // so the whole strip — old position at the left end, new position mid
    // track — is inside the region.
    assert!(
        region.x0 <= x as f64 && region.x1 >= (x + w) as f64,
        "the region spans the whole track, not just the new thumb: {region:?}"
    );
    assert!(
        region.y0 <= (y + h - 8.0) as f64 && region.y1 >= (y + h) as f64,
        "and covers the bottom edge the thumb sits on: {region:?}"
    );
}
