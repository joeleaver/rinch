//! Taps, long presses, scrolls and cancels: what one gesture becomes.

use super::*;

/// The gesture this whole change exists for. Holding a still finger past the
/// deadline synthesises the right-button press `dispatch_oncontextmenu`
/// listens for, and — the half that is easy to get wrong — the lift that
/// follows emits no left-button pair, so the long press cannot also activate
/// whatever it was held over.
#[test]
fn a_still_press_held_past_the_deadline_is_a_context_menu_and_never_a_click() {
    let mut f = Finger::new();
    f.act(0, TouchAction::Down, 40.0, 60.0);
    f.tick(499);
    assert_eq!(
        f.emitted(),
        ["move 40 60"],
        "the deadline is 500ms; 499 is still a tap in waiting"
    );

    f.tick(500);
    f.act(900, TouchAction::Up, 40.0, 60.0);
    f.tick(920);
    assert_eq!(
        f.emitted(),
        ["move 40 60", "down Right 40 60", "up Right 40 60"]
    );
}

/// The behaviour that already worked must keep working: a press released
/// before the deadline is the tap it always was, and the timer dies with it
/// rather than firing into the next frame. No cancel either — a tap
/// *completes* the press it started, and the asserted sequence is the whole
/// sequence, so the absence is checked rather than assumed.
#[test]
fn a_press_released_before_the_deadline_is_still_a_tap() {
    let mut f = Finger::new();
    f.act(0, TouchAction::Down, 12.0, 24.0);
    f.tick(200);
    f.act(300, TouchAction::Up, 12.0, 24.0);
    f.tick(5_000);
    assert_eq!(
        f.emitted(),
        ["move 12 24", "down Left 12 24", "up Left 12 24"]
    );
}

/// The loop has to be told when a still press falls due, or it sleeps
/// through the deadline (issue #813; see `long_press_due`). Sampled at
/// 200ms into the hold rather than at the press itself, where the answer
/// equals the constant whether or not the elapsed time is subtracted.
#[test]
fn a_pending_press_tells_the_loop_when_it_falls_due() {
    let mut f = Finger::new();
    assert_eq!(
        f.gesture.long_press_due(f.t0),
        None,
        "nothing pending, no deadline"
    );

    f.act(0, TouchAction::Down, 100.0, 100.0);
    assert_eq!(
        f.gesture.long_press_due(f.t0 + Duration::from_millis(200)),
        Some(Duration::from_millis(300)),
        "the remainder of the hold, not the whole timeout"
    );
    assert_eq!(
        f.gesture.long_press_due(f.t0 + Duration::from_millis(900)),
        Some(Duration::ZERO),
        "past the deadline it is due now, never negative"
    );

    // A scroll takes the press away, and its deadline with it.
    f.act(20, TouchAction::Move, 100.0, 130.0);
    assert_eq!(
        f.gesture.long_press_due(f.t0 + Duration::from_millis(40)),
        None,
        "a press that became a scroll has no long press to wait for"
    );

    // And once the long press has fired, nothing is pending any more.
    let mut g = Finger::new();
    g.act(0, TouchAction::Down, 100.0, 100.0);
    g.tick(600);
    assert_eq!(
        g.gesture.long_press_due(g.t0 + Duration::from_millis(600)),
        None
    );
    g.act(700, TouchAction::Up, 100.0, 100.0);
    assert_eq!(
        g.gesture.long_press_due(g.t0 + Duration::from_millis(700)),
        None
    );
}

