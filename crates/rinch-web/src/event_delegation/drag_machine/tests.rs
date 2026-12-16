use super::*;

#[test]
fn pointer_kind_from_type() {
    assert_eq!(PointerKind::from_type("touch"), PointerKind::Touch);
    assert_eq!(PointerKind::from_type("pen"), PointerKind::Pen);
    assert_eq!(PointerKind::from_type("mouse"), PointerKind::Mouse);
    // Unknown/empty pointerType falls back to mouse semantics.
    assert_eq!(PointerKind::from_type(""), PointerKind::Mouse);
    assert_eq!(PointerKind::from_type("stylus?"), PointerKind::Mouse);
}

#[test]
fn only_touch_and_pen_use_long_press() {
    assert!(!PointerKind::Mouse.uses_long_press());
    assert!(PointerKind::Touch.uses_long_press());
    assert!(PointerKind::Pen.uses_long_press());
}

#[test]
fn mouse_activates_past_threshold_only() {
    // Below threshold in both axes → ignore.
    assert_eq!(
        pending_move_decision(PointerKind::Mouse, 3.0, 3.0),
        PendingMove::Ignore
    );
    // Exactly at threshold on one axis → activate (>=).
    assert_eq!(
        pending_move_decision(PointerKind::Mouse, WEB_DRAG_THRESHOLD, 0.0),
        PendingMove::Activate
    );
    // Well past → activate; sign of travel is irrelevant.
    assert_eq!(
        pending_move_decision(PointerKind::Mouse, -20.0, 0.0),
        PendingMove::Activate
    );
    // A mouse never aborts to scroll.
    assert_ne!(
        pending_move_decision(PointerKind::Mouse, 100.0, 100.0),
        PendingMove::AbortScroll
    );
}

#[test]
fn touch_ignores_small_drift_but_aborts_a_swipe() {
    // Small drift within slop while holding → keep waiting for the timer.
    assert_eq!(
        pending_move_decision(PointerKind::Touch, 4.0, 4.0),
        PendingMove::Ignore
    );
    // Past the slop → this is a scroll, not a drag.
    assert_eq!(
        pending_move_decision(PointerKind::Touch, TOUCH_MOVE_SLOP + 1.0, 0.0),
        PendingMove::AbortScroll
    );
    // A touch move NEVER activates directly (only the long-press timer does).
    assert_ne!(
        pending_move_decision(PointerKind::Touch, 3.0, 0.0),
        PendingMove::Activate
    );
    assert_ne!(
        pending_move_decision(PointerKind::Touch, 500.0, 500.0),
        PendingMove::Activate
    );
}

#[test]
fn pen_uses_the_same_long_press_policy_as_touch() {
    assert_eq!(
        pending_move_decision(PointerKind::Pen, 2.0, 2.0),
        PendingMove::Ignore
    );
    assert_eq!(
        pending_move_decision(PointerKind::Pen, 40.0, 0.0),
        PendingMove::AbortScroll
    );
}

#[test]
fn primary_released_reads_the_low_bit() {
    // Primary (left / first contact) held.
    assert!(!primary_released(0b0001));
    assert!(!primary_released(0b0011));
    // Primary not held (e.g. only the right button, or nothing).
    assert!(primary_released(0b0000));
    assert!(primary_released(0b0010));
}

#[test]
fn deferred_click_splits_tap_from_scroll_at_the_slop() {
    // A stationary / sub-slop tap stays a click.
    assert!(!pending_click_is_scroll(0.0, 0.0));
    assert!(!pending_click_is_scroll(TOUCH_MOVE_SLOP - 1.0, 0.0));
    // Travel past the slop (in either axis, any sign) is a scroll.
    assert!(pending_click_is_scroll(TOUCH_MOVE_SLOP + 1.0, 0.0));
    assert!(pending_click_is_scroll(0.0, -(TOUCH_MOVE_SLOP + 1.0)));
    // Uses the same threshold as a pending drag's abort-to-scroll.
    assert_eq!(
        pending_click_is_scroll(TOUCH_MOVE_SLOP + 1.0, 0.0),
        pending_move_decision(PointerKind::Touch, TOUCH_MOVE_SLOP + 1.0, 0.0)
            == PendingMove::AbortScroll
    );
}
