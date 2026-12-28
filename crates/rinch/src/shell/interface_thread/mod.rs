//! The interface on a thread of its own (#3893, stage E4 of
//! `docs/design/interface-threads.md`).
//!
//! - **The event thread**, the process's main one, runs winit's loop and owns
//!   the real windows ([`relay`]). It never waits for the interface while the
//!   loop runs.
//! - **The interface thread** builds the app and runs
//!   [`RinchRuntime`](crate::shell::rinch_runtime::RinchRuntime) with
//!   stand-ins for winit's objects ([`run`]). Events reach it through
//!   [`mail`]; what it wants of the OS goes through
//!   [`event_host`](crate::shell::event_host)'s queue.
//!
//! Start: the interface builds the app first, since its options choose the
//! event loop (`App::prefer_x11`), then asks the main thread for the loop and
//! waits; the main thread answers it from the beginning ([`start`]). End:
//! [`ending`].

mod closes;
mod ending;
mod mail;
mod relay;
mod run;
mod start;
#[cfg(test)]
#[path = "start_tests.rs"]
mod start_tests;

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
#[cfg(feature = "gpu-renderer")]
use std::time::Instant;

use winit::event_loop::{EventLoop, EventLoopProxy, EventLoopProxyProvider};

use crate::RunError;
use crate::app_builder::App;
use crate::shell::event_host::{EventHost, Queue, Role, set_role};
use rinch_core::{NodeHandle, RenderScope};

pub(crate) use ending::Handler as UnresponsiveHandler;
pub use ending::Unresponsive;

/// The interface's stack: a main thread has 8 MB or more, a spawned one 2.
const STACK: usize = 16 << 20;

/// The interface asks the main thread to make and run the event loop.
struct StartLoop {
    unresponsive: Option<UnresponsiveHandler>,
    answer: Sender<Result<Started, RunError>>,
}

/// The event loop a runtime runs on: this thread's own, or the event
/// thread's.
pub(crate) enum AppLoop {
    Here(Box<EventLoop>),
    There(Started),
}

impl AppLoop {
    /// The loop for the app being started on this thread.
    pub(crate) fn start() -> Result<Self, RunError> {
        match start_loop() {
            Some(started) => started.map(Self::There),
            None => crate::shell::overlay_window::new_event_loop().map(|l| Self::Here(Box::new(l))),
        }
    }

    /// Wakes the loop the runtime runs on.
    pub(crate) fn create_proxy(&self) -> EventLoopProxy {
        match self {
            Self::Here(event_loop) => event_loop.create_proxy(),
            Self::There(started) => {
                EventLoopProxy::new(Arc::new(WakeInterface(started.mail.clone())))
            }
        }
    }

    /// Run `runtime` to its end, and drop it.
    pub(crate) fn run(
        self,
        runtime: crate::shell::rinch_runtime::RinchRuntime,
    ) -> Result<(), RunError> {
        match self {
            Self::Here(event_loop) => {
                crate::shell::run_error::run_result(event_loop.run_app(runtime))
            }
            Self::There(started) => run::run(&started, runtime),
        }
    }
}

/// The running event loop, as the interface holds it.
pub(crate) struct Started {
    queue: &'static Queue,
    mail: Arc<mail::Mail>,
    watch: Arc<ending::Watch>,
}

#[derive(Debug)]
struct WakeInterface(Arc<mail::Mail>);

impl EventLoopProxyProvider for WakeInterface {
    fn wake_up(&self) {
        self.0.wake();
    }
}

thread_local! {
    /// On an interface thread that has not asked for its loop yet.
    static MAIN: RefCell<Option<Sender<start::FromInterface>>> =
        const { RefCell::new(None) };
    static HERE: Cell<bool> = const { Cell::new(false) };
    static UNRESPONSIVE: RefCell<Option<UnresponsiveHandler>> = const { RefCell::new(None) };
}

/// Whether the calling thread is the interface's own, apart from the event
/// thread.
pub(crate) fn is_here() -> bool {
    HERE.with(Cell::get)
}