/// A finger that leaves the slop is a scroll, and a scroll is not a press:
/// however long it is then held, no context event may appear.
///
/// **It also no longer flings, and that is the velocity rewrite rather than
/// a regression.** The finger here moves 30px in 20ms and then holds
/// perfectly still for three quarters of a second before lifting. The old
/// velocity estimate was an average of per-*event* distances that only moved
/// when an event arrived, so after the hold it still held the speed of a
/// gesture that had been over for 760ms, and the list took off from under a
/// stationary finger. A rate measured against the clock decays to nothing
/// across that hold — which is what every native scroller does and what a
/// person expects: you stop, then you let go, and nothing moves. The flick
/// that *is* a flick is asserted by
/// `the_same_fling_lasts_the_same_time_at_any_refresh_rate` and
/// `a_fling_leaves_at_the_same_speed_whatever_the_touch_report_rate`.
#[test]
fn a_press_that_became_a_scroll_never_becomes_a_context_menu() {
    let mut f = Finger::new();
    f.act(0, TouchAction::Down, 100.0, 100.0);
    // Past the 8px slop — this is now a scroll, and the pending press is gone.
    f.act(20, TouchAction::Move, 100.0, 130.0);
    f.act(40, TouchAction::Move, 100.0, 160.0);
    // Held far past the long-press deadline without lifting.
    f.tick(600);
    f.tick(700);
    f.act(800, TouchAction::Up, 100.0, 160.0);

    assert_eq!(
        f.emitted().iter().filter(|e| *e == "cancel").count(),
        1,
        "the cancel hands the gesture to the scroll, exactly once"
    );
    assert!(
        !f.emitted()
            .iter()
            .any(|e| e.starts_with("down") || e.starts_with("up")),
        "and nothing else may be synthesised: {:?}",
        f.emitted()
    );

    // The finger crossed the slop at y=130 and stopped at y=160. Every
    // pixel of that 30 has to reach the list and no pixel more: a wheel
    // delta is the distance between two absolute positions, so travel can
    // be neither created nor destroyed on the way through, and that is the
    // property that makes this safe to put between a finger and a scroll
    // container.
    let travelled: f64 = f
        .events
        .iter()
        .filter_map(|e| match e {
            PlatformEvent::MouseWheel { delta_y, .. } => Some(*delta_y),
            _ => None,
        })
        .sum();
    assert!(
        (travelled - 30.0).abs() < 0.01,
        "30px of finger must be 30px of list, not {travelled:.2}px"
    );
    assert!(
        !f.gesture.has_momentum(),
        "a finger that stopped 760ms before it lifted has no flick left in it"
    );
}

/// Once the menu is open the gesture belongs to it. Dragging the same finger
/// away must not scroll the list behind the menu, and the lift must still not
/// click — the alternative is a menu that appears and then has the page
/// yanked out from under it by the very finger that opened it.
///
/// Nor may the movement cancel: the press did not get taken away, it
/// *resolved*, into the context event that fired half a second ago. A cancel
/// here would tell the document to tear down the menu the same finger just
/// opened. So the absorbed movement stays absorbed, and the sequence is the
/// one stage 1 asserted, unchanged.
#[test]
fn movement_after_the_context_menu_has_fired_is_absorbed() {
    let mut f = Finger::new();
    f.act(0, TouchAction::Down, 100.0, 100.0);
    f.tick(500);
    f.act(520, TouchAction::Move, 100.0, 200.0);
    f.act(540, TouchAction::Move, 100.0, 300.0);
    f.act(560, TouchAction::Up, 100.0, 300.0);
    f.tick(600);
    assert_eq!(
        f.emitted(),
        ["move 100 100", "down Right 100 100", "up Right 100 300"],
        "no wheel, no click — and the release lands where the finger left"
    );
}

