//! A window the Windows touchpad's DirectManipulation could not be set up
//! for is forgotten when the shell drops it (#3686), so a later window that
//! Windows gives the same handle is set up afresh instead of keeping wheel
//! messages. The DirectManipulation calls themselves need Windows; this is
//! the bookkeeping and the shell's drop that clears it.

use super::fake_os_window::FakeOsWindow;
use super::touchpad_failures;
use crate::shell::event_host::test_host::over_host_window;
use crate::shell::event_host::{ask_event_thread, on_event_thread};
use crate::shell::window::WinitWindow;
use winit::window::WindowId;

// The bookkeeping is the event thread's.
fn failed(id: WindowId) -> bool {
    ask_event_thread(move |_| touchpad_failures::failed(id)).expect("the event thread runs")
}

fn note_failed(id: WindowId) {
    on_event_thread(move |_| touchpad_failures::note_failed(id));
}

fn forget(id: WindowId) {
    on_event_thread(move |_| touchpad_failures::forget(id));
}

fn window() -> WinitWindow {
    FakeOsWindow::new(1.0, (200, 100)).into_window()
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

over_host_window! {
    dropping_a_window_forgets_that_its_setup_failed,
    dropping_one_window_keeps_the_others_failures,
    a_failure_noted_twice_is_forgotten_at_once,
}
