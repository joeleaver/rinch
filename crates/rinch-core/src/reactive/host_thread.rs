//! [`HostThread`]: a closure sent back to the thread that is waiting for it
//! (issues #3146, #3201).

use std::sync::atomic::{AtomicU64, Ordering};

use super::main_thread::{
    MAX_THREAD_TAG, QUEUE_THREAD, current_thread_tag, dispatch_main_callback_to, is_host_tag,
};

/// The host thread this was taken on: where a closure
/// [`run`](Self::run) (or [`dispatch`](Self::dispatch)) sends runs, from any
/// thread.
///
/// [`run_on_main_thread`](crate::run_on_main_thread) and
/// [`dispatch_main_callback`](crate::dispatch_main_callback), called on a
/// worker, queue a closure for whichever host drains first. That is the main
/// thread in an app, but a test binary has a host per test thread
/// (`rinch::testing::TestApp`, [`mark_host_thread`](crate::mark_host_thread)),
/// and there a worker's closure can run on another test's thread, where
/// reading one of the starting test's signals panics and a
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
/// In an app with one main thread, taken on it (or anywhere that is not a
/// host thread), it is the unrouted `HostThread`: its closures go where
/// `dispatch_main_callback`'s do, to the main thread, which they wake.
///
/// A host thread that has ended is not sent to: its closures are dropped
/// unrun, with a warning, and never reach a later thread that took its
/// thread tag (whose signals of the same ids are other signals).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostThread {
    /// The host thread's tag; `0` (any other thread) routes to whichever
    /// host drains first, as `dispatch_main_callback` does.
    tag: u32,
    /// Its host serial, which no later thread holding the tag shares (`0`
    /// with `tag` `0`).
    serial: u64,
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
        let serial = current_host_serial();
        if is_host_tag(tag) && serial != 0 {
            Self { tag, serial }
        } else {
            Self { tag: 0, serial: 0 }
        }
    }

    /// Queue `f` to run on this thread, at its next drain of the main-thread
    /// callbacks, in one batch, as
    /// [`dispatch_main_callback`](crate::dispatch_main_callback) does. Never
    /// runs `f` inline, even when called on that thread. Needs no
    /// cross-thread dispatcher; where one is registered (the desktop shell)
    /// it is what queues `f`, and it wakes the event loop.
    ///
    /// When this thread has ended, `f` is dropped unrun (see the type's
    /// docs).
    pub fn run(self, f: impl FnOnce() + Send + 'static) {
        self.dispatch(Box::new(f));
    }

    /// [`run`](Self::run), for a closure already boxed.
    pub fn dispatch(self, f: Box<dyn FnOnce() + Send>) {
        dispatch_main_callback_to(self.tag, self.serial, f);
    }
}

/// Each live host thread's serial, by thread tag (`0`: no host). A thread
/// tag is reused once its thread ends; the serial is not, so a closure
/// routed to a host that has since ended is never run by the next thread
/// that takes its tag, where the signals it captured would be another
/// thread's (#3201).
static HOST_SERIALS: [AtomicU64; MAX_THREAD_TAG as usize + 1] =
    [const { AtomicU64::new(0) }; MAX_THREAD_TAG as usize + 1];

/// The next host serial to give out (`0` is "no serial").
static NEXT_HOST_SERIAL: AtomicU64 = AtomicU64::new(1);

/// Give the host thread tagged `tag` (not `0`) a serial of its own, and
/// answer it.
pub(super) fn claim_host_serial(tag: u32) -> u64 {
    let serial = NEXT_HOST_SERIAL.fetch_add(1, Ordering::Relaxed);
    HOST_SERIALS[tag as usize].store(serial, Ordering::Relaxed);
    serial
}

/// The host thread tagged `tag` (not `0`) has ended.
pub(super) fn release_host_serial(tag: u32) {
    HOST_SERIALS[tag as usize].store(0, Ordering::Relaxed);
}

/// The serial of the live host thread tagged `tag`, `0` when none is.
pub(super) fn host_serial(tag: u32) -> u64 {
    if tag == 0 {
        return 0;
    }
    HOST_SERIALS[tag as usize].load(Ordering::Relaxed)
}

/// This thread's host serial, `0` when it is not a host (or has no tag).
pub(super) fn current_host_serial() -> u64 {
    QUEUE_THREAD.try_with(|q| q.serial.get()).unwrap_or(0)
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
    use std::sync::atomic::{AtomicBool, AtomicUsize};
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
    /// dropped unrun by the next thread that takes the host's tag, whose
    /// signals of the same ids are its own (#3201): run there, a read of one
    /// panicked as a freed signal.
    #[test]
    fn a_later_thread_on_an_ended_hosts_tag_drops_its_closures_unrun() {
        let (f, ran, dropped) = probe();
        let tag = std::thread::spawn(move || {
            crate::mark_host_thread();
            let home = HostThread::current();
            std::thread::spawn(move || home.run(f)).join().unwrap();
            assert!(crate::main_callbacks_pending());
            home.tag
        })
        .join()
        .unwrap();
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "still queued");
        // Freed tags are reused oldest first; other tests' threads take some
        // too, so try until a thread gets this one.
        let mut reused = false;
        for _ in 0..10_000 {
            reused = std::thread::spawn(move || {
                crate::mark_host_thread();
                if current_thread_tag() != tag {
                    return false;
                }
                assert!(
                    !crate::main_callbacks_pending(),
                    "the ended host's closure is not this thread's"
                );
                crate::drain_main_callbacks();
                true
            })
            .join()
            .unwrap();
            if reused {
                break;
            }
        }
        assert!(reused, "no thread took the ended host's tag");
        assert!(
            !ran.load(Ordering::SeqCst),
            "not run on the tag's new thread"
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "dropped by its drain");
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
