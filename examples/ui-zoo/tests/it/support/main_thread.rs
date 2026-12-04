//! A stand-in for the rinch runtime, as in rinch-rtc's own tests: a
//! registered main thread, and a dispatcher that parks main-thread work
//! (timers, tasks, peer callbacks) in a queue for the test thread to pump.
//!
//! The registration, the dispatcher and the queue are process-wide, and a
//! worker's event names no thread, while the section's state and each
//! peer's callbacks live on the thread that made them: a test pumping beside
//! another would run (and so lose) the other's work. So every test takes its
//! turn: [`init`] returns a [`MainThread`] the test holds for its whole body,
//! and makes the test thread a host of its own
//! ([`rinch_core::mark_host_thread`]), the main thread it was when each test
//! file was a program of its own.
//!
//! [`init`] also denies every device open (`rinch_av::testing`), for the
//! whole process: no test here may reach a real camera or microphone.

use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rinch_core::{mark_host_thread, register_main_thread, set_cross_thread_dispatcher};

type MainJob = Box<dyn FnOnce() + Send>;

static PUMP: Mutex<Vec<MainJob>> = Mutex::new(Vec::new());

fn dispatcher(f: MainJob) {
    PUMP.lock().unwrap().push(f);
}

/// A test's turn at the main-thread queue (see the module docs).
#[must_use = "hold it for the whole test: every test pumps the same queue"]
pub struct MainThread {
    _turn: MutexGuard<'static, ()>,
}

/// Make this thread the main thread, with an empty queue, devices denied and
/// peers bound to loopback, for as long as the returned turn is held.
pub fn init() -> MainThread {
    static TURN: Mutex<()> = Mutex::new(());
    static SETUP: Once = Once::new();
    // A test that failed still hands the turn on.
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    rinch_av::testing::deny_devices(true);
    SETUP.call_once(|| {
        register_main_thread();
        set_cross_thread_dispatcher(dispatcher);
    });
    mark_host_thread();
    rinch_rtc::testing::set_bind_addrs(&["127.0.0.1:0"]);
    // Whatever an earlier test left queued is for state that is gone: drop
    // it unrun, outside the lock (a drop may dispatch).
    let stale: Vec<MainJob> = PUMP.lock().unwrap().drain(..).collect();
    drop(stale);
    MainThread { _turn: turn }
}

/// Run everything queued for the main thread, including what that queues.
pub fn drain() {
    loop {
        let jobs: Vec<_> = PUMP.lock().unwrap().drain(..).collect();
        if jobs.is_empty() {
            return;
        }
        for job in jobs {
            job();
        }
    }
}

/// Pump until `cond` holds; fail naming `what` after 20 s.
pub fn pump_until(what: &str, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        drain();
        if cond() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(2));
    }
}
