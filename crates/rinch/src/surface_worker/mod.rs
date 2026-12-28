//! A surface drawn on a thread of its own, from one piece of code on the
//! desktop and the web (#3894, stage W1 of `docs/design/interface-threads.md`).
//!
//! A [`SurfaceWorker`] is a value that hears the surface's input and the app's
//! messages and draws frames with the GPU, one step at a time. rinch runs the
//! steps away from the interface, so frames go on while the interface is busy:
//!
//! ```ignore
//! use rinch::prelude::*;
//! use rinch::surface_worker::{Next, SurfaceWorker, SurfaceWorkerContext, SurfaceWorkerHandle};
//!
//! struct Game { speed: f32, angle: f32, gpu: Option<Pipelines> }
//!
//! impl SurfaceWorker for Game {
//!     type Init = String;
//!     type Message = String;
//!     type Reply = String;
//!
//!     fn start(level: String, _cx: &SurfaceWorkerContext<String>) -> Self { Game::load(&level) }
//!     fn input(&mut self, input: &RawInput) { /* keys, buttons, motion, in order */ }
//!     fn message(&mut self, speed: String) { self.speed = speed.parse().unwrap_or(1.0); }
//!     fn frame(&mut self, frame: &GpuSurfaceFrame<'_>) -> Next {
//!         let gpu = Pipelines::for_frame(&mut self.gpu, frame); // new when `generation` is
//!         frame.submit([gpu.draw(frame.target, self.angle)]);
//!         Next::Frame
//!     }
//! }
//!
//! #[component]
//! fn app() -> NodeHandle {
//!     let game = SurfaceWorkerHandle::<Game>::new("level-1".into());
//!     rsx! { div { style: "width: 640px; height: 480px;", RenderSurface { surface: game.surface() } } }
//! }
//! ```
//!
//! - **Desktop** (feature `gpu`): a thread, which draws into a pool of three
//!   textures and publishes them. While the interface is stuck they are shown
//!   if the window has a presenter thread (`App::presenter_thread`), and input
//!   arrives if the interface has a thread of its own
//!   (`run_on_interface_thread`).
//! - **Web**: a Web Worker with an `OffscreenCanvas` and a WebGPU device of its
//!   own, made as [`rinch::worker`](crate::worker) makes one, on its
//!   conditions: a second instance of the app's module, glue built for
//!   `--target web`, `blob:` workers allowed. No shared memory and no
//!   cross-origin isolation.
//! - **Web, where a worker cannot draw** (no `OffscreenCanvas`, no WebGPU in
//!   workers, no worker to be had): the same steps in turn on the page's thread.
//!
//! [`SurfaceWorkerHandle::status`] says which it is.
//!
//! Only plain data crosses, as bytes through
//! [`WorkerMessage`], so what works on the
//! desktop works on the web. A worker's statics and thread-locals are its own on
//! the web; do not rely on sharing them with the interface.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rinch_core::reactive::unowned;

use crate::raw_input::{RawInput, RawInputControl, RawInputOptions};
use crate::render_surface::{GpuSurfaceFrame, RenderSurfaceHandle, create_render_surface};
use crate::worker::{Inbox, WorkerEvent, WorkerMessage};

#[cfg(feature = "gpu-renderer")]
mod native;
#[cfg(feature = "gpu-renderer")]
mod pool;
#[cfg(feature = "gpu-renderer")]
use native as backend;
#[cfg(feature = "gpu-renderer")]
pub(crate) use native::FinishAtExit;

#[cfg(web_gpu)]
mod in_turn;
#[cfg(web_gpu)]
mod instance;
#[cfg(web_gpu)]
mod web;
#[cfg(web_gpu)]
use web as backend;

mod steps;
#[cfg(any(web_gpu, test))]
mod wire;

#[cfg(all(test, feature = "gpu-renderer"))]
pub(crate) mod tests;

