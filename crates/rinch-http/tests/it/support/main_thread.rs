//! A stand-in for the rinch runtime: a registered main thread, and a
//! cross-thread dispatcher that queues closures for the test thread to pump.
//!
//! Native `fetch` parks the callback main-thread-side and dispatches only the
//! result back. The registration, the dispatcher and the queue are
//! process-wide, and a dispatched result names no thread, while the parked
//! callbacks live on the thread that called `fetch`: a test pumping beside
//! another could run (and so drop) the other's completion. So a test that pumps
//! takes its turn: [`init`] returns a [`MainThread`] the test holds for its
//! whole body, and makes the test thread a host of its own
//! ([`rinch_core::mark_host_thread`]), the main thread it was when each test
//! file was a program of its own.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, Once, PoisonError};

use rinch_core::{mark_host_thread, register_main_thread, set_cross_thread_dispatcher};

/// A closure the (simulated) runtime must run on the main thread.
pub type Job = Box<dyn FnOnce() + Send>;

/// Closures the (simulated) runtime must run on the main thread.
static QUEUE: Mutex<VecDeque<Job>> = Mutex::new(VecDeque::new());

/// The queue the test thread pumps.
pub fn queue() -> &'static Mutex<VecDeque<Job>> {
    &QUEUE
}

fn dispatcher(f: Job) {
    queue().lock().unwrap().push_back(f);
}

/// A test's turn at the main-thread queue (see the module docs).
#[must_use = "hold it for the whole test: every test pumps the same queue"]
pub struct MainThread {
    _turn: MutexGuard<'static, ()>,
}

/// Make this test thread the main thread, with an empty queue, for as long as
/// the returned turn is held.
pub fn init() -> MainThread {
    static TURN: Mutex<()> = Mutex::new(());
    static SETUP: Once = Once::new();
    // A test that failed still hands the turn on.
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    // A registered main thread, so a worker's result is dispatched rather than
    // run on the worker; which thread it is does not matter once the test
    // thread is a host.
    SETUP.call_once(|| {
        register_main_thread();
        set_cross_thread_dispatcher(dispatcher);
    });
    mark_host_thread();
    // Whatever an earlier test left queued is for callbacks that are gone:
    // drop it unrun, outside the lock (a capture's drop may dispatch).
    let stale: Vec<Job> = queue().lock().unwrap().drain(..).collect();
    drop(stale);
    MainThread { _turn: turn }
}
