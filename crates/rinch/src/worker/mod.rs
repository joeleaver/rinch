//! Background workers that reply on the UI thread (issue #1772).
//!
//! A [`Worker`] runs a handler — a plain `fn(In, &Replies<Out>)` — off the UI
//! thread, once per message, in the order the messages were sent. What the
//! handler [`send`](Replies::send)s comes back on the UI thread, to an
//! [`on_event`](Worker::on_event) callback or to an awaited
//! [`next`](Worker::next):
//!
//! ```ignore
//! use rinch::worker::{Replies, Worker, WorkerEvent};
//!
//! fn count_words(text: String, replies: &Replies<String>) {
//!     replies.send(text.split_whitespace().count().to_string());
//! }
//!
//! let worker = Worker::<String, String>::spawn(count_words);
//! worker.on_event(move |event| {
//!     if let WorkerEvent::Message(n) = event { words.set(n) }
//! });
//! worker.send(document_text);
//! ```
//!
//! - **Desktop, Android, embed**: the worker is a thread of its own.
//!   [`terminate`](Worker::terminate) is *cooperative*: it drops the messages
//!   not yet handled and silences the replies, and the thread ends when the
//!   running handler returns. A long handler should poll
//!   [`Replies::is_terminated`] and return early (an interpreter's interrupt
//!   hook is the place for it).
//! - **Web**: the worker is a Web Worker running a second instance of the
//!   app's own wasm module, so no extra build step is needed; `terminate` stops
//!   it at once, mid-handler. That instance runs the app's start function too:
//!   `rinch_web::mount*` return without mounting there (there is no
//!   `document`), and code an app runs before mounting can ask [`is_worker`].
//!   It needs the wasm-bindgen glue built for `--target web` (trunk's default)
//!   and a Content-Security-Policy that allows `blob:` workers.
//!
//! **After the handler returns.** A handler may leave work behind:
//! [`spawn_local`](rinch_core::spawn_local),
//! [`set_timeout`](rinch_core::set_timeout), `set_interval` and `sleep` work in a
//! worker as they do on the UI thread (issues #3896, #3908), as do the futures of
//! `rinch_storage`, and [`Replies`] is `Clone`, so that work can reply. It runs on
//! the worker, between messages: a woken task before the next message or timer,
//! those two in the order they came. So a later message may be handled while an
//! earlier one's task is still waiting. When the worker ends, however it ends,
//! that work ends with it: timers do not fire and tasks are not polled again (on
//! the desktop they are dropped, on the worker's thread). A panic in it ends the
//! worker, as one in the handler does.
//!
//! `rinch_http`'s `fetch`, `fetch_async` and `fetch_stream` work in a worker on
//! both, and answer there. On the desktop open WebSockets on the UI thread. Do not
//! block on a future that waits for the worker itself: a `sleep` no task polls
//! panics there, and a `fetch_async` would wait for good.
//!
//! On the desktop [`run_on_main_thread`](rinch_core::run_on_main_thread), called in
//! a handler or in such a task or timer, runs its closure on the interface thread
//! that made the worker. A `RinchContext` made in a handler makes the worker's
//! thread one itself, for as long as the worker lives: the closure then stays on
//! the worker. What the context's code starts, or anything started inside its
//! `update()`, runs in an `update()`; what the handler starts runs between messages,
//! never in an `update()`, so a handler that does not return gets none of it.
//!
//! A worker cannot [`spawn`](Worker::spawn) workers.
//!
//! Messages cross as bytes, through [`WorkerMessage`], on every platform, so a
//! codec that loses something loses it on the desktop as well as on the web.
//! Each worker has its own state: a `thread_local!` in the handler's module is
//! per worker (a thread on the desktop, a separate wasm instance on the web).
//! On the web a worker shares nothing else with the UI either; on the desktop
//! it shares the process's statics, so a handler should not rely on them.
//!
//! A worker spawned while a component renders is terminated when that
//! component unmounts, and dropping the [`Worker`] terminates it too.

use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

mod inbox;
pub(crate) use inbox::Inbox;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod native;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use native as backend;
#[cfg(all(surface_worker, feature = "gpu-renderer"))]
pub(crate) use native::{enter_worker_thread, panic_message};

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web as backend;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[doc(hidden)]
pub use web::__rinch_worker_run;
#[cfg(all(surface_worker, web_gpu))]
pub(crate) use web::take_object;

/// How a message crosses to or from a worker: as bytes.
///
/// Implemented for [`String`] (UTF-8) and `Vec<u8>`. An app with structured
/// messages implements it with the codec it already uses.
pub trait WorkerMessage: Sized + 'static {
    /// Encode the message.
    fn into_bytes(self) -> Vec<u8>;
    /// Decode a message; `None` when `bytes` is not one. A message that does
    /// not decode is reported as a [`WorkerEvent::Error`].
    fn from_bytes(bytes: Vec<u8>) -> Option<Self>;
}

