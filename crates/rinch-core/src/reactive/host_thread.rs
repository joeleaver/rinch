//! [`HostThread`]: a closure sent back to the thread that is waiting for it
//! (issues #3146, #3201).

use super::main_thread::{
    call_wakers, current_host_serial, current_thread_tag, dispatch_main_callback,
    dispatch_main_callback_to, host_serial, is_host_tag, is_main_host, is_main_thread, live_hosts,
    queue_for_main,
};

/// The interface thread this was taken on: where a closure
/// [`run`](Self::run) (or [`dispatch`](Self::dispatch)) sends runs, from any
/// thread.
///
/// [`run_on_main_thread`](crate::run_on_main_thread) and
/// [`dispatch_main_callback`], called on a
/// worker, queue a closure for the **main** interface thread. That is the
/// thread that started the work in an app with one, but a process may have
/// several ([`mark_host_thread`](crate::mark_host_thread)): an embedded
/// `RinchContext` on a thread of its own beside a window (#3895), or a
/// `rinch::testing::TestApp` per test thread. On the wrong one, reading a
/// signal of the starting thread panics and a
/// [`resume_main_callback`](crate::resume_main_callback) finds nothing parked.
/// Take a `HostThread` on the thread that starts the work, hand it to the
/// worker, and the worker's answer comes back to that thread, as a
/// [`Signal::send`](crate::Signal::send) to one of its signals does.
///
/// ```ignore
/// let home = rinch_core::HostThread::current();
/// std::thread::spawn(move || {
///     let answer = slow_work();
///     home.run(move || show(answer));
/// });
/// ```
///
/// Taken on a thread that is no interface thread (a worker, or the main thread
/// before the app has started), it names none: its closures go where
/// `dispatch_main_callback`'s do: from a worker to the main interface thread
/// (from a `rinch::worker`'s handler to the one that made the worker), and from
/// an interface thread to that thread itself.
///
/// An interface thread that has ended is not sent to: its closures are dropped
/// unrun, with a warning, and never reach a later thread that took its
/// thread tag (whose signals of the same ids are other signals).
///
/// The default value names no thread, as one taken on a worker does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HostThread {
    /// The interface thread's tag; `0` (any other thread) routes to the main
    /// one, as a worker's `dispatch_main_callback` does.
    tag: u32,
    /// Its host serial, which no later thread holding the tag shares (`0`
    /// with `tag` `0`).
    serial: u64,
}

impl HostThread {
    /// The current thread, if it is an
    /// [interface thread](crate::mark_host_thread). Any other thread answers
    /// the unrouted `HostThread`, whose closures run on the main interface
    /// thread: a worker never drains a queue, so a closure routed to it would
    /// never run (signal writes are routed the same way).
    pub fn current() -> Self {
        let tag = current_thread_tag();
        let serial = current_host_serial();
        if is_host_tag(tag) && serial != 0 {
            Self { tag, serial }
        } else {
            Self { tag: 0, serial: 0 }
        }
    }

    /// Its tag and serial.
    pub(super) fn route(self) -> (u32, u64) {
        (self.tag, self.serial)
    }

    /// Queue `f` to run on this thread, at its next drain of the main-thread
    /// callbacks, in one batch, as
    /// [`dispatch_main_callback`] does. Never
    /// runs `f` inline, even when called on that thread. Needs no
    /// cross-thread dispatcher; where this is the main interface thread and one
    /// is registered (the desktop shell's), it is what queues `f`, and it wakes
    /// the event loop. Another thread's [wakers](crate::add_host_waker) are
    /// called.
    ///
    /// When this thread has ended, `f` is dropped unrun (see the type's
    /// docs). Queued, and not yet run when the thread ends, it is dropped
    /// then, on that thread, during its thread-local teardown (#3394), as
    /// the values of the thread's own signals are: a capture whose `Drop`
    /// reads or makes a signal there finds the thread's reactive state gone
    /// and panics, which aborts.
    pub fn run(self, f: impl FnOnce() + Send + 'static) {
        self.dispatch(Box::new(f));
    }

    /// [`run`](Self::run), for a closure already boxed.
    pub fn dispatch(self, f: Box<dyn FnOnce() + Send>) {
        dispatch_main_callback_to(self.tag, self.serial, f);
    }

    /// Whether that thread still runs: `false` once it has ended, when what is
    /// sent to it is dropped. Always `true` for one that names no thread.
    ///
    /// The answer may be out of date as soon as it is given; it is for skipping
    /// work nobody waits for, not for deciding that a closure will run.
    pub fn is_live(self) -> bool {
        self.tag == 0 || host_serial(self.tag) == self.serial
    }

    /// Whether it is the main interface thread, where a worker's
    /// [`run_on_main_thread`](crate::run_on_main_thread) goes. `true` for one
    /// that names no thread: what it sends goes there too.
    pub fn is_main(self) -> bool {
        self.tag == 0 || is_main_host(self.tag, self.serial)
    }

    /// Have that thread run a frame: queue a closure that does nothing.
    ///
    /// For state the thread looks at itself each frame, which another thread has
    /// changed. Does nothing when called on that very thread, or when it has
    /// ended.
    pub fn wake(self) {
        let on_it = if self.tag == 0 {
            is_main_thread()
        } else {
            self == Self::current()
        };
        if !on_it && self.is_live() {
            self.dispatch(Box::new(|| {}));
        }
    }

