//! A window the Windows touchpad's DirectManipulation could not be set up
//! for is forgotten when the shell drops it (#3686), so a later window that
//! Windows gives the same handle is set up afresh instead of keeping wheel
//! messages. The DirectManipulation calls themselves need Windows; this is
//! the bookkeeping and the shell's drop that clears it.

use super::fake_os_window::FakeOsWindow;
use super::touchpad_failures::{failed, forget, note_failed};
use crate::shell::window::WinitWindow;

fn window() -> WinitWindow {
    WinitWindow::new(Box::new(FakeOsWindow::new(1.0, (200, 100))))
}

#[test]
fn dropping_a_window_forgets_that_its_setup_failed() {
    let window = window();
    let id = window.window.id();
    note_failed(id);
    // Positive control: the failure is remembered while the window lives,
    // so `ensure` does not try it on every event.
    assert!(failed(id));
    drop(window);
    // A new window with this id (a reused handle) is tried again.
    assert!(!failed(id), "the closed window's failure outlived it");
}

#[test]
fn dropping_one_window_keeps_the_others_failures() {
    let (first, second) = (window(), window());
    let (a, b) = (first.window.id(), second.window.id());
    assert_ne!(a, b);
    note_failed(a);
    note_failed(b);
    drop(first);
    assert!(!failed(a));
    assert!(failed(b), "another window's failure was forgotten with it");
    drop(second);
    assert!(!failed(b));
}

#[test]
fn a_failure_noted_twice_is_forgotten_at_once() {
    let window = window();
    let id = window.window.id();
    note_failed(id);
    note_failed(id);
    forget(id);
    assert!(!failed(id));
}
