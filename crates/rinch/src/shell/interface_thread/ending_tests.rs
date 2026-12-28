//! What happens to a program whose interface does not answer a close request
//! (#3893).

use std::sync::mpsc::{Receiver, channel};

use super::*;
use crate::shell::interface_thread::closes::PATIENCE;

const LONG: Duration = Duration::from_secs(60);
const WINDOW: WindowId = WindowId::from_raw(1);

/// A watch, and what hears of the process's end.
fn watch(handler: Option<Handler>) -> (Arc<Watch>, Receiver<()>) {
    let (exit, exited) = channel();
    let exit = Mutex::new(exit);
    let watch = Watch::new(handler, move || {
        let _ = exit.lock().unwrap().send(());
    });
    (watch, exited)
}

fn close_twice(watch: &Arc<Watch>, dialogs: Dialogs) {
    let now = Instant::now();
    watch.close_requested(WINDOW, now, dialogs);
    watch.close_requested(WINDOW, now + PATIENCE, dialogs);
}

#[test]
fn a_second_request_ends_the_process_unless_the_app_says_otherwise() {
    let (watch, exited) = watch(None);
    close_twice(&watch, Dialogs::none());
    exited.recv_timeout(LONG).expect("the process ends");
}

/// The handler runs apart from the thread that asks, which goes on.
#[test]
fn the_apps_handler_decides_and_holds_nobody_up() {
    let (asked, was_asked) = channel();
    let (answer, answers) = channel();
    let (watch, exited) = watch(Some(Box::new(move || {
        asked.send(std::thread::current().id()).unwrap();
        answers.recv().unwrap()
    })));
    close_twice(&watch, Dialogs::none());
    let there = was_asked.recv_timeout(LONG).expect("the app is asked");
    assert_ne!(there, std::thread::current().id());
    // It is asked once at a time.
    watch.close_requested(WINDOW, Instant::now() + 2 * PATIENCE, Dialogs::none());
    answer.send(Unresponsive::Wait).unwrap();
    while watch.asking.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(was_asked.try_recv().is_err(), "asked twice");
    assert!(exited.try_recv().is_err(), "ended though told to wait");

    watch.close_requested(WINDOW, Instant::now() + 2 * PATIENCE, Dialogs::none());
    was_asked.recv_timeout(LONG).expect("asked again");
    answer.send(Unresponsive::Exit).unwrap();
    exited.recv_timeout(LONG).expect("the process ends");
}

/// An interface that came back while the app thought is not killed.
#[test]
fn an_exit_that_comes_too_late_is_dropped() {
    let (asked, was_asked) = channel();
    let (answer, answers) = channel();
    let (watch, exited) = watch(Some(Box::new(move || {
        asked.send(()).unwrap();
        answers.recv().unwrap()
    })));
    close_twice(&watch, Dialogs::none());
    was_asked.recv_timeout(LONG).expect("the app is asked");
    watch.closes.answered(WINDOW);
    answer.send(Unresponsive::Exit).unwrap();
    while watch.asking.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(exited.try_recv().is_err(), "an interface that is well");
}

#[test]
fn a_handler_that_panics_ends_the_process() {
    let (watch, exited) = watch(Some(Box::new(|| panic!("the test's own panic"))));
    close_twice(&watch, Dialogs::none());
    exited.recv_timeout(LONG).expect("the process ends");
}

#[test]
fn nobody_is_asked_while_a_dialog_blocks_the_interface() {
    let (watch, exited) = watch(None);
    let mut dialogs = Dialogs::none();
    dialogs.opened();
    close_twice(&watch, dialogs);
    assert!(!watch.asking.load(Ordering::Acquire));
    assert!(exited.try_recv().is_err());
}
