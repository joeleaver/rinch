//! [`HostThread`]: a closure sent back to the thread that is waiting for it
//! (issue #3146).

use super::main_thread::{current_thread_tag, dispatch_main_callback_for};

/// The host thread this was taken on: where a closure
/// [`dispatch`](Self::dispatch)ed through it runs, from any thread.
///
/// [`dispatch_main_callback`](crate::dispatch_main_callback) queues a closure
/// for whichever host drains first. That is the main thread in an app, but a
/// test binary has a host per test thread (`rinch::testing::TestApp`,
/// [`mark_host_thread`](crate::mark_host_thread)), and there a worker's
/// closure can run on another test's thread. Take a `HostThread` on the thread
/// that started the work, hand it to the worker, and the worker's answer comes
/// back to that thread, as a [`Signal::send`](crate::Signal::send) to one of
/// its signals does.
///
/// ```ignore
/// let home = rinch_core::HostThread::current();
/// std::thread::spawn(move || {
///     let answer = slow_work();
///     home.dispatch(Box::new(move || show(answer)));
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostThread {
    /// The thread's tag; `0` (a thread that never had one) routes to
    /// whichever host drains first, as `dispatch_main_callback` does.
    tag: u32,
}

impl HostThread {
    /// The current thread.
    pub fn current() -> Self {
        Self {
            tag: current_thread_tag(),
        }
    }

    /// Queue `f` to run on this thread, at its next drain of the main-thread
    /// callbacks, in one batch, as
    /// [`dispatch_main_callback`](crate::dispatch_main_callback) does. Never
    /// runs `f` inline, even when called on that thread.
    pub fn dispatch(self, f: Box<dyn FnOnce() + Send>) {
        dispatch_main_callback_for(self.tag, f);
    }
}
