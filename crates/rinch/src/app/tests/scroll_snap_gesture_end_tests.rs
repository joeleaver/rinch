//! Scroll snapping's gesture ends (#3658, `docs/design/scroll-snap.md` §3):
//! a finger gesture whose end is lost, a gesture source that outlives its
//! wheel, a notch's glide stopped short, a settle under a `lock_scroll`, and
//! a fling snapped where it would end. On the shared fixture
//! (`scroll_snap_fixture`).

use super::scroll_snap_fixture::*;
use rinch_core::dom::DomScroll;
use rinch_platform::PlatformEvent;
use rinch_platform::{ScrollGesturePhase as Phase, ScrollGestureSource as Source};

/// Fingers down and `px` moved, as the shell sends them.
fn finger_scroll(f: &mut Fixture, px: f64) {
    f.gesture(Source::Finger, Phase::Started);
    f.pixels(0.0);
    f.gesture(Source::Finger, Phase::Moved);
    f.pixels(px);
}

#[test]
fn a_lost_finger_end_settles_after_chromes_wheel_timeout() {
    let mut f = mandatory();
    finger_scroll(&mut f, 70.0);
    // Resting fingers are not snapped under before the timeout.
    f.frames(45);
    assert_eq!(f.top(), 70.0, "snapped under resting fingers");
    // 500 ms with no event: the end is taken as lost, and the settle runs.
    f.frames(8);
    let gliding = f.top();
    assert!(gliding > 70.0, "no settle 530 ms after the last event");
    assert_eq!(f.settle(), 100.0);
}

#[test]
fn fingers_moving_again_after_a_lost_end_stop_its_settle() {
    let mut f = mandatory();
    finger_scroll(&mut f, 70.0);
    f.frames(55);
    let gliding = f.top();
    assert!(gliding > 70.0 && gliding < 100.0, "settling at {gliding}");
    // A `Moved` with no `Started`: the fingers are back.
    f.gesture(Source::Finger, Phase::Moved);
    f.pixels(0.0);
    f.frames(20);
    assert_eq!(f.top(), gliding, "the settle went on under the fingers");
    f.gesture(Source::Finger, Phase::Ended);
    f.pixels(0.0);
    assert_eq!(f.settle(), 100.0);
}

#[test]
fn the_pointer_leaving_or_the_focus_going_ends_a_finger_gesture() {
    for gone in [PlatformEvent::MouseLeft, PlatformEvent::WindowFocus(false)] {
        let mut f = mandatory();
        finger_scroll(&mut f, 70.0);
        f.app.handle_event(gone.clone(), VP, 1.0);
        // The coast's grace (100 ms), then the settle's glide: well before
        // the lost-end timeout.
        f.frames(15);
        assert!(f.top() > 70.0, "{gone:?} did not end the finger gesture");
        assert_eq!(f.settle(), 100.0, "{gone:?}");
    }
}

#[test]
fn a_gesture_source_belongs_to_its_own_wheel_only() {
    // A finger's event whose wheel reaches no container (outside the
    // document), and one whose wheel the shell could not convert: the plain
    // pixel wheel after each is not a finger's, and settles after a pause.
    for no_wheel in [false, true] {
        let mut f = mandatory();
        f.gesture(Source::Finger, Phase::Moved);
        if no_wheel {
            f.app.scroll_gesture_had_no_wheel();
        } else {
            f.app.handle_event(
                PlatformEvent::MouseWheel {
                    x: -50.0,
                    y: -50.0,
                    delta_x: 0.0,
                    delta_y: -10.0,
                },
                VP,
                1.0,
            );
        }
        f.pixels(70.0);
        f.frames(20);
        assert!(
            f.top() > 70.0,
            "a plain wheel waited for a finger's end (no_wheel: {no_wheel})"
        );
        assert_eq!(f.settle(), 100.0);
    }
}

#[test]
fn a_notch_glide_stopped_short_settles_from_where_it_stopped() {
    let mut f = mandatory();
    f.lines(1.0);
    f.frames(4);
    let stopped = f.top();
    assert!(stopped > 0.0 && stopped < 100.0, "gliding at {stopped}");
    // A `lock_scroll` taken mid-glide drops the notch's glide.
    let overlay = by_id(&f.app, "overlay");
    f.app
        .doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_scroll_locked(true, rinch_core::dom::NodeId(overlay));
    let nearest = if stopped < 50.0 { 0.0 } else { 100.0 };
    assert_eq!(f.settle(), nearest, "left off its positions at {stopped}");
}

