//! Scroll snapping under a wheel (#3630, `docs/design/scroll-snap.md` §3,
//! "Gestures"), against Chrome 159's numbers on the shared fixture
//! (`scroll_snap_fixture`). A line wheel's notch goes to the position it
//! chooses; a pixel wheel settles once its gesture has ended.

use super::scroll_snap_fixture::*;
use rinch_core::dom::{DomContent, DomScroll};
use rinch_platform::{ScrollGesturePhase as Phase, ScrollGestureSource as Source};

/// One notch at a time, each glide run to its end.
fn notches(f: &mut Fixture, n: usize) -> Vec<f64> {
    let mut seen = vec![f.top()];
    for _ in 0..n {
        f.lines(1.0);
        seen.push(f.settle());
    }
    seen
}

#[test]
fn mandatory_notches_step_through_the_positions_and_the_tall_block() {
    // Chrome: 0, 100, 250, 330, 374, 418, 630, 750 (its notch inside the tall
    // block is 44 px; rinch's is `WHEEL_LINE_PX`, every decision the same).
    let mut f = mandatory();
    assert_eq!(
        notches(&mut f, 7),
        [0.0, 100.0, 250.0, 330.0, 370.0, 410.0, 630.0, 750.0]
    );
}

#[test]
fn proximity_notches_snap_only_within_reach() {
    // Chrome: 0, 100, 140, 180, 250, 330, 374, 418, 458.
    let mut f = mount("scroll-snap-type: y proximity", "");
    assert_eq!(
        notches(&mut f, 8),
        [0.0, 100.0, 140.0, 180.0, 250.0, 330.0, 370.0, 410.0, 450.0]
    );
}

#[test]
fn a_notch_glides_and_a_layout_mid_glide_does_not_cut_it_short() {
    let mut f = mandatory();
    f.lines(1.0);
    f.frames(5);
    let mid = f.top();
    assert!(mid > 0.0 && mid < 100.0, "mid-glide at {mid}");
    // A layout while it glides (a block below grows): the container is busy,
    // so the re-snap leaves it to the glide.
    let last = by_id(&f.app, "i6");
    f.app.doc.as_ref().unwrap().borrow_mut().set_attribute(
        rinch_core::dom::NodeId(last),
        "style",
        "height: 140px",
    );
    f.app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    assert_eq!(f.top(), mid, "the re-snap moved a busy container");
    assert_eq!(f.settle(), 100.0);
}

#[test]
fn quick_notches_move_on_from_where_the_glide_is_headed() {
    let mut f = mandatory();
    f.lines(1.0);
    f.frames(3);
    f.lines(1.0);
    f.frames(3);
    f.lines(1.0);
    assert_eq!(f.settle(), 330.0);
}

#[test]
fn a_three_line_notch_is_one_choice() {
    // A Windows detent, `LineDelta(0, 3.0)`: the position nearest 120 px
    // ahead, 100, not three positions on.
    let mut f = mandatory();
    f.lines(3.0);
    assert_eq!(f.settle(), 100.0);
}

#[test]
fn fractional_lines_add_up_to_one_notch() {
    // A high-resolution wheel's detent in eighths: nothing moves until a
    // whole line is counted, then one notch.
    let mut f = mandatory();
    for _ in 0..7 {
        f.lines(0.125);
        f.frames(2);
    }
    assert_eq!(f.top(), 0.0, "seven eighths moved it");
    f.lines(0.125);
    assert_eq!(f.settle(), 100.0);
    // The count starts again after a turn of direction.
    f.lines(0.5);
    f.lines(-0.75);
    f.frames(2);
    assert_eq!(f.top(), 100.0);
    f.lines(-0.25);
    assert_eq!(f.settle(), 0.0);
}

#[test]
fn with_smooth_scrolling_off_a_notch_lands_at_once() {
    let mut f = mandatory();
    f.app.set_smooth_wheel_scroll(false);
    f.lines(1.0);
    assert_eq!(f.top(), 100.0);
    f.lines(1.0);
    assert_eq!(f.top(), 250.0);
}

