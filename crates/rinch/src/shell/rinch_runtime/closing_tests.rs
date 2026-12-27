//! When a closed window goes, by what its presenter thread does.

use std::cell::Cell;
use std::rc::Rc;

use super::*;

/// Counts its drops.
struct Window(Rc<Cell<u32>>);

impl Drop for Window {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

type End = crate::shell::presenter::EndIt;

fn closing(since: Instant) -> (Closing<Window>, End, Rc<Cell<u32>>) {
    let (presenter, end) = StoppingPresenter::led();
    let gone = Rc::new(Cell::new(0));
    let closing = Closing {
        handle: 7,
        window: Window(gone.clone()),
        presenter,
        since,
        device: None,
    };
    (closing, end, gone)
}

#[test]
fn a_window_goes_once_its_presenter_has_ended() {
    let now = Instant::now();
    let ((a, end_a, a_gone), (b, _end_b, b_gone)) = (closing(now), closing(now));
    let mut list = vec![a, b];
    let_go(take_due(&mut list, now));
    assert_eq!((list.len(), a_gone.get()), (2, 0));
    end_a(None);
    let_go(take_due(&mut list, now));
    assert_eq!((list.len(), a_gone.get(), b_gone.get()), (1, 1, 0));
}

/// The surface of a thread that never ends is in use for good, and so its
/// window is not destroyed.
#[test]
fn the_window_of_a_stuck_presenter_is_leaked() {
    let now = Instant::now();
    let (a, _end, gone) = closing(now);
    let mut list = vec![a];
    let just_before = now + PRESENTER_LIMIT - Duration::from_millis(1);
    assert!(take_due(&mut list, just_before).is_empty());
    let due = take_due(&mut list, now + PRESENTER_LIMIT);
    assert!(list.is_empty(), "nothing waits for it any more");
    let_go(due);
    assert_eq!(gone.get(), 0);
}

/// Every window that is due goes before a presenter's panic goes on.
#[test]
fn a_panic_leaves_no_window_behind() {
    let now = Instant::now();
    let ((a, end_a, a_gone), (b, end_b, b_gone)) = (closing(now), closing(now));
    end_a(Some(Box::new("it broke")));
    end_b(None);
    let due = take_due(&mut vec![a, b], now);
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        go_on_with_panics(let_go(due));
    }));
    assert_eq!(
        *panic.unwrap_err().downcast::<&str>().unwrap(),
        "it broke",
        "the payload"
    );
    assert_eq!((a_gone.get(), b_gone.get()), (1, 1));
}
