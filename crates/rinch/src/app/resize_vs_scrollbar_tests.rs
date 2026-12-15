//! A borderless window's resize inset does not swallow the scrollbar
//! thumb (#399, #420).
//!
//! The press target is read out of the **rasterised frame** — where the
//! grey thumb pixels actually are — rather than derived, because the whole
//! complaint is that the thing you can see is not the thing you can press.

use super::scrollbar_drag_pixel_tests::{thumb_centre, thumb_span};
use super::*;
use rinch_core::element::WindowProps;

const SIZE: (u32, u32) = (800, 600);

/// The `BorderlessWindow` shape that reproduces the bug: a resizable
/// borderless window at the shell's default 8px inset, whose whole client
/// area is one scroll container flush with every edge. The thumb is then
/// painted in `[792, 798)` and the East resize zone is `x > 792`.
fn app() -> RinchApp {
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "position: relative; width: 800px; height: 600px; background: white",
        );
        let container = scope.create_element("div");
        container.set_attribute(
            "style",
            "position: absolute; left: 0; top: 0; width: 800px; height: 600px; \
                 overflow-y: auto; background: white",
        );
        let content = scope.create_element("div");
        content.set_attribute("style", "width: 100%; height: 2000px; background: white");
        container.append_child(&content);
        root.append_child(&container);
        root
    });
    app.set_window_props(WindowProps {
        borderless: true,
        resizable: true,
        resize_inset: Some(8.0),
        ..Default::default()
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    app
}

fn press(app: &mut RinchApp, x: f32, y: f32) -> Vec<AppAction> {
    app.handle_event(
        PlatformEvent::MouseDown {
            x,
            y,
            button: rinch_platform::MouseButton::Left,
        },
        SIZE,
        1.0,
    )
}

fn resize_direction(actions: &[AppAction]) -> Option<rinch_platform::ResizeDirection> {
    actions.iter().find_map(|a| match a {
        AppAction::DragResizeWindow(d) => Some(*d),
        _ => None,
    })
}

fn hover_cursor(app: &mut RinchApp, x: f32, y: f32) -> Option<rinch_platform::CursorStyle> {
    app.handle_event(PlatformEvent::MouseMove { x, y }, SIZE, 1.0)
        .iter()
        .find_map(|a| match a {
            AppAction::SetCursor(c) => Some(*c),
            _ => None,
        })
}

/// The whole of #399/#420: a press dead-centre of the painted thumb.
#[test]
fn a_press_on_the_painted_thumb_scrolls_instead_of_resizing() {
    let mut app = app();
    let y = thumb_centre(&mut app, 800.0) as f32;
    // The thumb is painted inside the East resize zone — that is the
    // premise, so state it rather than assume it.
    let x = 795.0;
    assert_eq!(
        super::hit_testing::detect_resize_edge(x, y, 800.0, 600.0, 8.0),
        Some(rinch_platform::ResizeDirection::East),
        "the press must be inside the resize zone, or this test proves nothing"
    );

    let actions = press(&mut app, x, y);
    assert_eq!(
        resize_direction(&actions),
        None,
        "a press on the visible thumb must not resize the window"
    );
    assert!(
        app.scrollbar_drag.is_some(),
        "and it must arm the scrollbar drag instead"
    );
}

/// The cursor is the same decision at a different call site, so it gets its
/// own assertion rather than riding on the press's.
#[test]
fn hovering_the_painted_thumb_does_not_show_a_resize_cursor() {
    let mut app = app();
    let y = thumb_centre(&mut app, 800.0) as f32;
    assert_ne!(
        hover_cursor(&mut app, 795.0, y),
        Some(rinch_platform::CursorStyle::EResize),
        "the pointer over a thumb is not over a resize handle"
    );
}

/// The other half of "what you can see, you can grab": the edge is still a
/// resize handle everywhere the thumb is not.
#[test]
fn a_press_on_the_empty_track_below_the_thumb_still_resizes() {
    let mut app = app();
    let (_, thumb_bottom) = thumb_span(&mut app, 800.0);
    // Clear of the thumb and clear of the bottom corner zone.
    let y = (thumb_bottom + 40.0) as f32;
    assert!(y < 600.0 - 8.0, "still on the edge, not in the corner");

    assert_eq!(
        resize_direction(&press(&mut app, 795.0, y)),
        Some(rinch_platform::ResizeDirection::East),
        "the empty part of the edge is still a resize handle"
    );
    assert_eq!(
        hover_cursor(&mut app, 795.0, y),
        Some(rinch_platform::CursorStyle::EResize),
        "and still shows the resize cursor"
    );
}

/// A corner never yields, so a diagonal resize stays reachable however tall
/// the thumb grows. At scroll 0 the thumb starts 2px down, so the top-right
/// corner square is thumb.
#[test]
fn the_top_right_corner_resizes_even_where_the_thumb_is_painted() {
    let mut app = app();
    let (thumb_top, _) = thumb_span(&mut app, 800.0);
    assert!(
        thumb_top < 8.0,
        "the thumb must reach into the corner square for this to bite, top {thumb_top}"
    );
    assert_eq!(
        resize_direction(&press(&mut app, 795.0, 4.0)),
        Some(rinch_platform::ResizeDirection::NorthEast),
        "the corner is the resize's, thumb or no thumb"
    );
}

/// A window with no scroll container at its edge is untouched: the whole
/// inset is still a resize handle.
#[test]
fn an_edge_with_no_scrollbar_on_it_is_unaffected() {
    let mut app = app();
    // The left edge has no bar on it at all.
    assert_eq!(
        resize_direction(&press(&mut app, 4.0, 300.0)),
        Some(rinch_platform::ResizeDirection::West)
    );
}

/// Every pin above presses at scroll 0, where `thumb_start(scroll)` and
/// `thumb_start(0)` coincide — so a `pointer_on_scrollbar_thumb` that
/// ignores the scroll offset (the thumb always tested at its scroll-0
/// position) passes all of them; review mutation-testing found exactly
/// that mutant alive. In any *scrolled* window it is the original bug
/// back again: the mid-track thumb you can see resizes the window, and
/// the empty track where the thumb sat at scroll 0 steals the resize
/// press for the bar. This presses a scrolled window on both spots.
#[test]
fn a_scrolled_thumb_wins_where_it_is_painted_not_where_scroll_zero_put_it() {
    let mut app = app();
    // Scroll halfway down: 2000px of content in a 600px window leaves
    // max_scroll = 1400, so the painted thumb moves well clear of the
    // span it held at scroll 0.
    app.handle_event(
        PlatformEvent::MouseWheel {
            x: 400.0,
            y: 300.0,
            delta_x: 0.0,
            delta_y: -700.0,
        },
        SIZE,
        1.0,
    );
    let (thumb_top, thumb_bottom) = thumb_span(&mut app, 800.0);
    // The probe for the vacated track, and the premises that make it
    // probative: inside the span the thumb held at scroll 0 (which ran
    // [margin, margin + thumb_len)), above the thumb as painted now, and
    // clear of the window's top-right *resize* corner (`resize_inset` 8px
    // square) — this window has one bar, so no scrollbar corner applies.
    let old_y = 100.0_f32;
    let thumb_len = thumb_bottom - thumb_top;
    assert!(
        f64::from(old_y) < 2.0 + thumb_len && f64::from(old_y) < thumb_top,
        "the probe must be where the thumb was and no longer is \
             (scroll-0 span [2, {:.1}), painted top {thumb_top})",
        2.0 + thumb_len,
    );

    // The vacated track is empty edge: it resizes, and arms no drag. This
    // press returns before any scroll state changes, so the span read
    // above stays valid for the second half.
    let actions = press(&mut app, 795.0, old_y);
    assert_eq!(
        resize_direction(&actions),
        Some(rinch_platform::ResizeDirection::East),
        "the track the thumb has scrolled away from is a resize handle"
    );
    assert!(
        app.scrollbar_drag.is_none(),
        "and no scrollbar drag is armed there"
    );

    // The thumb where it is *painted* — mid-track — goes to the scrollbar.
    let y = ((thumb_top + thumb_bottom) / 2.0) as f32;
    assert_eq!(
        super::hit_testing::detect_resize_edge(795.0, y, 800.0, 600.0, 8.0),
        Some(rinch_platform::ResizeDirection::East),
        "the press must be inside the resize zone, or this test proves nothing"
    );
    let actions = press(&mut app, 795.0, y);
    assert_eq!(
        resize_direction(&actions),
        None,
        "a press on the visible mid-track thumb must not resize the window"
    );
    assert!(
        app.scrollbar_drag.is_some(),
        "and it must arm the scrollbar drag instead"
    );
}

/// #483: once a thumb drag is armed, every subsequent move belongs to it
/// until release — including a move that overshoots the track end, where
/// the thumb has saturated at `max_scroll` but the pointer keeps going.
/// Before the fix the resize-cursor branch ran first and swallowed that
/// move: the cursor flipped to a resize arrow and the scroll stayed
/// behind where the pointer actually was.
#[test]
fn a_drag_past_the_track_end_tracks_instead_of_showing_a_resize_cursor() {
    let mut app = app();
    let y = thumb_centre(&mut app, 800.0) as f32;
    let x = 795.0;
    press(&mut app, x, y);
    assert!(
        app.scrollbar_drag.is_some(),
        "precondition: the press must arm the scrollbar drag"
    );
    let node_id = app.scrollbar_drag.as_ref().unwrap().node_id;

    // Far past the thumb's own extent — the content has 1400px of scroll
    // range and the thumb is short, so this move overshoots it by a wide
    // margin — but still inside the plain East edge, short of the
    // bottom-right corner square (`y > 592` there) so the two
    // reproductions stay distinct.
    let overshoot_y = 585.0;
    assert_eq!(
        super::hit_testing::detect_resize_edge(x, overshoot_y, 800.0, 600.0, 8.0),
        Some(rinch_platform::ResizeDirection::East),
        "the probe must be inside the resize zone, or this test proves nothing"
    );

    let cursor = hover_cursor(&mut app, x, overshoot_y);
    assert_ne!(
        cursor,
        Some(rinch_platform::CursorStyle::EResize),
        "a live scrollbar drag must not be preempted by the resize cursor"
    );
    assert!(
        app.scrollbar_drag.is_some(),
        "the drag must still be armed after the overshoot move"
    );

    let max_scroll = 2000.0 - 600.0;
    let d = app.doc.as_ref().unwrap().borrow();
    assert_eq!(
        d.tree.get(node_id).unwrap().scroll_offset.1,
        max_scroll,
        "the scroll must clamp to max_scroll on overshoot, not drop the move"
    );
}

/// #483's other reproduction: the corner square never yields to the
/// thumb by design (#439), so it is exactly where the resize-cursor
/// branch used to win over an armed drag.
#[test]
fn a_drag_into_the_corner_square_tracks_instead_of_resizing() {
    let mut app = app();
    let y = thumb_centre(&mut app, 800.0) as f32;
    let x = 795.0;
    press(&mut app, x, y);
    assert!(
        app.scrollbar_drag.is_some(),
        "precondition: the press must arm the scrollbar drag"
    );
    let node_id = app.scrollbar_drag.as_ref().unwrap().node_id;

    let corner = (795.0, 599.0);
    assert_eq!(
        super::hit_testing::detect_resize_edge(corner.0, corner.1, 800.0, 600.0, 8.0),
        Some(rinch_platform::ResizeDirection::SouthEast),
        "the probe must be inside the resize corner, or this test proves nothing"
    );

    let cursor = hover_cursor(&mut app, corner.0, corner.1);
    assert_ne!(
        cursor,
        Some(rinch_platform::CursorStyle::SeResize),
        "a live scrollbar drag must not show a resize cursor even in the corner square"
    );
    assert!(
        app.scrollbar_drag.is_some(),
        "the drag must still be armed after the move into the corner"
    );

    let max_scroll = 2000.0 - 600.0;
    let d = app.doc.as_ref().unwrap().borrow();
    assert_eq!(
        d.tree.get(node_id).unwrap().scroll_offset.1,
        max_scroll,
        "the move into the corner must still reach the drag and clamp the scroll"
    );
}