#[test]
fn a_pixel_wheel_settles_after_a_pause() {
    let mut f = mandatory();
    f.pixels(70.0);
    assert_eq!(f.top(), 70.0, "a pixel wheel moves at once");
    // Still mid-gesture 140 ms later.
    f.frames(14);
    assert_eq!(f.top(), 70.0, "settled before the gesture's pause was over");
    // Then the End choice from 70: 100.
    assert_eq!(f.settle(), 100.0);
    // A pixel scroll of 300 passes an area and lands nearest where it ends.
    f.set_top(0.0);
    f.pixels(300.0);
    assert_eq!(f.settle(), 330.0);
}

#[test]
fn a_pixel_wheel_keeps_moving_while_events_come() {
    let mut f = mandatory();
    for _ in 0..10 {
        f.pixels(7.0);
        f.frames(1);
    }
    assert_eq!(f.top(), 70.0, "a settle cut into the gesture");
    assert_eq!(f.settle(), 100.0);
}

#[test]
fn a_finger_gesture_settles_after_the_lift_and_its_coast() {
    let mut f = mandatory();
    f.gesture(Source::Finger, Phase::Started);
    f.gesture(Source::Finger, Phase::Moved);
    f.pixels(70.0);
    // Resting fingers send nothing, and are not snapped under (until their
    // end is taken as lost, at 500 ms: `scroll_snap_gesture_end_tests`).
    f.frames(45);
    assert_eq!(f.top(), 70.0, "snapped under resting fingers");
    f.gesture(Source::Finger, Phase::Ended);
    f.pixels(0.0);
    // A coast starts within the grace: the settle waits for its end.
    f.frames(5);
    f.gesture(Source::Momentum, Phase::Started);
    f.pixels(0.0);
    f.gesture(Source::Momentum, Phase::Moved);
    f.pixels(50.0);
    f.frames(30);
    assert_eq!(f.top(), 120.0, "snapped before the coast ended");
    f.gesture(Source::Momentum, Phase::Ended);
    f.pixels(0.0);
    assert_eq!(f.settle(), 100.0);
}

#[test]
fn a_finger_lift_with_no_coast_settles_after_the_grace() {
    let mut f = mandatory();
    f.gesture(Source::Finger, Phase::Started);
    f.pixels(0.0);
    f.gesture(Source::Finger, Phase::Moved);
    f.pixels(180.0);
    f.gesture(Source::Finger, Phase::Ended);
    f.pixels(0.0);
    f.frames(9);
    assert_eq!(f.top(), 180.0, "settled inside the momentum grace");
    assert_eq!(f.settle(), 250.0);
}

#[test]
fn fingers_touching_stop_a_settle_and_a_press_ends_a_lost_lift() {
    let mut f = mandatory();
    f.pixels(70.0);
    // Due at 150 ms; 70 ms into the settle's 200 ms glide.
    f.frames(22);
    let gliding = f.top();
    assert!(gliding > 70.0 && gliding < 100.0, "settling at {gliding}");
    f.gesture(Source::Finger, Phase::Started);
    f.pixels(0.0);
    f.frames(30);
    assert_eq!(f.top(), gliding, "the settle went on under the fingers");
    // The finger's end is lost; a press makes up for it.
    f.click_inside();
    assert_eq!(f.settle(), 100.0);
}

#[test]
fn a_container_that_does_not_snap_is_untouched() {
    let mut f = mount("", "");
    f.pixels(70.0);
    f.frames(40);
    assert_eq!(f.top(), 70.0);
    assert!(f.app.snap_gestures.is_idle());
}

#[test]
fn a_scroll_lock_taken_over_a_settle_still_settles_and_goes_idle() {
    for lock_after in [0, 17] {
        let mut f = mandatory();
        f.pixels(70.0);
        f.frames(lock_after);
        let overlay = by_id(&f.app, "overlay");
        f.app
            .doc
            .as_ref()
            .unwrap()
            .borrow_mut()
            .set_scroll_locked(true, rinch_core::dom::NodeId(overlay));
        // `settle` fails if the wait never ends (a glide dropped and started
        // again every frame).
        assert_eq!(f.settle(), 100.0, "locked after {lock_after} frames");
        assert!(f.app.snap_deadline().is_none());
    }
}
