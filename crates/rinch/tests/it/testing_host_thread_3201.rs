//! #3201: a worker's answer sent through a `HostThread` taken on the test's
//! thread runs in that test's turn, never in another `TestApp`'s, where
//! reading the starting test's signals panicked as freed signals and a
//! resumed callback was not found.

use std::sync::mpsc;

use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_core::{park_main_callback, resume_main_callback};

/// The issue's scenario: test A's worker answers while test B's app takes
/// turns. With `run_on_main_thread` B's turn could run A's closure, on B's
/// thread, and panic reading A's signal.
#[test]
fn a_workers_answer_runs_in_its_own_tests_turn() {
    let (answered, answered_rx) = mpsc::channel::<()>();
    let (b_settled, b_settled_rx) = mpsc::channel::<()>();
    let a = std::thread::spawn(move || {
        let status = Signal::new(String::from("idle"));
        let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
            rsx! { p { id: "status", {move || status.get()} } }
        });
        let home = HostThread::current();
        std::thread::spawn(move || {
            home.run(move || {
                // A read, then a write, of this test's signal.
                let was = status.get();
                status.set(format!("{was} -> done"));
            })
        })
        .join()
        .unwrap();
        answered.send(()).unwrap();
        // B's app takes its turns with A's answer queued.
        b_settled_rx.recv().unwrap();
        app.settle();
        app.text("#status")
    });
    answered_rx.recv().unwrap();
    let mut b = TestApp::mount(|__scope: &mut RenderScope| rsx! { p { "b" } });
    b.settle();
    b_settled.send(()).unwrap();
    assert_eq!(a.join().unwrap(), "idle -> done", "A's turn ran its answer");
}

/// A callback parked on the test's thread and resumed by a worker through
/// the `HostThread`, the `park_main_callback` shape apps hop back with, while
/// another test's app takes a turn.
#[test]
fn a_parked_callback_is_resumed_on_the_thread_that_parked_it() {
    let label = Signal::new(String::new());
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! { p { id: "label", {move || label.get()} } }
    });
    let id = park_main_callback::<String>(move |body| label.set(body));
    let home = HostThread::current();
    std::thread::spawn(move || home.run(move || resume_main_callback(id, String::from("fetched"))))
        .join()
        .unwrap();
    assert_eq!(app.text("#label"), "", "nothing runs before a turn");
    // Another test's app takes a turn first: the resume is not its to run
    // (run there, it found nothing parked, and the answer was lost).
    std::thread::spawn(|| TestApp::mount(|__scope: &mut RenderScope| rsx! { p {} }).settle())
        .join()
        .unwrap();
    app.settle();
    assert_eq!(app.text("#label"), "fetched");
}