impl WorkerMessage for Vec<u8> {
    fn into_bytes(self) -> Vec<u8> {
        self
    }
    fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        Some(bytes)
    }
}

/// Nothing: for a worker with nothing to be told, or nothing to say.
impl WorkerMessage for () {
    fn into_bytes(self) -> Vec<u8> {
        Vec::new()
    }
    fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        bytes.is_empty().then_some(())
    }
}

impl WorkerMessage for String {
    fn into_bytes(self) -> Vec<u8> {
        String::into_bytes(self)
    }
    fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        String::from_utf8(bytes).ok()
    }
}

/// What a worker reports to the UI thread.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum WorkerEvent<Out> {
    /// A reply the handler sent.
    Message(Out),
    /// Something went wrong. After a panic in the handler or in a task or timer
    /// it left behind, or a worker that could
    /// not start, the worker has ended: no event follows. A message that did
    /// not decode is reported here too, and the worker goes on.
    Error(String),
}

/// The worker side: where a handler sends its replies.
///
/// A clone sends to the same place, so a task or timer the handler leaves behind,
/// or a thread it starts (on the desktop), can hold one.
pub struct Replies<Out> {
    sink: backend::Sink,
    _out: PhantomData<fn(Out)>,
}

impl<Out> Clone for Replies<Out> {
    fn clone(&self) -> Self {
        Self {
            sink: self.sink.clone(),
            _out: PhantomData,
        }
    }
}

impl<Out: WorkerMessage> Replies<Out> {
    /// Send a reply to the UI thread. Dropped once the worker is terminated.
    pub fn send(&self, msg: Out) {
        self.sink.send(msg.into_bytes());
    }

    /// Whether the UI thread has terminated this worker. On the desktop a
    /// handler that may run long should poll it and return early; on the web a
    /// terminated worker has already stopped, so this answers `false`.
    pub fn is_terminated(&self) -> bool {
        self.sink.is_terminated()
    }
}

/// Whether this code is running inside a worker: a [`Worker`]'s thread on the
/// desktop, a worker's wasm instance on the web.
///
/// On the web the app's start function runs again in every worker; code there
/// that needs a page (anything before `rinch_web::mount`) can return early when
/// this is `true`. So should an `async` start function before it waits for the
/// browser (a response, a timer): what it does afterwards is not held back in a
/// worker, and would happen there too.
pub fn is_worker() -> bool {
    backend::is_worker()
}

/// What a backend hands the UI thread.
pub(crate) enum Raw {
    Reply(Vec<u8>),
    /// A recoverable error: the worker goes on.
    Error(String),
    /// The worker has ended (a panic, a failed start).
    Failed(String),
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A worker's type-erased receiver, on the UI thread.
type Receiver = Rc<dyn Fn(Raw)>;

thread_local! {
    /// Live workers on the UI thread, by id.
    static WORKERS: RefCell<HashMap<u64, Receiver>> = RefCell::new(HashMap::new());
}

/// Hand a backend event to worker `id`. Called on the UI thread; a worker that
/// has been terminated or dropped is no longer listed and drops it.
pub(crate) fn deliver(id: u64, raw: Raw) {
    let receiver = WORKERS.with(|w| w.borrow().get(&id).cloned());
    if let Some(receiver) = receiver {
        receiver(raw);
    }
}

/// Unlist worker `id` and stop its backend. Shared by [`Inner::end`] and
/// `Worker`'s `Drop`, which cannot name `Out: WorkerMessage`.
fn end(id: u64, handle: &RefCell<Option<backend::Handle>>) {
    WORKERS.with(|w| w.borrow_mut().remove(&id));
    if let Some(handle) = handle.borrow_mut().take() {
        handle.terminate();
    }
}

struct Inner<Out> {
    id: u64,
    handle: RefCell<Option<backend::Handle>>,
    inbox: Inbox<Out>,
}

impl<Out: WorkerMessage> Inner<Out> {
    fn receive(&self, raw: Raw) {
        if self.inbox.is_ended() {
            return;
        }
        let event = match raw {
            Raw::Reply(bytes) => match Out::from_bytes(bytes) {
                Some(msg) => WorkerEvent::Message(msg),
                None => WorkerEvent::Error("a reply could not be decoded".into()),
            },
            Raw::Error(e) => WorkerEvent::Error(e),
            Raw::Failed(e) => {
                self.end();
                WorkerEvent::Error(e)
            }
        };
        self.inbox.push(event);
    }