/// The event this stage exists for, and the two things about it that are
/// easy to get wrong: *when* it fires and *how often*.
///
/// When: on the frame the finger leaves the slop, not on the first move
/// (which is still a press) and not on the lift (by which time whatever was
/// under the finger may already have acted). How often: once, however many
/// frames the scroll then runs for — the document is told the gesture is no
/// longer its own, and repeating that says nothing new.
#[test]
fn a_press_that_becomes_a_scroll_cancels_once_on_the_frame_it_crosses() {
    let mut f = Finger::new();
    f.act(0, TouchAction::Down, 100.0, 100.0);

    // 3px is inside the slop — this is still a press that could yet be a tap
    // or a long press, and cancelling it here would kill both.
    f.act(10, TouchAction::Move, 103.0, 100.0);
    assert_eq!(f.emitted(), ["move 100 100"], "no cancel inside the slop");

    // 12px — the scroll claims the gesture on this frame.
    f.act(20, TouchAction::Move, 100.0, 112.0);
    assert_eq!(
        f.emitted(),
        ["move 100 100", "cancel"],
        "the cancel lands on the crossing frame, ahead of the first wheel"
    );

    f.act(30, TouchAction::Move, 100.0, 140.0);
    f.act(40, TouchAction::Move, 100.0, 170.0);
    let before_lift = f.events.len();
    f.act(50, TouchAction::Up, 100.0, 170.0);

    assert_eq!(
        f.emitted().iter().filter(|e| *e == "cancel").count(),
        1,
        "exactly one cancel per gesture, however long the scroll ran"
    );
    assert!(
        !f.emitted()
            .iter()
            .any(|e| e.starts_with("down") || e.starts_with("up")),
        "and the lift adds nothing — the cancel was the whole announcement"
    );

    // The drag does not trail the finger, stated as a number so that
    // anything reintroducing a latency has to come past this line.
    //
    // The finger crossed the slop at y=112 and reached y=170 — 58px. All 58
    // are on the list by the time it lifts, because each move drew itself as
    // it arrived. Card K40's resampler drew the list where the finger had
    // been 12ms earlier, which left 36px of this drag unrendered at the lift
    // and made this assertion read 22.4px; on the handset the same lag was 4
    // to 13px of a 349px drag, and it was visible as a list that lagged
    // behind the fingertip. It bought nothing measurable in return, so it
    // came off. See the `Scrolling` arm of `process`.
    let dragged: f64 = f.events[..before_lift]
        .iter()
        .filter_map(|e| match e {
            PlatformEvent::MouseWheel { delta_y, .. } => Some(*delta_y),
            _ => None,
        })
        .sum();
    assert!(
        (dragged - 58.0).abs() < 0.1,
        "58px of finger must be 58px of list by the time it lifts, not \
         {dragged:.1}px"
    );
}

/// A cancelled gesture must leave nothing behind. The next press is an
/// ordinary press: it taps, it does not re-announce the cancel that ended
/// the gesture before it, and it does not inherit the flick's momentum.
#[test]
fn the_press_after_a_cancelled_one_starts_clean() {
    let mut f = Finger::new();
    f.act(0, TouchAction::Down, 100.0, 100.0);
    f.act(20, TouchAction::Move, 100.0, 140.0);
    f.act(40, TouchAction::Move, 100.0, 180.0);
    f.act(60, TouchAction::Up, 100.0, 180.0);
    let after_scroll = f.emitted().len();
    assert!(
        f.gesture.has_momentum(),
        "precondition: the flick is still coasting when the next press lands"
    );

    f.act(200, TouchAction::Down, 50.0, 50.0);
    assert!(
        !f.gesture.has_momentum(),
        "a new press stops the coast rather than scrolling under the finger"
    );
    f.act(300, TouchAction::Up, 50.0, 50.0);
    f.tick(5_000);

    assert_eq!(
        &f.emitted()[after_scroll..],
        ["move 50 50", "down Left 50 50", "up Left 50 50"],
        "an ordinary tap, with no cancel leaked from the gesture before it"
    );
}

/// The two actions that are not part of a press: a hovering pointer (a stylus
/// or a mouse) still moves the cursor, and everything the recogniser does not
/// name is ignored rather than guessed at.
#[test]
fn a_hover_moves_the_pointer_and_an_unnamed_action_is_ignored() {
    let mut f = Finger::new();
    f.act(0, TouchAction::HoverMove, 7.0, 9.0);
    f.act(10, TouchAction::Other, 7.0, 9.0);
    f.tick(5_000);
    assert_eq!(f.emitted(), ["move 7 9"]);
}

/// A cancelled press is neither a tap nor a menu. A cancel *after* the menu
/// opened still closes the press pair, so a `data-onmousedown` is never left
/// hanging and `:active` cannot stick.
#[test]
fn a_cancelled_press_is_neither_a_tap_nor_a_context_menu() {
    let mut f = Finger::new();
    f.act(0, TouchAction::Down, 5.0, 5.0);
    f.act(100, TouchAction::Cancel, 5.0, 5.0);
    f.tick(5_000);
    assert_eq!(
        f.emitted(),
        ["move 5 5", "cancel"],
        "the system took an unresolved press away — the document has to hear so"
    );

    let mut g = Finger::new();
    g.act(0, TouchAction::Down, 5.0, 5.0);
    g.tick(500);
    g.act(600, TouchAction::Cancel, 5.0, 5.0);
    assert_eq!(g.emitted(), ["move 5 5", "down Right 5 5", "up Right 5 5"]);
}