    /// Call that thread's [wakers](crate::add_host_waker) and queue nothing: for
    /// state it looks at itself each frame, changed too often (a video's frames)
    /// to queue a closure each time. A thread with no waker is not woken: the
    /// desktop shell has its own way to redraw a window.
    ///
    /// Does nothing when called on that very thread, or when it has ended.
    pub fn call_wakers(self) {
        if self.tag != 0 && self != Self::current() && self.is_live() {
            call_wakers(self.tag);
        }
    }

    /// Queue `f` on every live interface thread, the main one included: for
    /// telling each about a change to the process or the system (the OS turned
    /// dark, fonts were installed).
    ///
    /// While there is no main interface thread it is also queued for the one to
    /// come, so `f` may run twice on a thread and must not mind.
    pub fn run_on_all(f: fn()) {
        let mut main = false;
        for (tag, serial) in live_hosts() {
            let thread = Self { tag, serial };
            main |= thread.is_main();
            thread.dispatch(Box::new(f));
        }
        if !main {
            // One may take the role meanwhile, so a worker goes through the
            // dispatcher, which wakes its loop. On an interface thread that
            // would queue `f` for this thread again.
            // A `rinch::worker`'s would go to the thread that made it.
            if Self::current().tag == 0 && crate::worker_loop::maker().is_none() {
                dispatch_main_callback(Box::new(f));
            } else {
                queue_for_main(Box::new(f));
            }
        }
    }

    /// Queue `f` on every live interface thread but the calling one, which has
    /// applied the change itself already.
    pub fn run_on_others(f: fn()) {
        let here = Self::current();
        for (tag, serial) in live_hosts() {
            let thread = Self { tag, serial };
            if thread != here {
                thread.dispatch(Box::new(f));
            }
        }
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
        assert_eq!(
            taken,
            HostThread { tag: 0, serial: 0 },
            "but drains nothing: unrouted"
        );
    }

    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;

    /// A closure that says whether it ran and whether it was dropped.
    fn probe() -> (
        impl FnOnce() + Send + 'static,
        Arc<AtomicBool>,
        Arc<AtomicUsize>,
    ) {
        struct Dropped(Arc<AtomicUsize>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let (ran, dropped) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
        );
        let guard = Dropped(dropped.clone());
        let r = ran.clone();
        let f = move || {
            let _guard = guard;
            r.store(true, Ordering::SeqCst);
        };
        (f, ran, dropped)
    }

    /// A worker's closure sent to host A runs in A's drain, never in host
    /// B's (#3201): unrouted, B's drain could have run it, on B's thread.
    #[test]
    fn a_workers_closure_runs_on_the_host_it_was_sent_to() {
        let (to_b, b_rx) = mpsc::channel::<()>();
        let (b_done, b_done_rx) = mpsc::channel::<bool>();
        let b = std::thread::spawn(move || {
            crate::mark_host_thread();
            b_rx.recv().unwrap();
            // B's turn: the closure is not B's.
            let pending = crate::main_callbacks_pending();
            crate::drain_main_callbacks();
            b_done.send(pending).unwrap();
        });
        std::thread::spawn(move || {
            crate::mark_host_thread();
            let home = HostThread::current();
            let a = std::thread::current().id();
            let ran_on = Arc::new(std::sync::Mutex::new(None));
            let r = ran_on.clone();
            std::thread::spawn(move || {
                home.run(move || *r.lock().unwrap() = Some(std::thread::current().id()));
            })
            .join()
            .unwrap();
            to_b.send(()).unwrap();
            assert!(!b_done_rx.recv().unwrap(), "B saw nothing pending for it");
            assert_eq!(*ran_on.lock().unwrap(), None, "B's drain did not run it");
            assert!(crate::main_callbacks_pending(), "it waits for A");
            crate::drain_main_callbacks();
            assert_eq!(*ran_on.lock().unwrap(), Some(a), "A's drain ran it, on A");
        })
        .join()
        .unwrap();
        b.join().unwrap();
    }

    /// Sent to a host thread that has ended, a closure is dropped unrun: it
    /// is queued for no thread.
    #[test]
    fn a_closure_sent_to_an_ended_host_is_dropped_unrun() {
        let home = std::thread::spawn(|| {
            crate::mark_host_thread();
            HostThread::current()
        })
        .join()
        .unwrap();
        assert_ne!(home.tag, 0);
        let (f, ran, dropped) = probe();
        home.run(f);
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "dropped at once");
        assert!(!ran.load(Ordering::SeqCst));
    }

    /// A closure queued for a host that then ended without draining it is
    /// dropped when the host ends (#3394), unrun: it used to stay queued,
    /// with what it captured, until a later thread took the host's tag and
    /// drained, which may never happen. Nor does that later thread see it
    /// (#3201): run there, a read of one of the ended host's signals panicked
    /// as a freed signal.
    #[test]
    fn a_closure_queued_for_a_host_is_dropped_when_the_host_ends() {
        let (f, ran, dropped) = probe();
        let serial = std::thread::spawn(move || {
            crate::mark_host_thread();
            let home = HostThread::current();
            std::thread::spawn(move || home.run(f)).join().unwrap();
            assert_eq!(super::super::main_thread::queued_for_host(home.serial), 1);
            home.serial
        })
        .join()
        .unwrap();
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "dropped as the host ended"
        );
        assert!(!ran.load(Ordering::SeqCst), "never run");
        assert_eq!(
            super::super::main_thread::queued_for_host(serial),
            0,
            "nothing is left queued for the ended host"
        );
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
