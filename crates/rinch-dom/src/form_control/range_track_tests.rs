//! A range input's track against what Chrome 159 sets for a press (#3730).

use super::{RANGE_THUMB_SIZE, RangeTrack};
use crate::RinchDocument;
use crate::form_control::step::StepRange;
use rinch_core::dom::DomTree;

/// The track and numbers of the `<input id=i>` in `html`, laid out.
fn track_of(html: &str) -> (RangeTrack, StepRange) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(800.0, 600.0);
    let i = doc.query_selector("#i").expect("#i").0;
    let node = doc.tree.get(i).expect("live");
    (
        RangeTrack::of(&doc.tree, node),
        StepRange::of(node).expect("a range"),
    )
}

#[test]
fn a_press_sets_the_value_under_the_thumbs_centre() {
    let (track, range) =
        track_of("<input id=i type=range min=0 max=100 style='width:200px;height:16px;margin:0'>");
    assert_eq!((track.left, track.width), (0.0, 200.0));
    // Chrome: 50px in → 23, 100 → 50, 150 → 77, 190 → 99, 192 on → 100,
    // anything before the first 8px → 0.
    for (x, v) in [
        (0.0, 0.0),
        (8.0, 0.0),
        (12.0, 2.0),
        (50.0, 23.0),
        (100.0, 50.0),
        (150.0, 77.0),
        (190.0, 99.0),
        (192.0, 100.0),
        (199.0, 100.0),
        (400.0, 100.0),
        (-40.0, 0.0),
    ] {
        assert_eq!(track.value_at(&range, x), v, "x = {x}");
    }
}

#[test]
fn the_track_is_the_content_box_and_values_land_on_the_step() {
    // Chrome: a 200px content box behind 5px of border and 20px of padding;
    // 40px into the border box sets 4, 100 sets 36, 150 sets 64.
    let (track, range) = track_of(
        "<input id=i type=range min=0 max=100 style='width:200px;padding:0 20px;\
         border:5px solid;margin:0;box-sizing:content-box'>",
    );
    assert_eq!((track.left, track.width), (25.0, 200.0));
    for (x, v) in [
        (20.0, 0.0),
        (33.0, 0.0),
        (40.0, 4.0),
        (100.0, 36.0),
        (150.0, 64.0),
    ] {
        assert_eq!(track.value_at(&range, x), v, "x = {x}");
    }
    // Chrome, `min=0 max=10 step=3`: 60px in sets 3, 100 sets 6, the far
    // end 9 (10 is off the step).
    let (track, range) =
        track_of("<input id=i type=range min=0 max=10 step=3 style='width:200px;margin:0'>");
    for (x, v) in [
        (20.0, 0.0),
        (60.0, 3.0),
        (70.0, 3.0),
        (100.0, 6.0),
        (199.0, 9.0),
    ] {
        assert_eq!(track.value_at(&range, x), v, "x = {x}");
    }
}

#[test]
fn a_right_to_left_track_runs_from_the_right() {
    // Chrome: 50px in from the left of a `dir=rtl` range sets 77.
    let (track, range) =
        track_of("<input id=i type=range dir=rtl style='width:200px;height:16px;margin:0'>");
    assert!(track.rtl);
    assert_eq!(track.value_at(&range, 50.0), 77.0);
    assert!(track.thumb_contains(&range, 100.0, 0.0, 8.0));
    assert!(!track.thumb_contains(&range, 100.0, 190.0, 8.0));
}

#[test]
fn the_thumb_is_a_square_on_the_middle_line() {
    // Chrome, a 40px-tall range at 50: the thumb covers x 92..108 and
    // y 12..28; a press inside it moves nothing.
    let (track, range) =
        track_of("<input id=i type=range min=0 max=100 style='width:200px;height:40px;margin:0'>");
    for (x, y, on) in [
        (92.0, 20.0, true),
        (107.0, 20.0, true),
        (108.0, 20.0, false),
        (91.0, 20.0, false),
        (100.0, 12.0, true),
        (100.0, 27.0, true),
        (100.0, 11.0, false),
        (100.0, 28.0, false),
    ] {
        assert_eq!(track.thumb_contains(&range, 50.0, x, y), on, "({x}, {y})");
    }
    assert_eq!(RANGE_THUMB_SIZE, 16.0);
}

#[test]
fn an_input_narrower_than_its_thumb_has_no_travel() {
    // Chrome, a 10px range at 50: any press is on the thumb, and a move
    // sets the minimum.
    let (track, range) =
        track_of("<input id=i type=range min=0 max=100 style='width:10px;height:16px;margin:0'>");
    for x in [1.0, 5.0, 9.0] {
        assert!(track.thumb_contains(&range, 50.0, x, 8.0), "x = {x}");
        assert_eq!(track.value_at(&range, x + 3.0), 0.0);
    }
}