/// A surface's drawing, run away from the interface: see the
/// [module](crate::surface_worker).
///
/// The value is made, used and (on the desktop) dropped on one thread, so it
/// may hold what is not `Send`. Its methods are called one at a time; each does
/// a step and returns. A method that does not return holds up this surface and
/// nothing else, but the worker cannot be stopped on the desktop until it does.
pub trait SurfaceWorker: Sized + 'static {
    /// What it is made from.
    type Init: WorkerMessage;
    /// What the app sends it ([`SurfaceWorkerHandle::send`]); `()` for nothing.
    type Message: WorkerMessage;
    /// What it sends the app ([`SurfaceWorkerContext::reply`]); `()` for nothing.
    type Reply: WorkerMessage;

    /// Make the worker, on its own thread, before anything else is called.
    ///
    /// There is no GPU here: a surface can wait for one, lose it, or never have
    /// one. Make pipelines in [`frame`](Self::frame), whenever its `generation`
    /// is new. `cx` can be cloned and kept.
    fn start(init: Self::Init, cx: &SurfaceWorkerContext<Self::Reply>) -> Self;

    /// The surface's next input event, in the one order in which input happened:
    /// what a [raw input handler](RenderSurfaceHandle::set_raw_input_handler) hears.
    fn input(&mut self, input: &RawInput) {
        let _ = input;
    }

    /// The app's next message. Messages and input arrive in the order they were
    /// sent.
    fn message(&mut self, message: Self::Message) {
        let _ = message;
    }

    /// Draw one frame into `frame.target`, submitting with
    /// [`GpuSurfaceFrame::submit`], and say when to draw the next.
    ///
    /// It is called when there is something to draw for: after the start, input,
    /// a message, a new size, a new device or
    /// [`request_frame`](SurfaceWorkerContext::request_frame) (the context's or
    /// the [handle's](SurfaceWorkerHandle::request_frame)), and after a frame
    /// that answered [`Next::Frame`]; at most once for each frame the screen
    /// shows. Not while the surface is unmounted, has no size, is out of view
    /// or in a hidden window; what happened meanwhile is drawn once when it is
    /// back. (On the web a surface scrolled out of view still draws.)
    fn frame(&mut self, frame: &GpuSurfaceFrame<'_>) -> Next;
}

/// When a [`SurfaceWorker`] draws again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Next {
    /// At the screen's next frame.
    Frame,
    /// When something happens: input, a message, a new size, or
    /// [`SurfaceWorkerContext::request_frame`].
    Wait,
}

/// How a [`SurfaceWorkerHandle`] is made; the default is
/// [`SurfaceWorkerHandle::new`]'s.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct SurfaceWorkerOptions {
    /// Which keys the worker hears, and whether a press on the surface gives it
    /// the keyboard.
    pub input: RawInputOptions,
    /// Tests: run the steps in turn on the page's thread, as where a worker
    /// cannot draw.
    #[cfg(web_gpu)]
    in_turn: bool,
}

impl SurfaceWorkerOptions {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set [`input`](Self::input).
    pub fn input(mut self, input: RawInputOptions) -> Self {
        self.input = input;
        self
    }

    /// For tests of the fallback in a browser whose workers can draw.
    #[cfg(web_gpu)]
    #[doc(hidden)]
    pub fn __in_turn(mut self) -> Self {
        self.in_turn = true;
        self
    }
}

/// Where a surface worker's steps run: [`SurfaceWorkerHandle::status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SurfaceWorkerStatus {
    /// It has not started. What is sent to it meanwhile is kept, in order.
    Starting,
    /// On a thread of its own.
    OwnThread,
    /// In turn on the interface's thread, because a worker cannot draw here
    /// (web only). Its frames wait while that thread is busy.
    InterfaceThread,
    /// It runs, hears input and messages and can reply, but there is no GPU to
    /// draw with: the software renderer, or a browser without WebGPU. The app
    /// was told with a [`WorkerEvent::Error`]. A device that comes later is
    /// drawn with.
    NoGpu,
    /// It has ended: stopped, unmounted with its component, or panicked.
    Ended,
}

/// What a [`SurfaceWorker`] can ask of the interface, from any of its methods.
/// Clones are the same context, and can be used later from what the worker left
/// running (a thread on the desktop, a task on the web).
pub struct SurfaceWorkerContext<R> {
    link: Arc<dyn Link>,
    _reply: std::marker::PhantomData<fn(R)>,
}

impl<R> Clone for SurfaceWorkerContext<R> {
    fn clone(&self) -> Self {
        Self::new(self.link.clone())
    }
}

impl<R> std::fmt::Debug for SurfaceWorkerContext<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurfaceWorkerContext")
            .finish_non_exhaustive()
    }
}

impl<R> SurfaceWorkerContext<R> {
    fn new(link: Arc<dyn Link>) -> Self {
        Self {
            link,
            _reply: std::marker::PhantomData,
        }
    }

    /// Have [`frame`](SurfaceWorker::frame) called at the screen's next frame,
    /// after [`Next::Wait`].
    pub fn request_frame(&self) {
        self.link.request_frame();
    }

    /// Lock the pointer to the surface, as
    /// [`RawInputControl::request_lock`]: the answer is
    /// [`RawInput::LockGained`]. A browser grants it only shortly after a click
    /// or key press.
    pub fn request_lock(&self) {
        self.link.lock(true);
    }