#[test]
fn a_settle_under_a_lock_follows_the_wheel_switch_not_the_programmatic_one() {
    let mut f = mandatory();
    f.app.set_smooth_programmatic_scroll(false);
    f.pixels(70.0);
    let overlay = by_id(&f.app, "overlay");
    f.app
        .doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_scroll_locked(true, rinch_core::dom::NodeId(overlay));
    // Due at 150 ms; 50 ms into its 200 ms glide.
    f.frames(20);
    let gliding = f.top();
    assert!(
        gliding > 70.0 && gliding < 100.0,
        "the settle jumped to {gliding}"
    );
    assert_eq!(f.settle(), 100.0);
    // With the wheel's switch off it lands in a frame, lock or not.
    let mut f = mandatory();
    f.app.set_smooth_wheel_scroll(false);
    f.pixels(70.0);
    f.app
        .doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_scroll_locked(true, rinch_core::dom::NodeId(overlay));
    f.frames(16);
    assert_eq!(f.top(), 100.0);
}

/// A flick of 30 px, then a coast of `coast` px deltas.
fn flick(f: &mut Fixture, coast: &[f64]) {
    finger_scroll(f, 30.0);
    f.gesture(Source::Finger, Phase::Ended);
    f.pixels(0.0);
    f.gesture(Source::Momentum, Phase::Started);
    f.pixels(0.0);
    for &px in coast {
        f.gesture(Source::Momentum, Phase::Moved);
        f.pixels(px);
        f.frame();
    }
}

#[test]
fn a_fling_glides_to_the_position_its_coast_was_headed_for() {
    let mut f = mandatory();
    // 20 then 18 px: decaying by 0.9 a frame, the coast would go on for
    // 18 / (1 - 0.9) = 180 px from 50, to 230; the position nearest that
    // ahead is 250. A coast run out and settled would have gone to 100.
    flick(&mut f, &[20.0, 18.0]);
    let after = f.top();
    assert!(after > 50.0 && after < 250.0, "gliding at {after}");
    // The rest of the coast moves it no more.
    flick_more(&mut f, &[16.2, 14.6, 13.1]);
    assert!(f.top() <= 250.0);
    f.gesture(Source::Momentum, Phase::Ended);
    f.pixels(0.0);
    assert_eq!(f.settle(), 250.0);
}

fn flick_more(f: &mut Fixture, coast: &[f64]) {
    for &px in coast {
        let before = f.top();
        f.gesture(Source::Momentum, Phase::Moved);
        f.pixels(px);
        assert_eq!(f.top(), before, "a coast's wheel moved a flung container");
        f.frame();
    }
}

#[test]
fn a_coast_that_does_not_decay_yet_scrolls_and_fingers_stop_a_fling() {
    let mut f = mandatory();
    // Speeding up: no prediction, the coast scrolls.
    flick(&mut f, &[10.0, 12.0]);
    assert_eq!(f.top(), 52.0);
    // Then it decays by 0.9: from 52, 10.8 / (1 - 0.9) = 108 ahead, to 160,
    // where 100 (60 off) is nearer than 250 (90 off).
    f.gesture(Source::Momentum, Phase::Moved);
    f.pixels(10.8);
    f.frames(3);
    let gliding = f.top();
    assert!(gliding > 52.0 && gliding < 100.0, "gliding at {gliding}");
    // Fingers touching stop the fling's glide.
    f.gesture(Source::Finger, Phase::Started);
    f.pixels(0.0);
    f.frames(10);
    assert_eq!(f.top(), gliding);
    f.gesture(Source::Finger, Phase::Ended);
    f.pixels(0.0);
    assert_eq!(f.settle(), 100.0);
}

#[test]
fn a_proximity_fling_with_nothing_in_reach_coasts_on() {
    let mut f = mount("scroll-snap-type: y proximity", "");
    // At 170 nothing is within reach (a third of 200 px): 100 is 70 off,
    // 250 is 80.
    f.set_top(170.0);
    assert_eq!(f.top(), 170.0);
    f.gesture(Source::Momentum, Phase::Started);
    f.pixels(0.0);
    // 4, 2, 1 px: each decay of 0.5 predicts 4 and 2 px more, to 178 and
    // 179, with nothing ahead in reach.
    for px in [4.0, 2.0, 1.0] {
        f.gesture(Source::Momentum, Phase::Moved);
        f.pixels(px);
        f.frame();
    }
    assert_eq!(f.top(), 177.0, "the coast was dropped");
}

#[test]
fn a_proximity_fling_headed_past_the_end_with_nothing_in_reach_coasts_on() {
    // Snap positions at 0 and 100; the range ends at 400, out of reach of
    // both. The chooser clamps the predicted end into the range, so a coast
    // headed past it must still read as "nothing in reach" and run on.
    let mut f = mount_blocks(
        "scroll-snap-type: y proximity",
        vec![(100, String::new()), (500, String::new())],
    );
    f.set_top(380.0);
    assert_eq!(f.top(), 380.0);
    f.gesture(Source::Momentum, Phase::Started);
    f.pixels(0.0);
    // 10 then 9 px: a decay of 0.9 predicts 90 px more, past the end.
    for px in [10.0, 9.0] {
        f.gesture(Source::Momentum, Phase::Moved);
        f.pixels(px);
        f.frame();
    }
    assert_eq!(f.top(), 399.0, "the coast was taken for a snap to the end");
}
