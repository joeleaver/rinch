//! The desktop worker: a thread per worker, which runs a
//! [`WorkerLoop`] (messages in, and the tasks and timers the handler starts),
//! and the callback queue of the thread that made it out.

use std::cell::Cell;
use std::marker::PhantomData;

use rinch_core::worker_loop::WorkerLoop;

use super::{Raw, Replies, WorkerMessage, deliver};

thread_local! {
    static IN_WORKER: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn is_worker() -> bool {
    IN_WORKER.with(Cell::get)
}

/// This thread is a surface worker's from here on.
#[cfg(all(surface_worker, feature = "gpu-renderer"))]
pub(crate) fn enter_worker_thread() {
    IN_WORKER.with(|w| w.set(true));
    // No loop runs rinch tasks or timers on this thread.
    rinch_core::task::__enter_worker_context();
}

/// The UI side of a running worker thread. Dropping it ends the worker.
pub(super) struct Handle(WorkerLoop);

impl Handle {
    pub(super) fn send(&self, bytes: Vec<u8>) {
        self.0.send(bytes);
    }

    /// Cooperative: replies are silenced and nothing more runs, but a handler
    /// that is running goes on until it returns. Not waited for.
    pub(super) fn terminate(self) {}
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// The worker side of the way back to the UI thread.
#[derive(Clone)]
pub(super) struct Sink {
    id: u64,
    work: WorkerLoop,
}

impl Sink {
    pub(super) fn send(&self, bytes: Vec<u8>) {
        self.post(Raw::Reply(bytes));
    }

    pub(super) fn is_terminated(&self) -> bool {
        self.work.is_closed()
    }

    fn post(&self, raw: Raw) {
        if self.is_terminated() {
            return;
        }
        let id = self.id;
        self.work.maker().run(move || deliver(id, raw));
    }
}

pub(super) fn spawn<In: WorkerMessage, Out: WorkerMessage>(
    id: u64,
    handler: fn(In, &Replies<Out>),
) -> Option<Handle> {
    let work = WorkerLoop::new();
    let sink = Sink {
        id,
        work: work.clone(),
    };
    let started = std::thread::Builder::new()
        .name(format!("rinch-worker-{id}"))
        .spawn(move || {
            IN_WORKER.with(|w| w.set(true));
            let work = sink.work.clone();
            let replies = Replies::<Out> {
                sink,
                _out: PhantomData,
            };
            work.run(
                |bytes| match In::from_bytes(bytes) {
                    Some(msg) => handler(msg, &replies),
                    None => replies
                        .sink
                        .post(Raw::Error("a message could not be decoded".into())),
                },
                |what, panic| {
                    replies.sink.post(Raw::Failed(format!(
                        "the worker's {what} panicked: {}",
                        panic_message(&*panic)
                    )));
                },
            );
        });
    if let Err(e) = started {
        work.close();
        let message = format!("the worker thread could not start: {e}");
        work.maker().run(move || deliver(id, Raw::Failed(message)));
    }
    Some(Handle(work))
}

pub(crate) fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = panic.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = panic.downcast_ref::<String>() {
        s.clone()
    } else {
        "(no message)".to_string()
    }
}
