//! The one thread that does every [`FsStore`](super::FsStore)'s file work, and
//! the wait for the writes it still has to do. The rules callers see are in the
//! [parent module's docs](super).

use std::cell::Cell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::Duration;

use crate::{StorageError, StorageResult};

/// How long a normal process exit waits for the writes already started. Far
/// beyond what a busy disk was seen to take (under a second a write, #3936),
/// and an end when a disk or a network mount hangs for good.
pub(super) const EXIT_LIMIT: Duration = Duration::from_secs(10);

/// The process's worker. No thread runs before its first operation.
pub(super) static WORKER: Worker = Worker::new(start_for_the_process);

/// See [`finish_writes`](crate::finish_writes).
pub(crate) fn finish_writes(limit: Duration) -> bool {
    WORKER.finish_writes(limit)
}

thread_local! {
    /// This thread is a worker. Without a destructor, so it can still be read
    /// from an `atexit` handler.
    static IS_WORKER: Cell<bool> = const { Cell::new(false) };
}

/// Whether an operation changes the store, so that an exit must wait for it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Read,
    Write,
}

struct Job {
    kind: Kind,
    /// Does the work and hands over its result; answers whom to wake.
    run: Box<dyn FnOnce() -> Option<Waker> + Send>,
}

struct State {
    /// The thread has been started. It never ends.
    running: bool,
    jobs: VecDeque<Job>,
    /// Writes queued so far, and finished so far. They finish in the order they
    /// were queued.
    writes_started: u64,
    writes_finished: u64,
}

