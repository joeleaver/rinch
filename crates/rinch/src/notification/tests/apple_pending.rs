//! The macOS notifications shown but not yet added (#3377): a close in that
//! window keeps the notification from being added at all.

use crate::notification::backend::apple_pending::Pending;

#[test]
fn a_notification_closed_before_it_is_added_is_not_added() {
    let mut p = Pending::default();
    p.shown(1);
    assert!(p.close(1), "it was not added yet");
    assert!(!p.take(1), "so the add must not go ahead");
    assert_eq!(p.len(), 0);
}

#[test]
fn a_notification_added_then_closed_goes_to_the_center() {
    let mut p = Pending::default();
    p.shown(1);
    assert!(p.take(1), "not closed: add it");
    // Added: a close now has to remove it from the center.
    assert!(!p.close(1));
    assert_eq!(p.len(), 0, "nothing kept once added");
}

#[test]
fn closing_one_leaves_the_others() {
    let mut p = Pending::default();
    p.shown(1);
    p.shown(2);
    assert!(p.close(2));
    assert!(p.take(1));
    assert!(!p.take(2));
}

#[test]
fn a_close_of_an_unknown_id_changes_nothing() {
    let mut p = Pending::default();
    p.shown(1);
    assert!(!p.close(9));
    assert!(p.take(1));
}