    /// Give the pointer back: the answer is [`RawInput::LockLost`].
    pub fn release_lock(&self) {
        self.link.lock(false);
    }
}

impl<R: WorkerMessage> SurfaceWorkerContext<R> {
    /// Send `reply` to the app, where [`SurfaceWorkerHandle::on_event`] or
    /// [`next`](SurfaceWorkerHandle::next) has it. Dropped once the worker has
    /// ended.
    pub fn reply(&self, reply: R) {
        self.link.say(FromWorker::Reply(reply.into_bytes()));
    }
}

/// The worker's way back to the interface, by where it runs.
trait Link: Send + Sync {
    fn say(&self, said: FromWorker);
    fn request_frame(&self);
    fn lock(&self, on: bool);
}

/// What a worker says to its handle.
#[derive(Debug, Clone, PartialEq)]
enum FromWorker {
    Reply(Vec<u8>),
    /// It goes on.
    Error(String),
    /// It has ended by itself.
    #[cfg_attr(web_gpu, allow(dead_code))]
    Failed(String),
    /// No frame can be drawn, for want of a GPU.
    NoGpu(String),
    /// There is a GPU to draw with, after all or (the web's worker, which may
    /// have the canvas then) at the start.
    CanDraw,
    #[cfg(any(web_gpu, test))]
    Lock(bool),
}

/// The app's handle to one [`SurfaceWorker`] and its surface. Clones are the
/// same worker.
///
/// Made inside a component, the worker lives until that component unmounts,
/// whether or not the handle is kept. Made elsewhere, until the last clone is
/// dropped. [`stop`](Self::stop) ends it sooner. The surface can unmount and
/// mount again meanwhile: the worker keeps its state and draws no frames while
/// it is away.
///
/// A panic in the worker ends it, with a [`WorkerEvent::Error`] that says so;
/// the surface keeps its last frame. (On the web, one in steps that run on the
/// page's thread ends the page's own instance, as any panic does.)
pub struct SurfaceWorkerHandle<W: SurfaceWorker> {
    inner: Rc<Inner<W>>,
}

impl<W: SurfaceWorker> Clone for SurfaceWorkerHandle<W> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<W: SurfaceWorker> std::fmt::Debug for SurfaceWorkerHandle<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurfaceWorkerHandle")
            .field("surface", &self.inner.surface.id())
            .field("status", &self.status())
            .finish()
    }
}

struct Inner<W: SurfaceWorker> {
    id: u64,
    surface: RenderSurfaceHandle,
    inbox: Inbox<W::Reply>,
    driver: RefCell<Option<backend::Driver>>,
    control: RefCell<Option<RawInputControl>>,
    no_gpu: Cell<bool>,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

type Receiver = Rc<dyn Fn(FromWorker)>;

thread_local! {
    /// Who hears each worker of this interface thread.
    static RECEIVERS: RefCell<HashMap<u64, Receiver>> = RefCell::new(HashMap::new());
}

/// Hand what worker `id` said to its handle, if it still has one.
fn deliver(id: u64, said: FromWorker) {
    let receiver = RECEIVERS.with(|r| r.borrow().get(&id).cloned());
    if let Some(receiver) = receiver {
        receiver(said);
    }
}

impl<W: SurfaceWorker> Inner<W> {
    fn receive(&self, said: FromWorker) {
        if self.inbox.is_ended() {
            return;
        }
        let event = match said {
            FromWorker::Reply(bytes) => match W::Reply::from_bytes(bytes) {
                Some(reply) => WorkerEvent::Message(reply),
                None => WorkerEvent::Error("a reply could not be decoded".into()),
            },
            FromWorker::Error(e) => WorkerEvent::Error(e),
            FromWorker::Failed(e) => {
                self.end();
                WorkerEvent::Error(e)
            }
            FromWorker::NoGpu(e) => {
                self.no_gpu.set(true);
                WorkerEvent::Error(e)
            }
            FromWorker::CanDraw => {
                self.no_gpu.set(false);
                return;
            }
            #[cfg(any(web_gpu, test))]
            FromWorker::Lock(_) => return,
        };
        self.inbox.push(event);
    }

    fn end(&self) {
        // The thread is ending, and its workers with it: nobody is left to hear.
        let _ = RECEIVERS.try_with(|r| r.borrow_mut().remove(&self.id));
        self.inbox.end();
        if let Some(control) = self.control.borrow_mut().take() {
            control.remove();
        }
        let driver = self.driver.borrow_mut().take();
        if let Some(driver) = driver {
            driver.end();
        }
    }
}

impl<W: SurfaceWorker> Drop for Inner<W> {
    fn drop(&mut self) {
        self.end();
    }
}

impl<W: SurfaceWorker> SurfaceWorkerHandle<W> {
    /// Start a worker made from `init`, with a surface of its own. Returns at
    /// once; [`SurfaceWorker::start`] runs on the worker's thread. Mount the
    /// surface with `RenderSurface { surface: handle.surface() }`.
    ///
    /// Not inside a worker (`rinch::worker::is_worker`): the handle has ended
    /// there from the start.
    pub fn new(init: W::Init) -> Self {
        Self::with_options(init, SurfaceWorkerOptions::default())
    }

