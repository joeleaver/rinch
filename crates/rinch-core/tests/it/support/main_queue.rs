//! Exclusive use of the process-wide main-thread queue, for the tests of this
//! program that queue untargeted work or drain it.
//!
//! The queue (`MAIN_QUEUE` in `rinch_core::reactive::main_thread`) is one per
//! process, and an untargeted entry (a worker's closure, a write to a signal of
//! a thread that hosts no app, anything queued while no host is registered) is
//! run by whichever thread drains next: the main thread, a host thread, or here,
//! where no main thread is ever registered, any thread. So a test that queues
//! one and drains it, or asserts what is pending, could have its entry run by
//! another test's drain, or run another test's entry itself. Each such test
//! holds [`exclusive`] for its whole body. The tests that touch no queue run
//! beside them, as before.
//!
//! Every test that calls `drain_main_callbacks`, `clear_main_callbacks` or
//! `main_callbacks_pending`, or queues an untargeted entry
//! (`queue_main_callback` / `dispatch_main_callback` off a host thread, a
//! `Signal::send` from a worker), must hold it. The tests that need a fresh
//! process for other reasons (a registered main thread, a dispatcher, no task
//! scheduler) are programs of their own, beside this one.

use std::sync::{Mutex, MutexGuard};

static QUEUE: Mutex<()> = Mutex::new(());

/// Take the queue for this test, and start it empty, as a program of its own
/// would: entries an earlier holder left untargeted are dropped unrun (on this
/// thread, so entries targeted at another thread's tag stay theirs).
///
/// A holder that panicked poisons the lock; the queue is still usable, so the
/// next holder reads through the poison rather than failing too.
pub fn exclusive() -> MutexGuard<'static, ()> {
    let guard = QUEUE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    rinch_core::clear_main_callbacks();
    guard
}
