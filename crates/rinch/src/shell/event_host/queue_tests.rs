//! The queue between the interface thread and the event thread, over two real
//! threads.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use super::{
    EventHost, EventSide, LoopGone, Queue, Role, ask_event_thread, on_event_thread, set_role,
};

/// The calling thread's role for a test, put back when it ends.
struct As;

impl As {
    fn role(role: Role) -> Self {
        set_role(role);
        As
    }
}

impl Drop for As {
    fn drop(&mut self) {
        set_role(Role::OneThread);
    }
}

fn run(queue: &Queue) -> bool {
    let mut host = EventHost::default();
    #[cfg(feature = "windowing")]
    let all = queue.run(&mut EventSide::new(&mut host, None));
    #[cfg(not(feature = "windowing"))]
    let all = queue.run(&mut EventSide::new(&mut host));
    all
}

/// With one thread, both run in place, before the call returns.
#[test]
fn one_thread_runs_everything_at_once() {
    let here = std::thread::current().id();
    let log = Arc::new(Mutex::new(Vec::new()));
    let sent = log.clone();
    on_event_thread(move |_| {
        sent.lock().unwrap().push("posted");
        assert_eq!(std::thread::current().id(), here);
    });
    assert_eq!(*log.lock().unwrap(), ["posted"], "before the call returned");
    assert_eq!(
        ask_event_thread(|_| std::thread::current().id()),
        Ok(here),
        "answered in place"
    );
}

/// The interface's posts wait for the event thread, which runs them in order,
/// the round trip after everything posted before it.
#[test]
fn posts_and_questions_keep_their_order() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let (made, queue) = mpsc::channel();
    let (woken, wake) = mpsc::channel();
    let events = std::thread::spawn(move || {
        let queue = Queue::new(move || woken.send(()).unwrap());
        made.send(queue).unwrap();
        // Three posts and a question: nothing has run until all are there.
        for _ in 0..4 {
            wake.recv().unwrap();
        }
        let waiting = queue.len();
        run(queue);
        (std::thread::current().id(), waiting)
    });
    let queue: &'static Queue = queue.recv().unwrap();
    let _role = As::role(Role::Interface(queue));
    for n in 1..=3 {
        let log = log.clone();
        on_event_thread(move |_| log.lock().unwrap().push(n));
    }
    assert!(log.lock().unwrap().is_empty(), "posting does not wait");
    let seen = log.clone();
    let (answered_on, seen) =
        ask_event_thread(move |_| (std::thread::current().id(), seen.lock().unwrap().clone()))
            .expect("the event thread answers");
    assert_eq!(seen, [1, 2, 3], "the question came after the posts");
    let (event_thread, waiting) = events.join().unwrap();
    assert_eq!(answered_on, event_thread);
    assert_eq!(waiting, 4);
}

/// What a closure sends while the queue runs is run too, not left for a wake
/// that was already taken.
#[test]
fn a_closure_queued_while_the_queue_runs_is_run() {
    let queue = Queue::new(|| {});
    let ran = Arc::new(Mutex::new(false));
    let inner = ran.clone();
    queue.post(move |_| queue.post(move |_| *inner.lock().unwrap() = true));
    run(queue);
    assert!(*ran.lock().unwrap());
    assert_eq!(queue.len(), 0);
}

/// Everything asked once the loop is gone answers so at once, and a post is
/// dropped where it is made.
#[test]
fn nothing_waits_for_a_loop_that_is_gone() {
    let (made, queue) = mpsc::channel();
    std::thread::spawn(move || {
        let queue = Queue::new(|| {});
        queue.close();
        made.send(queue).unwrap();
    })
    .join()
    .unwrap();
    let _role = As::role(Role::Interface(queue.recv().unwrap()));
    assert_eq!(ask_event_thread(|_| 7), Err(LoopGone));
    let held = Arc::new(());
    let sent = held.clone();
    on_event_thread(move |_| drop(sent));
    assert_eq!(Arc::strong_count(&held), 1, "dropped, not kept");
}