    /// [`new`](Self::new), with options.
    pub fn with_options(init: W::Init, options: SurfaceWorkerOptions) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let surface = create_render_surface();
        let inner = Rc::new(Inner::<W> {
            id,
            surface: surface.clone(),
            inbox: Inbox::new(),
            driver: RefCell::new(None),
            control: RefCell::new(None),
            no_gpu: Cell::new(false),
        });
        if crate::worker::is_worker() {
            // On the web the app's start function runs again in each worker,
            // which would start workers without end.
            const REFUSED: &str = "SurfaceWorkerHandle::new was called inside a worker; a worker \
                 cannot start workers (see rinch::worker::is_worker)";
            tracing::warn!("{REFUSED}");
            inner.inbox.push(WorkerEvent::Error(REFUSED.into()));
            inner.inbox.end();
            return Self { inner };
        }
        let weak: Weak<Inner<W>> = Rc::downgrade(&inner);
        let receiver: Receiver = Rc::new(move |said| {
            if let Some(inner) = weak.upgrade() {
                inner.receive(said);
            }
        });
        RECEIVERS.with(|r| r.borrow_mut().insert(id, receiver));

        // The worker's life is this handle's to end, not the running scope's.
        let (driver, control) =
            unowned(|| backend::spawn::<W>(id, init.into_bytes(), &surface, options));
        *inner.driver.borrow_mut() = Some(driver);
        *inner.control.borrow_mut() = Some(control);

        // The component owns the worker: it holds it until it unmounts.
        let owned = inner.clone();
        rinch_core::reactive::on_cleanup(move || owned.end());
        Self { inner }
    }

    /// The worker's surface, for the [`RenderSurface`](crate::render_surface::RenderSurface)
    /// component and everything else a surface does (`status`, `set_pace`,
    /// `set_key_handler`, `request_pointer_lock`). Its frames, its textures and
    /// its raw input handler are the worker's: setting others takes them away.
    pub fn surface(&self) -> RenderSurfaceHandle {
        self.inner.surface.clone()
    }

    /// Send the worker a message. Never waits. One sent before the worker has
    /// started is kept for it; one sent after it has ended is dropped.
    pub fn send(&self, message: W::Message) {
        if let Some(driver) = self.inner.driver.borrow().as_ref() {
            driver.send(message.into_bytes());
        }
    }

    /// Have the worker draw at the screen's next frame, though nothing happened.
    pub fn request_frame(&self) {
        if let Some(driver) = self.inner.driver.borrow().as_ref() {
            driver.request_frame();
        }
    }

    /// Hear what the worker says, on this thread: its replies, and an
    /// [`Error`](WorkerEvent::Error) when a message could not be decoded, when
    /// there is no GPU to draw with, and when it ends by itself.
    ///
    /// As [`Worker::on_event`](crate::worker::Worker::on_event): one callback,
    /// for as long as the component that set it is mounted.
    pub fn on_event(&self, f: impl Fn(WorkerEvent<W::Reply>) + 'static) {
        self.inner.inbox.on_event(Rc::new(f));
    }

    /// The next event, where no [`on_event`](Self::on_event) callback takes
    /// them; `None` once the worker has ended and every event was given.
    pub async fn next(&self) -> Option<WorkerEvent<W::Reply>> {
        self.inner.inbox.next().await
    }

    /// End the worker. On the web it stops at once; on the desktop when the
    /// step it is in returns, and its value is then dropped on its thread. The
    /// surface keeps its last frame. Its replies are silenced.
    pub fn stop(&self) {
        self.inner.end();
    }

    /// Where the worker runs. Not reactive: ask when it matters.
    pub fn status(&self) -> SurfaceWorkerStatus {
        if self.inner.inbox.is_ended() {
            return SurfaceWorkerStatus::Ended;
        }
        let status = match self.inner.driver.borrow().as_ref() {
            Some(driver) => driver.status(),
            None => return SurfaceWorkerStatus::Ended,
        };
        if status != SurfaceWorkerStatus::Starting && self.inner.no_gpu.get() {
            return SurfaceWorkerStatus::NoGpu;
        }
        status
    }
}
