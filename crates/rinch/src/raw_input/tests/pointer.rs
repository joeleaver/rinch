//! The pointer: hover, holes, capture, chords, the lock, touch, and a surface
//! that comes or goes.

use super::*;
use RawButton::{Left, Right};

#[test]
fn hover_enters_and_leaves_around_a_hole_and_between_surfaces() {
    let mut d = desk();
    for x in [5.0, 50.0, 70.0, 130.0, 250.0] {
        d.moved(x);
    }
    d.expect(&[
        "1:Entered",
        "1:move 5,5",
        "1:Left",
        "1:Entered",
        "1:move 70,5",
        "1:Left",
        "2:Entered",
        "2:move 30,5",
        "2:Left",
    ]);
}

#[test]
fn the_mouse_leaving_the_window_leaves_the_surface() {
    let mut d = desk();
    d.moved(5.0);
    d.heard();
    d.router.pointer_left(&Strip);
    d.run();
    d.expect(&["1:Left"]);
}

#[test]
fn the_window_edge_does_not_end_a_press() {
    let mut d = desk();
    d.button(Left, true, 5.0);
    d.heard();
    d.router.pointer_left(&Strip);
    d.run();
    d.button(Left, false, -40.0);
    d.expect(&["1:up Left -40,5", "1:Left"]);
}

#[test]
fn a_press_in_a_hole_is_the_interfaces_and_stays_it() {
    let mut d = desk();
    d.keyboard(Some(1));
    d.expect(&["1:KeyboardGained"]);
    d.button(Left, true, 50.0);
    // Off the hole with the button down: still not the surface's.
    d.moved(70.0);
    d.button(Left, false, 70.0);
    d.expect(&["1:KeyboardLost", "1:Entered"]);
}

#[test]
fn a_chord_belongs_to_the_first_press() {
    let mut d = desk();
    d.button(Left, true, 5.0);
    d.moved(130.0);
    d.button(Right, true, 130.0);
    d.button(Left, false, 130.0);
    d.button(Right, false, 130.0);
    d.expect(&[
        "1:Entered",
        "1:KeyboardGained",
        "1:down Left 5,5",
        "1:move 130,5",
        "1:down Right 130,5",
        "1:up Left 130,5",
        "1:up Right 130,5",
        "1:Left",
        "2:Entered",
    ]);
}

#[test]
fn a_missed_release_is_sent_before_the_next_press() {
    let mut d = desk();
    d.button(Left, true, 5.0);
    d.heard();
    d.button(Left, true, 7.0);
    d.expect(&["1:up Left 7,5", "1:down Left 7,5"]);
}

#[test]
fn a_lock_has_all_motion_and_every_button_where_it_found_the_pointer() {
    let mut d = desk();
    d.moved(5.0);
    d.lock(Some(Some(1)));
    d.heard();
    d.router.motion((3.5, -2.0));
    d.router.motion((0.0, 0.0));
    d.router.motion((f64::NAN, 1.0));
    d.run();
    // A confined cursor drifts over surface 2.
    d.moved(130.0);
    d.button(Left, true, 130.0);
    d.router.wheel((0.0, 40.0), (130.0, 15.0), &Strip);
    d.run();
    d.button(Left, false, 130.0);
    d.expect(&[
        "1:motion 3.5,-2",
        "1:down Left 5,5",
        "1:wheel 0,40 at 5,5",
        "1:up Left 5,5",
    ]);
    // The lock ends: the pointer is where it went.
    d.lock(None);
    d.expect(&["1:LockLost", "1:Left", "2:Entered"]);
}

#[test]
fn a_lock_no_surface_holds_gives_input_to_none() {
    let mut d = desk();
    d.moved(5.0);
    d.heard();
    d.lock(Some(None));
    d.router.motion((3.5, -2.0));
    d.run();
    d.button(Left, true, 5.0);
    d.button(Left, false, 5.0);
    d.expect(&[]);
}

