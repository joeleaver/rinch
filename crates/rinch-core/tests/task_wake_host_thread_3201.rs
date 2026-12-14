//! **A program of its own**: it needs no task scheduler installed (the `it`
//! program's `task_1767` installs one, process-wide), and it asks what is
//! queued for a second host thread, which no other test's untargeted entry
//! may answer.
//!
//! A task woken from a worker is polled on the host thread that spawned it
//! (issue #3201): its table is that thread's. Queued for no thread, as it was,
//! another host thread (a test binary's other `TestApp`) could take the poll,
//! find no such task there, and the task never ran again.

use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

use rinch_core::reactive::{drain_main_callbacks, main_callbacks_pending, mark_host_thread};
use rinch_core::task::spawn_local;

#[test]
fn a_task_woken_from_a_worker_is_polled_on_its_own_host_thread() {
    std::thread::spawn(|| {
        mark_host_thread();
        let slot: Arc<Mutex<Option<Waker>>> = Arc::default();
        let s = slot.clone();
        let mut polls = 0;
        let handle = spawn_local(std::future::poll_fn(move |cx| {
            polls += 1;
            if polls == 1 {
                *s.lock().unwrap() = Some(cx.waker().clone());
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        }));
        drain_main_callbacks();
        let waker = slot.lock().unwrap().take().expect("the first poll ran");
        std::thread::spawn(move || waker.wake()).join().unwrap();

        let another_host_sees_it = std::thread::spawn(|| {
            mark_host_thread();
            main_callbacks_pending()
        })
        .join()
        .unwrap();
        assert!(!another_host_sees_it, "the poll is not another host's");
        assert!(main_callbacks_pending(), "it is this thread's");
        drain_main_callbacks();
        assert!(handle.is_finished(), "polled here, to the end");
    })
    .join()
    .unwrap();
}
