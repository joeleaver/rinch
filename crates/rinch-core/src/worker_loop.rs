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
//! - what the context's own code starts is the context's: it travels by the
//!   thread's queue, runs in the context's `update()`, and the loop never takes it;
//! - what the handler starts stays the loop's. A handler that keeps calling
//!   `update()` does not return to the loop, so an `update()` runs what is ready
//!   of it too (`WorkerLoop::run_ready`), whichever comes first;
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
    /// The worker's own thread, once it is an interface thread too.
    interface: Option<HostThread>,
    /// A [`WorkerLoop::run_ready`] is queued for `interface`. One at a time, so
    /// that a thread nobody drains does not collect them.
    asked: bool,
}

impl Queue {
    /// The next thing to do that is not a message.
    fn pop_ready(&mut self) -> Option<Work> {
        if let Some(id) = self.tasks.pop_front() {
            return Some(Work::Task(id));
        }
        let ready = |work: &Work| !matches!(work, Work::Message(_));
        let at = self.turns.iter().position(ready)?;
        self.turns.remove(at)
    }

    fn has_ready(&self) -> bool {
        let ready = |work: &Work| !matches!(work, Work::Message(_));
        !self.tasks.is_empty() || self.turns.iter().any(ready)
    }

    /// Whether to ask `interface`'s thread for a [`WorkerLoop::run_ready`].
    fn ask(&mut self) -> Option<HostThread> {
        let interface = self.interface.filter(|_| !self.asked)?;
        self.asked = true;
        Some(interface)
    }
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
        let message = matches!(work, Work::Message(_));
        match work {
            Work::Task(id) => queue.tasks.push_back(id),
            turn => queue.turns.push_back(turn),
        }
        self.0.wake.notify_one();
        let ask = if message { None } else { queue.ask() };
        // Unlocked: this calls the interface's wakers, the host's code.
        drop(queue);
        self.ask_interface(ask);
    }

    fn ask_interface(&self, interface: Option<HostThread>) {
        if let Some(interface) = interface {
            let this = self.clone();
            interface.run(move || this.run_ready());
        }
    }

    /// Run what is ready now, messages apart. In the `update()` of a
    /// `RinchContext` on the worker's thread, which a handler may be calling
    /// over and over.
    fn run_ready(&self) {
        let ready = {
            let mut queue = self.0.queue.lock().unwrap();
            // First, so that what comes from here on asks again.
            queue.asked = false;
            queue.tasks.len() + queue.turns.len()
        };
        for _ in 0..ready {
            let Some(work) = self.0.queue.lock().unwrap().pop_ready() else {
                return;
            };
            run_work(work);
        }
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
                    work => run_work(work),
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

/// Run what is not a message.
fn run_work(work: Work) {
    match work {
        Work::Message(_) => unreachable!("a message is the handler's"),
        #[cfg(not(target_arch = "wasm32"))]
        Work::Timer(id) => crate::timer::fire_timeout(id),
        Work::Task(id) => crate::task::poll_task(id),
        Work::Answer(answer) => crate::reactive::batch(answer),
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

/// This thread has become an interface thread: when it is a worker's, have its
/// `update()`s run what the handler has started, too.
pub(crate) fn became_interface() {
    let Some(this) = current() else { return };
    let ask = {
        let mut queue = this.0.queue.lock().unwrap();
        let here = HostThread::current();
        queue.interface = (here != HostThread::default()).then_some(here);
        // Ready already, and posted with no interface to tell.
        if queue.has_ready() { queue.ask() } else { None }
    };
    this.ask_interface(ask);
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

/// The thread a task, a timer or a request lives on, where its polls and its
/// callback are sent.
#[derive(Clone)]
pub(crate) enum Home {
    Host(HostThread),
    Worker(WorkerLoop),
}

impl Home {
    /// For what the running code starts: on a worker's thread its loop, but for
    /// the code of a `RinchContext` there the interface thread it is.
    pub(crate) fn current() -> Self {
        let Some(worker) = current() else {
            return Self::Host(HostThread::current());
        };
        let here = HostThread::current();
        let in_context = CallbackFrame::current() != CallbackFrame::default();
        if in_context && here != HostThread::default() {
            Self::Host(here)
        } else {
            Self::Worker(worker)
        }
    }

    pub(crate) fn is_worker(&self) -> bool {
        matches!(self, Self::Worker(_))
    }

    /// Queue `f` to run there.
    pub(crate) fn run(&self, f: impl FnOnce() + Send + 'static) {
        match self {
            Self::Host(host) => host.run(f),
            Self::Worker(worker) => worker.post(Work::Answer(Box::new(f))),
        }
    }
}
