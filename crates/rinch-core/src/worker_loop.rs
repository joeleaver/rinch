//! The message loop of a native `rinch::worker`'s thread, which also runs the
//! tasks and timers its handler starts (#3908). Not app API: `rinch::worker` is.
//!
//! The thread is no interface thread: a closure it queues for "the main thread"
//! ([`run_on_main_thread`](crate::run_on_main_thread)) goes to the interface
//! thread that made the worker. So its tasks and timers do not travel by the
//! interface threads' queues, but by the loop's own. Everything else is shared:
//! the task table, the parked callbacks and the `rinch-timer` thread, which
//! posts a due timer here as it posts one to an interface thread. The loop
//! itself keeps no deadlines, and waits on its condition variable alone.
//!
//! **Order**, as a web worker's: messages and due timers are turns, taken in the
//! order they came, and every task that was woken is polled before the next
//! turn (the browser's microtasks).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::HostThread;

thread_local! {
    /// The loop this thread runs, from its start to the thread's end.
    static CURRENT: RefCell<Option<WorkerLoop>> = const { RefCell::new(None) };
}

/// One thing for the worker's thread to do.
enum Work {
    Message(Vec<u8>),
    /// A due timer's id. In a browser there is no timer thread to post one.
    #[cfg(not(target_arch = "wasm32"))]
    Timer(u64),
    /// A woken task's id.
    Task(u64),
}

#[derive(Default)]
struct Queue {
    /// Woken tasks, polled before the next turn.
    tasks: VecDeque<u64>,
    /// Messages and due timers.
    turns: VecDeque<Work>,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    /// Written with `queue` locked, so a loop about to wait sees it.
    closed: AtomicBool,
    maker: HostThread,
}

/// A worker's loop: a handle any thread may post to.
#[derive(Clone)]
pub struct WorkerLoop(Arc<Shared>);

impl WorkerLoop {
    /// A loop for a worker the calling thread makes.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(Arc::new(Shared {
            queue: Mutex::default(),
            wake: Condvar::new(),
            closed: AtomicBool::new(false),
            maker: HostThread::current(),
        }))
    }

    /// The interface thread that made the worker.
    pub fn maker(&self) -> HostThread {
        self.0.maker
    }

    /// Queue a message. Dropped once the loop is closed.
    pub fn send(&self, message: Vec<u8>) {
        self.post(Work::Message(message));
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn post_timer(&self, id: u64) {
        self.post(Work::Timer(id));
    }

    pub(crate) fn post_task(&self, id: u64) {
        self.post(Work::Task(id));
    }

    fn post(&self, work: Work) {
        let mut queue = self.0.queue.lock().unwrap();
        if self.is_closed() {
            return;
        }
        match work {
            Work::Task(id) => queue.tasks.push_back(id),
            turn => queue.turns.push_back(turn),
        }
        self.0.wake.notify_one();
    }

    /// End the loop once what runs now returns: nothing queued runs any more.
    /// Waits for nothing.
    pub fn close(&self) {
        let mut queue = self.0.queue.lock().unwrap();
        self.0.closed.store(true, Ordering::Release);
        let dropped = std::mem::take(&mut *queue);
        self.0.wake.notify_one();
        drop(queue);
        drop(dropped);
    }

    /// Whether [`close`](Self::close) was called.
    pub fn is_closed(&self) -> bool {
        self.0.closed.load(Ordering::Acquire)
    }

    /// The next thing to do, waiting for it; `None` once closed.
    fn next(&self) -> Option<Work> {
        let mut queue = self.0.queue.lock().unwrap();
        loop {
            if self.is_closed() {
                return None;
            }
            if let Some(id) = queue.tasks.pop_front() {
                return Some(Work::Task(id));
            }
            if let Some(turn) = queue.turns.pop_front() {
                return Some(turn);
            }
            queue = self.0.wake.wait(queue).unwrap();
        }
    }

    /// Run the loop on this thread, the worker's own, until it is closed or
    /// something it runs panics. Then `on_panic` is told what panicked
    /// (`"handler"`, `"timer"` or `"task"`), the loop closes, and the tasks and
    /// timers still pending are dropped here, unrun.
    pub fn run(
        &self,
        mut on_message: impl FnMut(Vec<u8>),
        on_panic: impl FnOnce(&'static str, Box<dyn Any + Send>),
    ) {
        CURRENT.with(|c| *c.borrow_mut() = Some(self.clone()));
        let running = Cell::new("handler");
        let ended = catch_unwind(AssertUnwindSafe(|| {
            while let Some(work) = self.next() {
                match work {
                    Work::Message(bytes) => {
                        running.set("handler");
                        on_message(bytes);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    Work::Timer(id) => {
                        running.set("timer");
                        crate::timer::fire_timeout(id);
                    }
                    Work::Task(id) => {
                        running.set("task");
                        crate::task::poll_task(id);
                    }
                }
            }
        }));
        if let Err(panic) = ended {
            on_panic(running.get(), panic);
        }
        self.close();
        drop_pending();
    }
}

/// Drop this thread's tasks and timers, unrun. Not left to the thread's end:
/// there the task table forgets its futures, whose drops may need
/// thread-locals that are gone by then.
fn drop_pending() {
    // One that panics as it is dropped does not keep the others.
    fn quietly(f: impl FnOnce()) {
        let _ = catch_unwind(AssertUnwindSafe(f));
    }
    // A drop may start more; one that does so without end must not keep the
    // thread.
    const MAX_ROUNDS: usize = 16;
    for _ in 0..MAX_ROUNDS {
        let tasks = crate::task::pending();
        let timers = crate::main_thread::parked();
        if tasks.is_empty() && timers.is_empty() {
            return;
        }
        for id in tasks {
            quietly(|| crate::task::abort_task(id));
        }
        for id in timers {
            quietly(|| crate::timer::withdraw(id));
        }
    }
    tracing::warn!("rinch: a worker's tasks or timers kept starting more as they were dropped");
}

/// Whether this thread is a worker's that runs a [`WorkerLoop`].
pub(crate) fn is_current() -> bool {
    maker().is_some()
}

/// On a worker's thread, the interface thread that made the worker (one that
/// names no thread, when it was made on none): where the closures go that the
/// worker queues for the main thread. `None` on any other thread.
pub fn maker() -> Option<HostThread> {
    CURRENT
        .try_with(|c| c.borrow().as_ref().map(WorkerLoop::maker))
        .ok()
        .flatten()
}

/// The thread a task or a timer lives on, where its polls and its callback are
/// sent.
#[derive(Clone)]
pub(crate) enum Home {
    Host(HostThread),
    Worker(WorkerLoop),
}

impl Home {
    pub(crate) fn current() -> Self {
        CURRENT
            .try_with(|c| c.borrow().clone())
            .ok()
            .flatten()
            .map_or_else(|| Self::Host(HostThread::current()), Self::Worker)
    }
}