/// A question already waiting when the loop ends is answered, instead of
/// waiting for ever: nothing the interface drops at its end can hang.
#[test]
fn a_question_in_flight_ends_with_the_loop() {
    let (made, queue) = mpsc::channel();
    let (woken, wake) = mpsc::channel();
    let events = std::thread::spawn(move || {
        let queue = Queue::new(move || woken.send(()).unwrap());
        made.send(queue).unwrap();
        // The question is there; the loop ends without running it.
        wake.recv().unwrap();
        queue.close();
    });
    let _role = As::role(Role::Interface(queue.recv().unwrap()));
    assert_eq!(ask_event_thread(|_| 7), Err(LoopGone));
    events.join().unwrap();
}

/// The event thread may not wait for its own queue: a debug build says so.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "the event thread asked itself")]
fn the_event_thread_may_not_ask() {
    let _role = As::role(Role::Event);
    let _ = ask_event_thread(|_| ());
}

/// Its own posts run in place, in the order of its own calls.
#[test]
fn the_event_threads_own_posts_run_in_place() {
    let _role = As::role(Role::Event);
    let ran = Arc::new(Mutex::new(false));
    let inner = ran.clone();
    on_event_thread(move |_| *inner.lock().unwrap() = true);
    assert!(*ran.lock().unwrap());
}

/// A command that panics takes the event thread's loop with it: who waits
/// behind it, and who asks later, is answered and does not hang.
#[test]
fn a_command_that_panics_closes_the_queue() {
    let (made, queue) = mpsc::channel();
    let (woken, wake) = mpsc::channel();
    let events = std::thread::spawn(move || {
        let queue = Queue::new(move || {
            let _ = woken.send(());
        });
        made.send(queue).unwrap();
        // The panic and the question behind it.
        for _ in 0..2 {
            wake.recv().unwrap();
        }
        run(queue);
    });
    let queue: &'static Queue = queue.recv().unwrap();
    let _role = As::role(Role::Interface(queue));
    on_event_thread(|_| panic!("expected by this test"));
    assert_eq!(ask_event_thread(|_| 1), Err(LoopGone), "behind it");
    assert!(events.join().is_err(), "the panic is not swallowed");
    assert_eq!(ask_event_thread(|_| 2), Err(LoopGone), "after it");
}

/// winit takes a closed popup down only when the loop's iteration ends, and a
/// popup made before that is a protocol error. So what is queued after a
/// popup's close waits for the next iteration, which is asked for.
#[cfg(feature = "windowing")]
#[test]
fn nothing_runs_between_a_popups_close_and_the_next_iteration() {
    use super::test_window::TestWindow;
    use winit::window::{Window, WindowType};
    for (kind, waits) in [(WindowType::Popup, true), (WindowType::Window, false)] {
        let (woken, wakes) = mpsc::channel();
        let queue = Queue::new(move || woken.send(()).unwrap());
        let mut host = EventHost::default();
        let mut window = TestWindow::default();
        window.kind = kind;
        let window: Box<dyn Window> = Box::new(window);
        let id = window.id();
        host.windows.insert(id, window);
        let log = Arc::new(Mutex::new(Vec::new()));
        let made = log.clone();
        queue.post(move |side| side.host.remove_window(id));
        queue.post(move |_| made.lock().unwrap().push("made"));
        while wakes.try_recv().is_ok() {}
        let all = queue.run(&mut EventSide::new(&mut host, None));
        assert_eq!(all, !waits, "{kind:?}");
        assert_eq!(log.lock().unwrap().is_empty(), waits, "{kind:?}");
        assert_eq!(
            wakes.try_recv().is_ok(),
            waits,
            "{kind:?}: the next is asked for"
        );
        assert!(queue.run(&mut EventSide::new(&mut host, None)));
        assert_eq!(*log.lock().unwrap(), ["made"], "{kind:?}: once");
    }
}