/// Whether this process has an interface thread now, whoever asks.
#[cfg_attr(
    not(feature = "file-dialogs"),
    allow(dead_code, reason = "a message dialog asks")
)]
pub(crate) fn is_anywhere() -> bool {
    APART.load(Ordering::Acquire)
}

static APART: AtomicBool = AtomicBool::new(false);

/// While it lives, [`is_anywhere`].
struct Apart;

impl Apart {
    fn begin() -> Self {
        APART.store(true, Ordering::Release);
        Self
    }
}

impl Drop for Apart {
    fn drop(&mut self) {
        APART.store(false, Ordering::Release);
    }
}

/// `App::on_unresponsive`, from the app being started on this thread.
pub(crate) fn set_on_unresponsive(handler: Option<UnresponsiveHandler>) {
    UNRESPONSIVE.with(|u| *u.borrow_mut() = handler);
}

/// On an interface thread: have the main thread make its event loop, and wait
/// for that. `None` on any other thread, which makes its own.
fn start_loop() -> Option<Result<Started, RunError>> {
    let main = MAIN.with(|m| m.borrow_mut().take())?;
    let (answer, wait) = channel();
    let request = StartLoop {
        unresponsive: UNRESPONSIVE.with(|u| u.borrow_mut().take()),
        answer,
    };
    let gone = || RunError::EventLoop("the event thread has ended".into());
    let started = match main.send(start::FromInterface::Start(request)) {
        Ok(()) => wait.recv().unwrap_or_else(|_| Err(gone())),
        Err(_) => Err(gone()),
    };
    if started.is_ok() {
        crate::shell::presenter_choice::set_presenter_threads(true);
    }
    Some(started)
}