pub(super) struct Worker {
    state: Mutex<State>,
    /// A job was queued.
    queued: Condvar,
    /// A write has finished.
    written: Condvar,
    /// Starts the thread that calls [`serve`](Self::serve).
    start: fn(&'static Worker) -> io::Result<()>,
}

/// Where the worker leaves an operation's result for its future.
struct Slot<T> {
    result: Option<StorageResult<T>>,
    waker: Option<Waker>,
}

/// No code of ours panics holding one of these locks, and what they guard is
/// valid at every step.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Worker {
    const fn new(start: fn(&'static Worker) -> io::Result<()>) -> Self {
        Self {
            state: Mutex::new(State {
                running: false,
                jobs: VecDeque::new(),
                writes_started: 0,
                writes_finished: 0,
            }),
            queued: Condvar::new(),
            written: Condvar::new(),
            start,
        }
    }

    /// `work`'s result, computed on the worker thread. The first poll queues it.
    pub(super) fn run<T: Send + 'static>(
        &'static self,
        kind: Kind,
        work: impl FnOnce() -> StorageResult<T> + Send + 'static,
    ) -> impl Future<Output = StorageResult<T>> {
        let slot = Arc::new(Mutex::new(Slot {
            result: None,
            waker: None,
        }));
        let mut work = Some(work);
        poll_fn(move |cx| {
            if let Some(work) = work.take() {
                // Before it is queued: the worker may finish it at once.
                lock(&slot).waker = Some(cx.waker().clone());
                let answer = slot.clone();
                let run = move || {
                    let result = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
                        Err(StorageError::Io("the file work panicked".to_string()))
                    });
                    let mut slot = lock(&answer);
                    slot.result = Some(result);
                    slot.waker.take()
                };
                return match self.queue(kind, Box::new(run)) {
                    Ok(()) => Poll::Pending,
                    Err(e) => Poll::Ready(Err(StorageError::Io(format!(
                        "could not start the storage thread: {e}"
                    )))),
                };
            }
            let mut slot = lock(&slot);
            match slot.result.take() {
                Some(result) => Poll::Ready(result),
                None => {
                    slot.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
    }

    fn queue(
        &'static self,
        kind: Kind,
        run: Box<dyn FnOnce() -> Option<Waker> + Send>,
    ) -> io::Result<()> {
        let mut state = lock(&self.state);
        if !state.running {
            (self.start)(self)?;
            state.running = true;
        }
        if kind == Kind::Write {
            state.writes_started += 1;
        }
        state.jobs.push_back(Job { kind, run });
        drop(state);
        self.queued.notify_one();
        Ok(())
    }

    /// The worker thread: every job in turn, for ever.
    fn serve(&self) {
        IS_WORKER.set(true);
        loop {
            let mut state = lock(&self.state);
            let job = loop {
                match state.jobs.pop_front() {
                    Some(job) => break job,
                    None => {
                        state = self
                            .queued
                            .wait(state)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                }
            };
            drop(state);
            let waker = (job.run)();
            if job.kind == Kind::Write {
                lock(&self.state).writes_finished += 1;
                self.written.notify_all();
            }
            if let Some(waker) = waker {
                // An executor's code: its panic must not end this thread, on
                // which every other future waits.
                let _ = catch_unwind(AssertUnwindSafe(|| waker.wake()));
            }
        }
    }

    /// Wait until every write queued before this call has finished, for `limit`
    /// at most; whether they have.
    ///
    /// On the worker itself (a waker or a panic hook that ends the process) it
    /// answers without waiting, since the wait would be for its own thread.
    fn finish_writes(&self, limit: Duration) -> bool {
        let last = lock(&self.state).writes_started;
        let limit = if IS_WORKER.get() {
            Duration::ZERO
        } else {
            limit
        };
        self.wait_for_write(last, limit)
    }

    /// Wait for the first `last` writes.
    fn wait_for_write(&self, last: u64, limit: Duration) -> bool {
        let (state, _) = self
            .written
            .wait_timeout_while(lock(&self.state), limit, |s| s.writes_finished < last)
            .unwrap_or_else(PoisonError::into_inner);
        state.writes_finished >= last
    }
}

fn spawn(worker: &'static Worker) -> io::Result<()> {
    std::thread::Builder::new()
        .name("rinch-storage".into())
        .spawn(move || worker.serve())
        .map(drop)
}

/// The process whose worker was started.
static STARTED_IN: AtomicU32 = AtomicU32::new(0);

fn start_for_the_process(worker: &'static Worker) -> io::Result<()> {
    spawn(worker)?;
    STARTED_IN.store(std::process::id(), Ordering::Relaxed);
    // It fails only without memory for the entry. The operation can still be
    // done then, so it is not refused; only the exit does not wait.
    // SAFETY: registering a plain `extern "C" fn` with no captures.
    unsafe { libc::atexit(finish_at_exit) };
    Ok(())
}

/// The process ends when the exiting thread is through its `atexit` handlers;
/// the worker runs on until then.
///
/// A forked child has this handler but not the worker, and may have a copy of
/// its lock that nobody will release: there it does nothing. The writes are the
/// parent's.
extern "C" fn finish_at_exit() {
    if STARTED_IN.load(Ordering::Relaxed) == std::process::id() {
        WORKER.finish_writes(EXIT_LIMIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::block_on;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::{Sender, channel};
    use std::task::{Context, Wake};

    fn worker(start: fn(&'static Worker) -> io::Result<()>) -> &'static Worker {
        Box::leak(Box::new(Worker::new(start)))
    }

    /// Start a job that lasts until the answered sender is dropped.
    fn hold(worker: &'static Worker, kind: Kind) -> Sender<()> {
        let (release, held) = channel::<()>();
        let mut job = Box::pin(worker.run(kind, move || {
            let _ = held.recv();
            Ok(())
        }));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(job.as_mut().poll(&mut cx).is_pending());
        release
    }

    #[test]
    fn a_panic_in_the_file_work_is_an_error_and_the_thread_goes_on() {
        let worker = worker(spawn);
        let panicked: StorageResult<()> =
            block_on(worker.run(Kind::Write, || panic!("on purpose")));
        assert!(matches!(panicked, Err(StorageError::Io(_))), "{panicked:?}");
        assert_eq!(block_on(worker.run(Kind::Read, || Ok(7))).unwrap(), 7);
        assert!(worker.finish_writes(Duration::MAX), "it counts as finished");
    }

    #[test]
    fn a_waker_that_panics_does_not_end_the_thread() {
        struct Panics;
        impl Wake for Panics {
            fn wake(self: Arc<Self>) {
                panic!("on purpose");
            }
        }
        let worker = worker(spawn);
        let waker = Waker::from(Arc::new(Panics));
        let mut first = Box::pin(worker.run(Kind::Write, || Ok(())));
        let poll = first.as_mut().poll(&mut Context::from_waker(&waker));
        assert!(poll.is_pending());
        assert_eq!(block_on(worker.run(Kind::Read, || Ok(7))).unwrap(), 7);
    }

    /// As when an executor's wake, or a panic hook, ends the process.
    #[test]
    fn a_wait_on_the_worker_itself_does_not_wait_for_its_own_thread() {
        struct Waits(&'static Worker, Mutex<Sender<bool>>);
        impl Wake for Waits {
            fn wake(self: Arc<Self>) {
                let finished = self.0.finish_writes(Duration::MAX);
                let _ = lock(&self.1).send(finished);
            }
        }
        let worker = worker(spawn);
        let release = hold(worker, Kind::Read);
        let (answer, answered) = channel();
        let waker = Waker::from(Arc::new(Waits(worker, Mutex::new(answer))));
        let mut first = Box::pin(worker.run(Kind::Write, || Ok(())));
        let poll = first.as_mut().poll(&mut Context::from_waker(&waker));
        assert!(poll.is_pending());
        // Behind the first, so unfinished when that one's waker is called.
        drop(hold(worker, Kind::Write));
        drop(release);
        assert_eq!(answered.recv_timeout(Duration::from_secs(60)), Ok(false));
        assert!(
            worker.finish_writes(Duration::MAX),
            "and the thread goes on"
        );
    }

    #[test]
    fn a_thread_that_cannot_start_is_an_error_and_is_tried_again() {
        static REFUSE: AtomicBool = AtomicBool::new(true);
        let worker = worker(|worker| {
            if REFUSE.load(Ordering::Relaxed) {
                return Err(io::Error::other("no threads left"));
            }
            spawn(worker)
        });
        let refused = block_on(worker.run(Kind::Write, || Ok(())));
        assert!(matches!(refused, Err(StorageError::Io(_))), "{refused:?}");
        assert!(worker.finish_writes(Duration::ZERO), "nothing was started");
        REFUSE.store(false, Ordering::Relaxed);
        block_on(worker.run(Kind::Write, || Ok(()))).unwrap();
    }

    #[test]
    fn the_wait_is_for_the_writes_started_before_it_and_no_longer_than_its_limit() {
        let worker = worker(spawn);
        assert!(worker.finish_writes(Duration::ZERO), "nothing started");

        let release = hold(worker, Kind::Read);
        assert!(
            worker.finish_writes(Duration::ZERO),
            "a read is not waited for"
        );
        let second = hold(worker, Kind::Write);
        assert!(!worker.finish_writes(Duration::ZERO), "a write is");
        assert!(!worker.finish_writes(Duration::from_millis(20)));

        let third = hold(worker, Kind::Write);
        drop(release);
        drop(second);
        assert!(
            worker.wait_for_write(1, Duration::MAX),
            "a wait begun before the third write was started ends without it"
        );
        assert!(
            !worker.finish_writes(Duration::ZERO),
            "one begun now does not"
        );
        drop(third);
        assert!(worker.finish_writes(Duration::MAX));
    }
}
