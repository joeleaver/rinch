//! Close requests the interface has not answered: when a second one says the
//! interface is stuck.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use winit::window::WindowId;

use crate::shell::event_host::dialogs::Dialogs;

/// How long after an unanswered request a second one means the interface is
/// unresponsive.
pub(super) const PATIENCE: Duration = Duration::from_secs(5);

/// The time of each window's first unanswered request.
#[derive(Default)]
pub(super) struct Closes(Mutex<HashMap<WindowId, Instant>>);

impl Closes {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<WindowId, Instant>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `window` was asked to close at `now`. Answers whether the interface is
    /// to be called unresponsive: never while a dialog blocks it, and its
    /// patience starts again when one closes.
    pub(super) fn requested(&self, window: WindowId, now: Instant, dialogs: Dialogs) -> bool {
        if dialogs.are_open() {
            return false;
        }
        let mut asked = self.lock();
        let first = asked.entry(window).or_insert(now);
        *first = (*first).max(dialogs.closed().unwrap_or(*first));
        let first = *first;
        now.saturating_duration_since(first) >= PATIENCE
    }

    /// The interface has handled a request to close `window`.
    pub(super) fn answered(&self, window: WindowId) {
        self.lock().remove(&window);
    }

    /// Whether the request to close `window` is still unanswered.
    pub(super) fn is_waiting(&self, window: WindowId) -> bool {
        self.lock().contains_key(&window)
    }

    /// The app chose to wait at `now`: patience starts again for every
    /// window still unanswered.
    pub(super) fn wait_on(&self, now: Instant) {
        self.lock().values_mut().for_each(|first| *first = now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: WindowId = WindowId::from_raw(1);
    const B: WindowId = WindowId::from_raw(2);
    const NONE: Dialogs = Dialogs::none();

    #[test]
    fn a_second_request_counts_from_the_first_unanswered_one() {
        let (closes, t) = (Closes::default(), Instant::now());
        assert!(!closes.requested(A, t, NONE));
        assert!(!closes.requested(A, t + PATIENCE - Duration::from_millis(1), NONE));
        assert!(!closes.requested(B, t + PATIENCE, NONE), "another window's");
        assert!(closes.requested(A, t + PATIENCE, NONE));
    }

    #[test]
    fn an_answer_and_a_wait_start_it_again() {
        let (closes, t) = (Closes::default(), Instant::now());
        closes.requested(A, t, NONE);
        closes.answered(A);
        assert!(!closes.requested(A, t + PATIENCE, NONE));
        closes.wait_on(t + 2 * PATIENCE);
        assert!(!closes.requested(A, t + 2 * PATIENCE, NONE));
        assert!(closes.requested(A, t + 3 * PATIENCE, NONE));
    }

    /// #3893: an interface that waits for the user in a dialog is not stuck,
    /// however often its window is asked to close; nor is it at once after.
    #[test]
    fn a_blocking_dialog_is_not_counted() {
        let (closes, t) = (Closes::default(), Instant::now());
        let mut dialogs = NONE;
        dialogs.opened();
        // The request whose handler shows the dialog.
        assert!(!closes.requested(A, t, NONE));
        assert!(!closes.requested(A, t + 2 * PATIENCE, dialogs));
        dialogs.closed_at(t + 3 * PATIENCE);
        assert!(!closes.requested(A, t + 3 * PATIENCE, dialogs));
        assert!(!closes.requested(B, t + 3 * PATIENCE, dialogs));
        assert!(closes.requested(A, t + 4 * PATIENCE, dialogs));
        assert!(closes.requested(B, t + 4 * PATIENCE, dialogs));
    }
}