/// Run the app `build` makes with its interface on a thread of its own: a slow
/// or stuck interface then delays neither the windows' answers to the desktop
/// nor a [`GameViewport`](crate::prelude::GameViewport)'s picture.
///
/// Call it on the process's main thread, which becomes the event thread.
/// `build` runs on the new thread, so the component, its signals and what they
/// capture need not be `Send`; code that must run on the process's main
/// thread does not belong in them. On the GPU renderer it implies
/// [`App::presenter_thread`].
///
/// On Windows and macOS this is untested: it is written from their
/// documentation and checked by the compiler only.
///
/// An error ends the process with status 1, as [`App::run`] does; see
/// [`try_run_on_interface_thread`] for the ones to expect.
///
/// ```ignore
/// fn main() {
///     rinch::run_on_interface_thread(|| App::new(app).title("Editor").size(1200, 800));
/// }
/// ```
pub fn run_on_interface_thread<F, M>(build: impl FnOnce() -> App<F, M> + Send + 'static)
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
    M: 'static,
{
    crate::shell::run_error::exit_on_run_error(try_run_on_interface_thread(build));
}

/// [`run_on_interface_thread`], returning when the app has ended instead of
/// exiting on an error.
///
/// [`RunError::Unsupported`] for a main window that is a Wayland layer
/// surface on the GPU renderer; otherwise what [`App::try_run`] answers. A panic
/// on the interface thread is resumed on this one.
pub fn try_run_on_interface_thread<F, M>(
    build: impl FnOnce() -> App<F, M> + Send + 'static,
) -> Result<(), RunError>
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
    M: 'static,
{
    if !cfg!(any(freedesktop, target_os = "windows", target_os = "macos")) {
        return Err(RunError::Unsupported(
            "an interface thread is there on the desktop systems only; use App::run".into(),
        ));
    }
    let (to_main, asked) = channel();
    let waker = start::Waker::new(to_main.clone());
    let queue = Queue::new({
        let waker = waker.clone();
        move || waker.wake()
    });
    let _apart = Apart::begin();
    let _closed = CloseAtEnd(queue);
    let interface = std::thread::Builder::new()
        .name("rinch-interface".into())
        .stack_size(STACK)
        .spawn(move || {
            HERE.with(|h| h.set(true));
            MAIN.with(|m| *m.borrow_mut() = Some(to_main));
            set_role(Role::Interface(queue));
            build().try_run()
        })
        .map_err(|e| RunError::EventLoop(format!("no thread for the interface: {e}")))?;
    let ending = Arc::new(ending::Ending::default());
    ending.watch(interface, {
        let waker = waker.clone();
        move || waker.wake()
    });
    let mut host = EventHost::default();
    let outcome = loop {
        match start::wait(&asked, queue, &mut host, &ending) {
            start::Asked::Over(outcome) => break outcome,
            start::Asked::Start(request) => {
                match crate::shell::overlay_window::new_event_loop() {
                    Ok(event_loop) => {
                        return serve(event_loop, request, queue, host, &waker, ending);
                    }
                    // The interface hands it back as its own result.
                    Err(error) => drop(request.answer.send(Err(error))),
                }
            }
        }
    };
    outcome.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Closes the queue however the event thread's part ends, a panic before the
/// loop included: what the interface's thread still asks would wait for ever.
struct CloseAtEnd(&'static Queue);

impl Drop for CloseAtEnd {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Run `event_loop` for the interface, until both are over.
fn serve(
    event_loop: EventLoop,
    request: StartLoop,
    queue: &'static Queue,
    host: EventHost,
    waker: &start::Waker,
    ending: Arc<ending::Ending>,
) -> Result<(), RunError> {
    waker.wakes_loop(event_loop.create_proxy());
    let mail = Arc::new(mail::Mail::default());
    let watch = ending::Watch::new(request.unresponsive, move || {
        end_process(queue);
    });
    set_role(Role::Event);
    let _ = request.answer.send(Ok(Started {
        queue,
        mail: mail.clone(),
        watch: watch.clone(),
    }));
    let ran = crate::shell::run_error::run_result(event_loop.run_app(relay::Relay {
        host,
        queue,
        mail,
        ending: ending.clone(),
        watch,
    }));
    set_role(Role::OneThread);
    match ending.take_outcome() {
        Some(Err(panic)) => std::panic::resume_unwind(panic),
        Some(Ok(result)) => ran.and(result),
        None => ran.and(Err(RunError::EventLoop(
            "the interface thread did not end".into(),
        ))),
    }
}

/// How long the event thread has to do its part of [`end_process`].
const EVENT_THREAD_LIMIT: Duration = Duration::from_secs(1);

/// End the process though the interface is stuck, off the event thread.
///
/// The presenters stop first, as they use the graphics driver; one that the
/// driver holds is not waited for longer than
/// [`PRESENTER_LIMIT`](crate::shell::presenter::PRESENTER_LIMIT) in all.
fn end_process(queue: &'static Queue) {
    let (parted, wait) = channel();
    queue.post_from_anywhere(move |side| {
        #[cfg(feature = "gpu-renderer")]
        let presenters = side.stop_presenters();
        #[cfg(not(feature = "gpu-renderer"))]
        let presenters = ();
        side.hide_windows();
        let _ = parted.send(presenters);
    });
    // No answer: the loop has ended, or does not turn.
    let presenters = wait.recv_timeout(EVENT_THREAD_LIMIT);
    #[cfg(feature = "gpu-renderer")]
    wait_for_presenters(&presenters.unwrap_or_default());
    #[cfg(not(feature = "gpu-renderer"))]
    let _ = presenters;
    // Not `exit`: its handlers would take the graphics driver apart under the
    // interface, which still uses it.
    // SAFETY: `_exit` has no preconditions.
    #[cfg(unix)]
    unsafe {
        libc::_exit(1)
    }
    // SAFETY: the pseudo handle of this process is always valid. This does not
    // return, and no library hears of the end, as with `_exit`.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), 1);
    }
    #[cfg(not(unix))]
    std::process::abort()
}

/// Wait for them all, as long as one may take.
#[cfg(feature = "gpu-renderer")]
fn wait_for_presenters(presenters: &[Arc<crate::shell::presenter::Reports>]) {
    let until = Instant::now() + crate::shell::presenter::PRESENTER_LIMIT;
    for presenter in presenters {
        if !presenter.wait_ended(until.saturating_duration_since(Instant::now())) {
            tracing::error!("rinch: a presenter thread did not end; the process ends anyway");
        }
    }
}
