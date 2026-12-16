//! `Notification::auto_close`, driven by a manual timer backend.
//!
//! [`rinch_core::set_timer_backend`] writes a process-global static, so
//! these serialize, with every other test that installs one, on
//! [`timer_backend_lock`](super::super::timer_backend_lock).

use super::*;
use std::sync::MutexGuard;

thread_local! {
    static SCHEDULED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn manual(id: u64, _delay_ms: u32) {
    SCHEDULED.with(|s| s.borrow_mut().push(id));
}

/// Serialize the tests that own the global timer backend, and start each
/// one from an empty schedule.
fn timer_lock() -> MutexGuard<'static, ()> {
    let guard = super::super::timer_backend_lock();
    rinch_core::set_timer_backend(manual);
    SCHEDULED.with(|s| s.borrow_mut().clear());
    guard
}

/// Fire everything armed so far — the deadline arriving, with no waiting.
fn deadline_arrives() {
    let ids: Vec<u64> = SCHEDULED.with(|s| std::mem::take(&mut *s.borrow_mut()));
    for id in ids {
        rinch_core::fire_timeout(id);
    }
}

fn armed() -> usize {
    SCHEDULED.with(|s| s.borrow().len())
}

fn notification(open: Signal<bool>, auto_close: u32, onclose: Callback) -> RinchApp {
    mount(move |scope: &mut RenderScope| {
        Notification {
            opened_fn: Some(reactive(open)),
            auto_close,
            onclose: Some(onclose),
            ..Default::default()
        }
        .render(scope, &[])
    })
}

/// Opening arms one timeout; its deadline closes the notification, once.
///
/// Sampled with the notification starting **closed** and opened afterwards,
/// which is how a toast actually appears. Starting it open would pass
/// against a fix that only ever arms at mount.
#[test]
fn opening_arms_the_timer_and_the_deadline_closes_it_once() {
    let _lock = timer_lock();
    let open = Signal::new(false);
    let (closes, onclose) = recorder();
    let app = notification(open, 4000, onclose);
    assert_eq!(armed(), 0, "a closed notification arms nothing");

    open.set(true);
    assert_eq!(armed(), 1, "opening arms exactly one timeout");

    deadline_arrives();
    assert_eq!(closes.get(), 1, "the deadline closed it");
    deadline_arrives();
    assert_eq!(closes.get(), 1, "one-shot: it does not fire again");
    drop(app);
}

/// `auto_close: 0` is off, as `component-props.md` has always said.
///
/// The zero here is the *documented* off switch and not a fixed point the
/// fixture is parked on: the test above samples a non-zero delay, and
/// nothing in either depends on the delay's value, only on whether a
/// timeout was armed at all.
#[test]
fn auto_close_zero_arms_nothing() {
    let _lock = timer_lock();
    let open = Signal::new(true);
    let (closes, onclose) = recorder();
    let app = notification(open, 0, onclose);

    assert_eq!(armed(), 0, "0 means no auto-close");
    deadline_arrives();
    assert_eq!(closes.get(), 0);
    drop(app);
}

/// Closing it by hand cancels the pending timeout. Without the
/// `clear_timeout`, `onclose` fires a second time when the original
/// deadline arrives — at which point the app has already moved on, and a
/// toast queue pops the *next* toast.
#[test]
fn dismissing_it_before_the_deadline_cancels_the_timer() {
    let _lock = timer_lock();
    let open = Signal::new(false);
    let (closes, onclose) = recorder();
    let app = notification(open, 4000, onclose);

    open.set(true);
    assert_eq!(armed(), 1);
    open.set(false); // the user hit the close button
    deadline_arrives();
    assert_eq!(
        closes.get(),
        0,
        "a cancelled timeout must not fire onclose behind the app's back"
    );

    // And a fresh showing gets a fresh deadline rather than nothing.
    open.set(true);
    assert_eq!(armed(), 1, "re-opening re-arms");
    deadline_arrives();
    assert_eq!(closes.get(), 1);
    drop(app);
}

/// Unmounting while the timeout is pending cancels it. Otherwise the
/// callback fires into a component whose signals have been freed — the
/// #141 shape, and the reason `set_timeout` records its owner at all.
#[test]
fn unmounting_before_the_deadline_cancels_the_timer() {
    let _lock = timer_lock();
    let open = Signal::new(true);
    let (closes, onclose) = recorder();
    let app = notification(open, 4000, onclose);
    assert_eq!(armed(), 1, "precondition: a timeout is pending");

    drop(app);
    deadline_arrives();
    assert_eq!(
        closes.get(),
        0,
        "an unmounted notification must not close itself later"
    );
}
