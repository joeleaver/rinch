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
        popup_of: None,
        window: Window(gone.clone()),
        presenter: Some(presenter),
        since,
        given_up: false,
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

/// Popups go in the order they closed in, whichever thread ends first, and
/// their window after them, though it had no presenter thread at all.
#[test]
fn popups_go_in_their_order_and_before_their_window() {
    let now = Instant::now();
    let ((mut sub, end_sub, sub_gone), (mut menu, end_menu, menu_gone), (mut bar, _, bar_gone)) =
        (closing(now), closing(now), closing(now));
    (sub.handle, sub.popup_of) = (3, Some(2));
    (menu.handle, menu.popup_of) = (2, Some(1));
    (bar.handle, bar.presenter) = (1, None);
    let mut list = vec![sub, menu];
    assert!(any_goes_before(&list, 1, false), "the bar waits");
    assert!(!any_goes_before(&list, 9, false), "another window does not");
    assert!(any_goes_before(&list, 9, true), "another popup does");
    list.push(bar);
    let gone = || (sub_gone.get(), menu_gone.get(), bar_gone.get());
    end_menu(None);
    let_go(take_due(&mut list, now));
    assert_eq!((list.len(), gone()), (3, (0, 0, 0)));
    assert_eq!(old_popups_in(&list), OldPopups::Going);
    end_sub(None);
    let due = take_due(&mut list, now);
    let order: Vec<u64> = due.iter().map(|(c, _)| c.handle).collect();
    assert_eq!(order, [3, 2, 1]);
    let_go(due);
    assert_eq!(gone(), (1, 1, 1));
    assert_eq!(old_popups_in(&list), OldPopups::Gone);
}

/// A popup whose thread is stuck stays, and is let go when that ends after
/// all; its window is leaked in time. At the app's end the popup is too.
#[test]
fn a_stuck_popup_goes_when_its_thread_ends_at_last() {
    let now = Instant::now();
    for ends in [true, false] {
        let ((mut popup, end, gone), (mut parent, _, parent_gone)) = (closing(now), closing(now));
        (popup.handle, popup.popup_of) = (8, Some(7));
        parent.presenter = None;
        let mut list = vec![popup, parent];
        let due = take_due(&mut list, now + PRESENTER_LIMIT);
        assert_eq!(due.len(), 1);
        assert_eq!((due[0].0.handle, due[0].1), (7, Fate::Leaked));
        let_go(due);
        assert_eq!((list.len(), parent_gone.get()), (1, 0));
        assert_eq!(old_popups_in(&list), OldPopups::Stuck);
        if ends {
            end(None);
        }
        let_go(take_all(&mut list));
        assert_eq!(gone.get(), u32::from(ends));
    }
}

/// A window leaked for its stuck popup alone: the panic its own thread ended
/// with goes on all the same.
#[test]
fn the_panic_of_a_leaked_windows_thread_is_told() {
    let now = Instant::now();
    let ((mut popup, _end, _), (parent, end_parent, parent_gone)) = (closing(now), closing(now));
    (popup.handle, popup.popup_of) = (8, Some(7));
    end_parent(Some(Box::new("it broke")));
    let mut list = vec![popup, parent];
    let ended = let_go(take_due(&mut list, now + PRESENTER_LIMIT));
    assert_eq!((list.len(), parent_gone.get()), (1, 0), "leaked");
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        go_on_with_panics(ended);
    }));
    assert_eq!(*panic.unwrap_err().downcast::<&str>().unwrap(), "it broke");
}
