//! [`HostThread`]: a closure sent back to the thread that is waiting for it
//! (issue #3146).

use super::main_thread::{current_thread_tag, dispatch_main_callback_for, is_host_tag};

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
    /// The host thread's tag; `0` (any other thread) routes to whichever
    /// host drains first, as `dispatch_main_callback` does.
    tag: u32,
}

impl HostThread {
    /// The current thread, if it is a [host thread](crate::mark_host_thread).
    /// Any other thread (the app's main thread, a worker) answers the
    /// unrouted `HostThread`, whose closures run on whichever host drains
    /// first, as [`dispatch_main_callback`](crate::dispatch_main_callback)'s
    /// do: a worker never drains the queue, so a closure routed to it would
    /// never run (signal writes are routed the same way).
    pub fn current() -> Self {
        let tag = current_thread_tag();
        Self {
            tag: if is_host_tag(tag) { tag } else { 0 },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_that_made_a_signal_is_not_sent_back_to() {
        let (taken, tag) = std::thread::spawn(|| {
            // Its first signal gives the worker a thread tag.
            let _signal = crate::Signal::new(0);
            (HostThread::current(), current_thread_tag())
        })
        .join()
        .unwrap();
        assert_ne!(tag, 0, "the worker has a tag");
        assert_eq!(taken, HostThread { tag: 0 }, "but drains nothing: unrouted");
    }

    #[test]
    fn a_host_thread_is_sent_back_to() {
        std::thread::spawn(|| {
            crate::mark_host_thread();
            let taken = HostThread::current();
            assert_ne!(taken.tag, 0);
            assert_eq!(taken.tag, current_thread_tag());
        })
        .join()
        .unwrap();
    }
}