#[test]
fn a_finger_is_the_surfaces_it_came_down_on() {
    let mut d = desk();
    d.touch(7, RawTouchPhase::Started, 8.0);
    d.touch(9, RawTouchPhase::Started, 120.0);
    d.touch(7, RawTouchPhase::Moved, 130.0);
    d.touch(9, RawTouchPhase::Ended, 121.0);
    d.touch(7, RawTouchPhase::Cancelled, 0.0);
    d.touch(7, RawTouchPhase::Moved, 5.0);
    d.expect(&[
        "1:KeyboardGained",
        "1:touch 7 Started 8,5",
        "1:KeyboardLost",
        "2:KeyboardGained",
        "2:touch 9 Started 20,5",
        "1:touch 7 Moved 130,5",
        "2:touch 9 Ended 21,5",
        "1:touch 7 Cancelled 130,5",
    ]);
}

#[test]
fn one_cancelled_pointer_leaves_the_others() {
    let mut d = desk();
    d.touch(7, RawTouchPhase::Started, 8.0);
    d.touch(9, RawTouchPhase::Started, 9.0);
    d.button(Left, true, 5.0);
    d.heard();
    d.router.cancelled(Some(7), &Strip);
    d.run();
    d.expect(&["1:touch 7 Cancelled 8,5"]);
    d.router.cancelled(Some(mouse(false).id), &Strip);
    d.run();
    d.expect(&["1:up Left 5,5"]);
    d.router.cancelled(None, &Strip);
    d.run();
    d.expect(&["1:touch 9 Cancelled 9,5"]);
}

#[test]
fn a_surface_that_goes_with_a_press_and_the_lock_is_told_what_it_lost() {
    let mut d = desk();
    d.button(Left, true, 5.0);
    d.press_key("KeyW");
    d.facts.keyboard = Some(1);
    d.lock(Some(Some(1)));
    d.heard();
    let gone = d.facts.members.remove(0);
    d.facts.keyboard = None;
    d.facts.lock = None;
    d.publish();
    d.expect(&[
        "1:up Left 5,5",
        "1:LockLost",
        "1:keyup KeyW",
        "1:KeyboardLost",
        "1:Left",
    ]);
    // Its button is still down: nobody's now.
    d.moved(130.0);
    d.button(Left, false, 130.0);
    d.expect(&["2:Entered", "2:move 30,5"]);
    // Shown again: told afresh.
    d.facts.members.push(gone);
    d.moved(6.0);
    d.publish();
    d.expect(&["2:Left", "1:Entered"]);
}

#[test]
fn a_new_handler_starts_from_nothing_and_the_old_hears_no_more() {
    let mut d = desk();
    d.button(Left, true, 5.0);
    d.press_key("KeyW");
    d.keyboard(Some(1));
    d.heard();
    let old = d.facts.members[0].slot.clone();
    old.detach();
    let log = Log::default();
    d.facts.members[0].slot = slot(1, RawInputOptions::default(), &log);
    d.facts.members[0].size = (640, 480);
    d.publish();
    d.expect(&[]);
    assert_eq!(
        *log.lock().unwrap(),
        ["1:resized 640x480@1", "1:Entered", "1:KeyboardGained"]
    );
}

#[test]
fn sizes_are_told_first_and_when_they_change() {
    let mut d = desk();
    d.facts.members[0].size = (200, 100);
    d.facts.members[0].scale = 2.0;
    d.moved(5.0);
    d.publish();
    d.publish();
    d.facts.members[0].scale = 1.5;
    d.publish();
    d.expect(&[
        "1:Entered",
        "1:move 5,5",
        "1:resized 200x100@2",
        "1:resized 200x100@1.5",
    ]);
}

#[test]
fn a_removed_handler_is_not_called_but_what_it_held_stays_held() {
    let mut d = desk();
    d.button(Left, true, 5.0);
    d.heard();
    d.controls[0].remove();
    d.moved(130.0);
    d.expect(&[]);
    assert!(
        d.router.holds(1),
        "its release is not the ordinary handler's"
    );
    d.button(Left, false, 130.0);
    assert!(!d.router.holds(1));
    d.expect(&["2:Entered"]);
}
