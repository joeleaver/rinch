//! The real windows of presenter threads that do not end.

use super::test_host::{TestHost, os_window};
use super::test_window::{TestWindow, take};
use super::*;
use crate::shell::presenter::{Mailbox, StoppingPresenter};

/// A presenter the driver holds uses the surface of a window the interface has
/// given up on: the real window is not destroyed, neither by a close nor by
/// the end of the program. One whose presenter has ended is, and it stays
/// where it is until then.
#[test]
fn the_window_of_a_stuck_presenter_is_not_destroyed() {
    for (stuck, closed) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut host = TestHost::start();
        let real = TestWindow::default();
        let calls = real.calls.clone();
        let window = os_window(Box::new(real));
        let id = window.id();
        let (stopping, end) = StoppingPresenter::led();
        let reports = stopping.reports().clone();
        on_event_thread(move |side| {
            let host = &mut *side.host;
            let mailbox = std::sync::Arc::new(Mailbox::default());
            let window = host.windows.get(&id).map(|w| &**w);
            host.presenters.start_with(id, window, &mailbox, reports);
            // The interface has it stopped, then waits for its end.
            host.presenters.stop(id, &mailbox);
        });
        let end = if stuck {
            Some(end)
        } else {
            end(None);
            None
        };
        if closed {
            drop(window);
        } else {
            // As `rinch_runtime/closing.rs` gives up.
            std::mem::forget(window);
        }
        host.end();
        let dropped = take(&calls).contains(&"drop");
        assert_eq!(dropped, !stuck, "stuck {stuck}, closed {closed}");
        drop(end);
    }
}
