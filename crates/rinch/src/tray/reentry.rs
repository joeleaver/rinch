//! rinch's calls into `tray-icon`, one at a time on a thread (issue #3119).
//!
//! `tray-icon` keeps each icon in a `RefCell`, and holds it borrowed across
//! its Shell calls on Windows. A Shell call lets in messages other threads
//! and processes send to this one, and one of those can reach app code
//! (winit runs its handler from its window procedure) that changes the same
//! tray: a second borrow, and a panic. So every call rinch makes goes through
//! [`call`] or [`try_call`]: one made while another is under way on the
//! thread, further down the stack, waits until that one has returned.
//!
//! If the call under way panics, what waited for it is left waiting: running
//! it as the panic unwinds would call into `tray-icon` from a drop, where a
//! second panic aborts. It runs at the start of the thread's next call,
//! *before* that call (#3586): a waiting call was made first, so running it
//! after would put back the state the next call replaced (an older tooltip
//! over a newer one). On Windows the availability window's next look is such
//! a call, so the wait is a tick at most while the icon lives. If one of those
//! panics in turn, the panic is the next call's, and that call is not made
//! (what waits is left for the call after, as before).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Display;

thread_local! {
    /// How many calls are under way on this thread.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// The calls waiting for them, in the order they were made.
    static WAITING: RefCell<VecDeque<Box<dyn FnOnce()>>> = const { RefCell::new(VecDeque::new()) };
}

/// One call under way, for as long as it lives (a panic included).
struct UnderWay;

impl UnderWay {
    fn begin() -> Self {
        DEPTH.with(|d| d.set(d.get() + 1));
        Self
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get() - 1));
    }
}

fn busy() -> bool {
    DEPTH.with(Cell::get) > 0
}

/// Run every waiting call, in turn (a call one of them makes in its turn
/// waits too). Only between calls: none is under way.
fn run_waiting() {
    debug_assert!(!busy());
    while let Some(next) = WAITING.with(|w| w.borrow_mut().pop_front()) {
        let _under_way = UnderWay::begin();
        next();
    }
}

/// Run `f` as the outermost call: after any calls still waiting from a call
/// that panicked, and before every call that waits for `f`.
fn run<R>(f: impl FnOnce() -> R) -> R {
    run_waiting();
    let result = {
        let _under_way = UnderWay::begin();
        f()
    };
    run_waiting();
    result
}

/// `f`'s answer now, or `None` (and `f` not run) when a call is under way.
/// For a call that can be made again later: Windows' re-add of the icon.
#[cfg(any(target_os = "windows", test))]
pub(super) fn try_call<R>(f: impl FnOnce() -> R) -> Option<R> {
    (!busy()).then(|| run(f))
}

