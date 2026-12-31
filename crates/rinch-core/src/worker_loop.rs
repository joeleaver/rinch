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
//! **An interface on the thread.** A handler may make a `RinchContext`, which
//! makes the thread an interface thread as well. Then:
//! - what the context's own code starts, and what is started inside `update()`, is
//!   the context's: it travels by the thread's queue, runs in an `update()`, and
//!   the loop never takes it;
//! - what the handler starts is the loop's, and runs between messages only, never
//!   in an `update()`: the caller of `update()` holds the context, which a timer of
//!   the handler's may want to borrow. So a handler that never returns gets none
//!   of it;
//! - "the main thread" is this one for code on it, as on any interface thread
//!   ([`maker`] is `None`).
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
use crate::context::CallbackFrame;

thread_local! {
    /// The loop this thread runs, from its start to the thread's end.
    static CURRENT: RefCell<Option<WorkerLoop>> = const { RefCell::new(None) };
    /// A `RinchContext` on this thread is in its `update()` or `scene()`.
    static IN_CONTEXT: Cell<bool> = const { Cell::new(false) };
}

/// One thing for the worker's thread to do.
enum Work {
    Message(Vec<u8>),
    /// A due timer's id. In a browser there is no timer thread to post one.
    #[cfg(not(target_arch = "wasm32"))]
    Timer(u64),
    /// A woken task's id.
    Task(u64),
    /// What another thread sends back here: a request's answer.
    Answer(Box<dyn FnOnce() + Send>),
}

#[derive(Default)]
struct Queue {
    /// Woken tasks, polled before the next turn.
    tasks: VecDeque<u64>,
    /// Messages, due timers and answers.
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

/// The same loop, not one like it.
impl PartialEq for WorkerLoop {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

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
        let dropped = (
            std::mem::take(&mut queue.tasks),
            std::mem::take(&mut queue.turns),
        );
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
    /// (`"handler"`, `"timer"`, `"task"` or `"callback"`), the loop closes, and the tasks and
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
                running.set(match work {
                    Work::Message(_) => "handler",
                    #[cfg(not(target_arch = "wasm32"))]
                    Work::Timer(_) => "timer",
                    Work::Task(_) => "task",
                    Work::Answer(_) => "callback",
                });
                match work {
                    Work::Message(bytes) => on_message(bytes),
                    #[cfg(not(target_arch = "wasm32"))]
                    Work::Timer(id) => crate::timer::fire_timeout(id),
                    Work::Task(id) => crate::task::poll_task(id),
                    Work::Answer(answer) => crate::reactive::batch(answer),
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

/// The loop this thread runs, if it is a worker's.
fn current() -> Option<WorkerLoop> {
    CURRENT.try_with(|c| c.borrow().clone()).ok().flatten()
}

/// Whether this thread is a worker's that runs a [`WorkerLoop`], and no
/// interface thread.
pub(crate) fn is_current() -> bool {
    maker().is_some()
}

/// On a worker's thread, the interface thread that made the worker (one that
/// names no thread, when it was made on none): where the closures go that the
/// worker queues for the main thread. `None` on any other thread, and on a
/// worker's that is an interface thread itself: its closures are its own.
pub fn maker() -> Option<HostThread> {
    CURRENT
        .try_with(|c| c.borrow().as_ref().map(WorkerLoop::maker))
        .ok()
        .flatten()
        .filter(|_| HostThread::current() == HostThread::default())
}

/// Held by a `RinchContext` while it runs its `update()` or `scene()`: on a
/// worker's thread, what is started meanwhile is the context's.
#[must_use]
pub struct InContext {
    outer: bool,
}

impl InContext {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let outer = IN_CONTEXT.replace(true);
        Self { outer }
    }
}

/// After a cut on the web ([`crate::leftovers`]): no context is being updated.
pub(crate) fn reset_leftovers() {
    IN_CONTEXT.set(false);
}

impl Drop for InContext {
    fn drop(&mut self) {
        IN_CONTEXT.set(self.outer);
    }
}

/// The thread a task, a timer or a request lives on, where its polls and its
/// callback are sent. Public for the crates whose requests answer there
/// (rinch-rtc's peers).
#[derive(Clone, PartialEq)]
pub enum Home {
    Host(HostThread),
    Worker(WorkerLoop),
}

impl Home {
    /// For what the running code starts: on a worker's thread its loop, but for
    /// the code of a `RinchContext` there the interface thread it is. That code
    /// runs in the context's root or document, or in neither but inside its
    /// `update()` (a closure another thread sent, a `poll_signal`'s source) or
    /// `scene()` (a surface's render callback).
    pub fn current() -> Self {
        let Some(worker) = current() else {
            return Self::Host(HostThread::current());
        };
        let here = HostThread::current();
        let in_context = IN_CONTEXT.get() || CallbackFrame::current() != CallbackFrame::default();
        if in_context && here != HostThread::default() {
            Self::Host(here)
        } else {
            Self::Worker(worker)
        }
    }

    pub(crate) fn is_worker(&self) -> bool {
        matches!(self, Self::Worker(_))
    }

    /// Queue `f` to run there. Dropped unrun once that thread, or the worker's
    /// loop, has ended.
    pub fn run(&self, f: impl FnOnce() + Send + 'static) {
        match self {
            Self::Host(host) => host.run(f),
            Self::Worker(worker) => worker.post(Work::Answer(Box::new(f))),
        }
    }
}