    fn end(&self) {
        self.inbox.end();
        end(self.id, &self.handle);
    }
}

/// A background worker, held on the UI thread. See the [module docs](self).
///
/// Not `Send`. Dropping it terminates the worker.
pub struct Worker<In, Out> {
    inner: Rc<Inner<Out>>,
    _in: PhantomData<fn(In)>,
}

impl<In: WorkerMessage, Out: WorkerMessage> Worker<In, Out> {
    /// Start a worker that calls `handler` once per message.
    ///
    /// `handler` is a function, not a closure: on the web it runs in another
    /// wasm instance, where nothing it captured would exist. State it keeps
    /// between messages goes in a `thread_local!`.
    ///
    /// Spawned while a component renders, the worker is terminated when the
    /// component unmounts.
    ///
    /// Called inside a worker (see [`is_worker`]) it starts nothing: the
    /// `Worker` it returns has ended, and its [`next`](Self::next) yields one
    /// [`WorkerEvent::Error`] saying why. On the web this is what stops an app
    /// whose start function spawns a worker from spawning one per instance.
    pub fn spawn(handler: fn(In, &Replies<Out>)) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let inner = Rc::new(Inner {
            id,
            handle: RefCell::new(None),
            inbox: Inbox::new(),
        });
        if is_worker() {
            // On the web the app's start function runs again in every worker
            // instance, so a worker it spawns would spawn itself without end.
            // Refused on both backends: a worker spawns no worker.
            const REFUSED: &str = "Worker::spawn was called inside a worker; a worker cannot spawn \
                 workers (on the web the app's start function runs again in each worker: \
                 check rinch::worker::is_worker() there)";
            tracing::warn!("{REFUSED}");
            inner.inbox.push(WorkerEvent::Error(REFUSED.into()));
            inner.inbox.end();
            return Self {
                inner,
                _in: PhantomData,
            };
        }
        let weak: Weak<Inner<Out>> = Rc::downgrade(&inner);
        let receiver: Receiver = Rc::new(move |raw| {
            if let Some(inner) = weak.upgrade() {
                inner.receive(raw);
            }
        });
        WORKERS.with(|w| w.borrow_mut().insert(id, receiver));
        *inner.handle.borrow_mut() = backend::spawn::<In, Out>(id, handler);

        let weak = Rc::downgrade(&inner);
        rinch_core::reactive::on_cleanup(move || {
            if let Some(inner) = weak.upgrade() {
                inner.end();
            }
        });
        Self {
            inner,
            _in: PhantomData,
        }
    }

    /// Send a message. Messages are handled one at a time, in order. Ignored
    /// once the worker has ended.
    pub fn send(&self, msg: In) {
        if let Some(handle) = self.inner.handle.borrow().as_ref() {
            handle.send(msg.into_bytes());
        }
    }

    /// Hand `object` over to the worker's instance, where the messages after
    /// this one find it with [`take_object`]. For once the worker has answered.
    #[cfg(all(surface_worker, web_gpu))]
    pub(crate) fn give_object(&self, object: &wasm_bindgen::JsValue) {
        if let Some(handle) = self.inner.handle.borrow().as_ref() {
            handle.give_object(object);
        }
    }

    /// Receive the worker's events with a callback, on the UI thread, one
    /// [`batch`](rinch_core::batch) each. Replaces an earlier callback.
    /// Events that arrive while a callback is set do not reach
    /// [`next`](Self::next); events that arrived before it stay there.
    ///
    /// Registered while a component renders, the callback stops being called
    /// when that component unmounts, and the worker's events from then on are
    /// dropped (not kept for `next`) until `on_event` is called again.
    pub fn on_event(&self, f: impl Fn(WorkerEvent<Out>) + 'static) {
        self.inner.inbox.on_event(Rc::new(f));
    }

    /// The next event, awaited — inside [`spawn_local`](rinch_core::spawn_local)
    /// say. `None` once the worker has ended (terminated, dropped with its
    /// component, or failed) and every event it sent before has been read.
    /// Several tasks may wait at once: each event goes to one of them, and all
    /// see the end.
    pub async fn next(&self) -> Option<WorkerEvent<Out>> {
        self.inner.inbox.next().await
    }

    /// Stop the worker: on the web at once, on the desktop when the running
    /// handler returns (see [`Replies::is_terminated`]). Messages not yet
    /// handled are dropped, with the tasks and timers the handler left behind, and no event arrives afterwards; a pending
    /// [`next`](Self::next) resolves to `None` once the events already
    /// received are read.
    pub fn terminate(&self) {
        self.inner.end();
    }

    /// Whether the worker has ended (terminated, or failed).
    pub fn is_ended(&self) -> bool {
        self.inner.inbox.is_ended()
    }
}

impl<In, Out> Drop for Worker<In, Out> {
    fn drop(&mut self) {
        end(self.inner.id, &self.inner.handle);
    }
}