/// Run `f` now, and return its error; or, when a call is under way, right
/// after that call, logging an error as `what`'s, and return `Ok`.
pub(super) fn call<T, E: Display>(
    what: &'static str,
    f: impl FnOnce() -> Result<T, E> + 'static,
) -> Result<(), E> {
    if busy() {
        let later = move || {
            if let Err(e) = f() {
                tracing::warn!("tray: {what}: {e}");
            }
        };
        WAITING.with(|w| w.borrow_mut().push_back(Box::new(later)));
        return Ok(());
    }
    run(f).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;
    use std::rc::Rc;

    /// A stand-in for `tray-icon`'s icon: a setter that holds the icon
    /// borrowed across a "Shell call", which may run anything.
    #[derive(Clone, Default)]
    struct Icon {
        tooltip: Rc<RefCell<String>>,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Icon {
        fn set_tooltip(&self, tooltip: &str, shell: impl FnOnce()) -> Result<(), Infallible> {
            let mut held = self.tooltip.borrow_mut();
            self.log.borrow_mut().push(format!("begin {tooltip}"));
            shell();
            *held = tooltip.to_owned();
            self.log.borrow_mut().push(format!("end {tooltip}"));
            Ok(())
        }
    }

    /// What #3119 found: app code a Shell call lets in that sets the tooltip
    /// borrows the icon a second time.
    #[test]
    fn a_call_made_during_a_call_borrows_twice_without_this() {
        let icon = Icon::default();
        let inner = icon.clone();
        let nested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            icon.set_tooltip("outer", || {
                let _ = inner.set_tooltip("app", || {});
            })
        }));
        assert!(nested.is_err(), "the RefCell refuses the second borrow");
    }

    /// Through [`call`] the app's change waits for the call under way, and
    /// then wins.
    #[test]
    fn a_call_made_during_a_call_runs_after_it() {
        let icon = Icon::default();
        let inner = icon.clone();
        let outer = icon.clone();
        let result = call("set_tooltip", move || {
            outer.set_tooltip("outer", || {
                let made = call("set_tooltip", move || inner.set_tooltip("app", || {}));
                assert!(made.is_ok());
            })
        });
        assert!(result.is_ok());
        assert_eq!(
            *icon.log.borrow(),
            ["begin outer", "end outer", "begin app", "end app"]
        );
        assert_eq!(*icon.tooltip.borrow(), "app");
        assert!(!busy());
    }

    /// A call that can wait for a later turn is not made at all while one is
    /// under way, and calls made by waiting calls wait too.
    #[test]
    fn try_call_does_not_run_during_a_call() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (l1, l2) = (Rc::clone(&log), Rc::clone(&log));
        let _ = call("outer", move || {
            assert_eq!(try_call(|| 1), None);
            let l3 = Rc::clone(&l1);
            let _ = call("second", move || {
                let _ = call("third", move || {
                    l3.borrow_mut().push("third");
                    Ok::<_, Infallible>(())
                });
                l1.borrow_mut().push("second");
                Ok::<_, Infallible>(())
            });
            l2.borrow_mut().push("outer");
            Ok::<_, Infallible>(())
        });
        assert_eq!(*log.borrow(), ["outer", "second", "third"]);
        assert_eq!(try_call(|| 2), Some(2));
    }

    /// A call that panics leaves the thread able to call again.
    #[test]
    fn a_panicking_call_ends_its_turn() {
        let panicked = std::panic::catch_unwind(|| {
            let _ = call("boom", || -> Result<(), Infallible> { panic!("boom") });
        });
        assert!(panicked.is_err());
        assert!(!busy());
        assert_eq!(try_call(|| 3), Some(3));
    }

    /// #3586: a call made during a call that panics still runs, and before
    /// the next call, which was made after it. At `e252278f` it ran after the
    /// next call and put the older tooltip back.
    #[test]
    fn what_waited_for_a_panicking_call_runs_before_the_next() {
        let icon = Icon::default();
        let (inner, outer) = (icon.clone(), icon.clone());
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = call("set_tooltip", move || -> Result<(), Infallible> {
                let _ = outer.set_tooltip("outer", || {
                    let _ = call("set_tooltip", move || inner.set_tooltip("app", || {}));
                });
                panic!("the Shell call fails")
            });
        }));
        assert!(panicked.is_err());
        assert!(!busy());
        assert_eq!(*icon.tooltip.borrow(), "outer", "the app's call waits");

        let next = icon.clone();
        assert!(call("set_tooltip", move || next.set_tooltip("next", || {})).is_ok());
        assert_eq!(
            *icon.log.borrow(),
            [
                "begin outer",
                "end outer",
                "begin app",
                "end app",
                "begin next",
                "end next"
            ]
        );
        assert_eq!(*icon.tooltip.borrow(), "next", "the newest call wins");
    }

    /// #3586: the same for a call that can wait for a later turn.
    #[test]
    fn try_call_runs_what_a_panicking_call_left_first() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let left = Rc::clone(&log);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = call("boom", move || -> Result<(), Infallible> {
                let _ = call("left", move || {
                    left.borrow_mut().push("left");
                    Ok::<_, Infallible>(())
                });
                panic!("boom")
            });
        }));
        assert!(panicked.is_err());
        assert!(log.borrow().is_empty());
        let mine = Rc::clone(&log);
        assert_eq!(try_call(move || mine.borrow_mut().push("try")), Some(()));
        assert_eq!(*log.borrow(), ["left", "try"]);
    }
}
