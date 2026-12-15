//! The macOS notifications shown but not yet added (#3377): a close in that
//! window keeps the notification from being added at all.

use std::cell::RefCell;
use std::sync::Mutex;

use crate::notification::backend::apple_pending::{Pending, add_unless_closed};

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

/// What [`add_unless_closed`] did, in order.
#[derive(Debug, PartialEq)]
enum Step {
    /// `prepare` ran; whether the lock was free while it did.
    Prepared {
        lock_free: bool,
    },
    /// `send` ran; whether the lock was held while it did.
    Sent {
        lock_held: bool,
    },
    Discarded,
}

/// #3495: the request is built (the icon copied) without the lock, so a
/// `close` on the main thread is not kept waiting by the copy; the add itself
/// is sent under it.
#[test]
fn the_request_is_prepared_outside_the_lock_and_sent_under_it() {
    let pending = Mutex::new(Pending::default());
    pending.lock().unwrap().shown(1);
    let steps = RefCell::new(Vec::new());
    add_unless_closed(
        &pending,
        1,
        || {
            let lock_free = pending.try_lock().is_ok();
            steps.borrow_mut().push(Step::Prepared { lock_free });
        },
        |()| {
            let lock_held = pending.try_lock().is_err();
            steps.borrow_mut().push(Step::Sent { lock_held });
        },
        |()| steps.borrow_mut().push(Step::Discarded),
    );
    assert_eq!(
        steps.into_inner(),
        [
            Step::Prepared { lock_free: true },
            Step::Sent { lock_held: true }
        ]
    );
    assert_eq!(pending.lock().unwrap().len(), 0, "taken by the add");
}

/// A close that lands while the request is being built: it is not added,
/// and what was built (the icon copy) is discarded.
#[test]
fn a_close_while_the_request_is_prepared_discards_it() {
    let pending = Mutex::new(Pending::default());
    pending.lock().unwrap().shown(1);
    let steps = RefCell::new(Vec::new());
    add_unless_closed(
        &pending,
        1,
        || {
            // The main thread's close, made possible because the lock is
            // free here.
            assert!(pending.try_lock().expect("the lock is free").close(1));
            steps.borrow_mut().push(Step::Prepared { lock_free: true });
        },
        |()| steps.borrow_mut().push(Step::Sent { lock_held: true }),
        |()| steps.borrow_mut().push(Step::Discarded),
    );
    assert_eq!(
        steps.into_inner(),
        [Step::Prepared { lock_free: true }, Step::Discarded]
    );
}

/// An id closed before the add began is neither built nor added: no icon
/// copy is made for it.
#[test]
fn an_id_closed_already_is_not_prepared() {
    let pending = Mutex::new(Pending::default());
    pending.lock().unwrap().shown(1);
    assert!(pending.lock().unwrap().close(1));
    let steps = RefCell::new(Vec::new());
    add_unless_closed(
        &pending,
        1,
        || steps.borrow_mut().push(Step::Prepared { lock_free: true }),
        |()| steps.borrow_mut().push(Step::Sent { lock_held: true }),
        |()| steps.borrow_mut().push(Step::Discarded),
    );
    assert!(steps.into_inner().is_empty());
}
