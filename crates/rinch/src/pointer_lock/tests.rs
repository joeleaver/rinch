use super::test_host::install;
use super::*;

/// #2416: each desktop window has its own host, and a lock goes through
/// the host of the window whose code asked; another window's host is
/// not asked, and the lock moves when the other window asks.
#[test]
fn a_lock_goes_through_the_host_of_the_window_that_asked() {
    use super::test_host::{FakeHost, Log};
    let main = install(Ok(Some(PointerLockMode::Locked)));
    let other = Rc::new(RefCell::new(Log::default()));
    set_pointer_lock_host_for(
        Some(7),
        Some(Box::new(FakeHost {
            log: other.clone(),
            grant: Ok(Some(PointerLockMode::Confined)),
        })),
    );
    {
        let _doc = rinch_core::push_dispatching_doc(7);
        assert_eq!(request_pointer_lock(), Ok(()));
    }
    assert_eq!(other.borrow().locks, ["window"]);
    assert!(
        main.borrow().locks.is_empty(),
        "the main window's host is not asked"
    );
    assert!(is_locked_in(Some(7)));
    assert!(!is_locked_in(None));
    // The main window's code asks: the lock moves, ended in the other window first.
    assert_eq!(request_pointer_lock(), Ok(()));
    assert_eq!(other.borrow().unlocks, 1);
    assert_eq!(main.borrow().locks, ["window"]);
    assert!(is_locked_in(None));
    // Removing the other window's host leaves the main window's lock.
    set_pointer_lock_host_for(Some(7), None);
    assert!(is_locked_in(None));
    exit_pointer_lock();
    assert_eq!(main.borrow().unlocks, 1);
    set_pointer_lock_host(None);
}

#[test]
fn no_host_is_unsupported() {
    set_pointer_lock_host(None);
    assert_eq!(request_pointer_lock(), Err(PointerLockError::Unsupported));
    assert_eq!(pointer_lock(), None);
}

#[test]
fn a_grant_is_reported_and_a_release_unlocks_once() {
    let log = install(Ok(Some(PointerLockMode::Confined)));
    let seen = Rc::new(Cell::new(None));
    let runs = Rc::new(Cell::new(0));
    let _effect = {
        let (seen, runs) = (seen.clone(), runs.clone());
        rinch_core::Effect::new(move || {
            runs.set(runs.get() + 1);
            seen.set(pointer_lock());
        })
    };
    assert_eq!(request_pointer_lock(), Ok(()));
    assert_eq!(seen.get(), Some(PointerLockMode::Confined));
    assert_eq!(log.borrow().locks, ["window"]);
    exit_pointer_lock();
    exit_pointer_lock();
    assert_eq!(seen.get(), None);
    assert_eq!(log.borrow().unlocks, 1, "a second exit has nothing to undo");
    assert_eq!(runs.get(), 3);
    set_pointer_lock_host(None);
}

#[test]
fn a_refusal_holds_nothing() {
    let log = install(Err(PointerLockError::Refused("no".into())));
    assert_eq!(
        request_pointer_lock(),
        Err(PointerLockError::Refused("no".into()))
    );
    assert_eq!(pointer_lock(), None);
    assert!(!release(), "nothing is held");
    assert_eq!(log.borrow().unlocks, 0);
    set_pointer_lock_host(None);
}

#[test]
fn a_pending_lock_is_granted_and_lost_by_the_host() {
    let log = install(Ok(None));
    assert_eq!(request_pointer_lock(), Ok(()));
    assert_eq!(pointer_lock(), None, "pending");
    assert!(!escape(0, true), "Escape ends no pending lock");
    pointer_lock_changed(Some(PointerLockMode::Locked));
    assert_eq!(pointer_lock(), Some(PointerLockMode::Locked));
    pointer_lock_changed(None);
    assert_eq!(pointer_lock(), None);
    assert_eq!(log.borrow().unlocks, 0, "the host lost it; nothing to undo");
    set_pointer_lock_host(None);
}

#[test]
fn motion_reaches_handlers_until_they_are_cancelled() {
    set_pointer_lock_host(None);
    let got = Rc::new(RefCell::new(Vec::new()));
    let sub = {
        let got = got.clone();
        on_pointer_motion(move |m| got.borrow_mut().push((m.dx, m.dy)))
    };
    assert!(wants_motion());
    dispatch_pointer_motion(3.5, -2.0);
    dispatch_pointer_motion(0.0, 0.0);
    dispatch_pointer_motion(f64::NAN, 1.0);
    sub.cancel();
    dispatch_pointer_motion(1.0, 1.0);
    assert_eq!(*got.borrow(), [(3.5, -2.0)]);
    assert!(!wants_motion());
}

/// Registered where no component owns it (an event handler), the
/// subscription is the handler's lifetime: dropping it stops the motion.
#[test]
fn an_unowned_subscription_ends_when_dropped() {
    set_pointer_lock_host(None);
    let got = Rc::new(Cell::new(0));
    {
        let got = got.clone();
        let _sub = on_pointer_motion(move |_| got.set(got.get() + 1));
        dispatch_pointer_motion(1.0, 0.0);
    }
    dispatch_pointer_motion(1.0, 0.0);
    assert_eq!(got.get(), 1);
    assert!(!wants_motion(), "nothing left listening");
}

/// A host reporting a lock nobody asked for does not make one up.
#[test]
fn a_grant_with_no_request_invents_no_lock() {
    set_pointer_lock_host(None);
    pointer_lock_changed(Some(PointerLockMode::Locked));
    assert_eq!(pointer_lock(), None);
    assert!(!is_locked());
}

#[test]
fn a_handler_goes_with_its_scope() {
    let got = Rc::new(Cell::new(0));
    let scope = rinch_core::Scope::new();
    {
        let got = got.clone();
        scope.run(|| {
            let _ = on_pointer_motion(move |_| got.set(got.get() + 1));
        });
    }
    dispatch_pointer_motion(1.0, 0.0);
    scope.dispose();
    dispatch_pointer_motion(1.0, 0.0);
    assert_eq!(got.get(), 1);
}
