//! File dialogs that leave the event loop running (#3146).
//!
//! [`start`] answers a [`Pending`] future at once and the dialog is shown
//! beside the loop, not inside the caller:
//!
//! 1. The request becomes a [`Ticket`]. Where a desktop runtime drains the
//!    native-event queue, the ticket goes to it
//!    (`RinchNativeEvent::ShowFileDialog`, sent for the caller's document), and
//!    the runtime shows it on the main thread, parented to that document's
//!    window, which ignores input until the dialog closes ([`modal`]). A
//!    `TestApp` on the thread takes it instead, for the test to answer, so a
//!    test never opens a real dialog. Anywhere else (no runtime: before
//!    `App::run`, an embed host, no `windowing`) it is shown at once,
//!    unparented, from the calling thread.
//! 2. Showing it ([`Ticket::show`]) asks the [backend](begin) for rfd's
//!    asynchronous dialog **on the event thread** (`shell::event_host`; today
//!    the caller's own, the main thread), which is where macOS
//!    begins its sheet (rfd's `AsyncFileDialog` is a sheet on the parent there,
//!    so AppKit keeps the run loop going and blocks only the parent's input).
//!    That future is then driven on a short-lived `rinch-dialog` thread, inside
//!    the portal runtime (#1526): on Linux and the BSDs rfd's portal (or
//!    zenity) request runs there; on Windows rfd shows the dialog on a thread
//!    of its own, owned by the parent, which Windows disables meanwhile.
//! 3. When it closes, the answer is sent back to the thread that showed it
//!    ([`HostThread`]: the main thread, or a `TestApp`'s), where the window's
//!    input comes back and the future resolves, in one main-thread callback.
//!    A dialog that holds no window resolves its future from its own thread.
//!
//! **A dropped future** (its component unmounted, an aborted task) cannot close
//! the native dialog: rfd has no way to. The dialog stays up until the user
//! closes it, its window keeps ignoring input meanwhile, and its answer is
//! dropped. A task that must see the answer whatever happens to its component
//! is spawned under `unowned` (the `spawn_local` rule).

use super::request::{Answer, Request};
use crate::shell::event_host::ask_event_thread;
use rinch_core::HostThread;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

pub(crate) mod modal;

/// A dialog being shown: resolves once with what it answered.
pub(crate) type DialogFuture = Pin<Box<dyn Future<Output = Answer> + Send>>;

/// Where an answer lands, shared by the future and the dialog.
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    answer: Option<Answer>,
    finished: bool,
    waker: Option<Waker>,
}

impl Shared {
    /// Give the future its answer. Only the first call counts.
    fn finish(&self, answer: Answer) {
        let waker = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.finished {
                return;
            }
            state.finished = true;
            state.answer = Some(answer);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// A file dialog's answer, once it closes: the paths chosen, or `None` when it
/// was cancelled or could not be shown.
pub(crate) struct Pending {
    shared: Arc<Shared>,
}

impl Future for Pending {
    type Output = Answer;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Answer> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match state.answer.take() {
            Some(answer) => Poll::Ready(answer),
            None => {
                state.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// A dialog waiting to be shown, on its way to whoever shows it.
///
/// `Clone` (native events are), but shown at most once: the first
/// [`show`](Self::show) or [`answer`](Self::answer) takes it. One never shown
/// answers `None` when the last clone drops.
///
/// `pub` only because the public `RinchNativeEvent` carries it; its module is
/// the crate's own, so nothing outside can name or make one.
#[derive(Clone)]
pub struct Ticket(Arc<TicketInner>);

struct TicketInner {
    /// The dialog to show; taken by whoever shows or answers it.
    job: Mutex<Option<Request>>,
    shared: Arc<Shared>,
}

impl Drop for TicketInner {
    fn drop(&mut self) {
        let unshown = self
            .job
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .is_some();
        if unshown {
            self.shared.finish(None);
        }
    }
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = self.request().map(|r| r.kind);
        f.debug_tuple("Ticket").field(&kind).finish()
    }
}

impl Ticket {
    /// A dialog for `request`, asked for on this thread, and the future its
    /// answer resolves.
    pub(crate) fn new(request: Request) -> (Self, Pending) {
        let shared = Arc::new(Shared::default());
        let ticket = Ticket(Arc::new(TicketInner {
            job: Mutex::new(Some(request)),
            shared: shared.clone(),
        }));
        (ticket, Pending { shared })
    }

    /// What it asks for; `None` once it has been shown or answered.
    pub(crate) fn request(&self) -> Option<Request> {
        self.lock_job().clone()
    }

    fn lock_job(&self) -> std::sync::MutexGuard<'_, Option<Request>> {
        self.0.job.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Answer it without showing anything (a test's dialog). `false` when it
    /// was shown or answered already.
    #[cfg(any(test, all(feature = "testing", feature = "windowing")))]
    pub(crate) fn answer(&self, answer: Answer) -> bool {
        if self.lock_job().take().is_none() {
            return false;
        }
        self.0.shared.finish(answer);
        true
    }

    /// Show the dialog, parented to `parent`, with the window of the document
    /// `modal_doc` ignoring input until it closes. Call on the interface's
    /// thread; the dialog is begun on the event thread (macOS begins a sheet
    /// there), which is asked for it. Returns as soon as it has begun; a no-op when it was shown
    /// or answered already.
    ///
    /// With a `modal_doc`, the answer comes back to this thread (whose
    /// windows' hold is this thread's: `modal` is per thread), in one
    /// main-thread callback that gives the window its input back and resolves
    /// the future; so call it only on a thread that drains those (the main
    /// thread, a `TestApp`'s). With none, nothing here waits for the answer:
    /// the dialog's thread resolves the future itself, so it resolves where
    /// nothing drains the queue too (a tool with no event loop).
    pub(crate) fn show(&self, parent: Option<&dyn Parent>, modal_doc: Option<u64>) {
        let Some(request) = self.lock_job().take() else {
            return;
        };
        let shared = self.0.shared.clone();
        let done_shared = shared.clone();
        let done: Box<dyn FnOnce(Answer) + Send> = match modal_doc {
            Some(doc) => {
                let here = HostThread::current();
                Box::new(move |answer| {
                    here.dispatch(Box::new(move || {
                        modal::end(doc);
                        done_shared.finish(answer);
                    }));
                })
            }
            None => Box::new(move |answer| done_shared.finish(answer)),
        };
        // A backend that panics while it begins the dialog (rfd's macOS one,
        // asked off the main thread with no app running) answers cancelled,
        // as one that panics later does, and holds no window: the hold
        // begins once the dialog has.
        let begun = match parent {
            Some(parent) => parent.begin(request),
            None => ask_event_thread(move |_| begin(&request, &|dialog| dialog)).unwrap_or(None),
        };
        let Some(future) = begun else {
            shared.finish(None);
            return;
        };
        if let Some(doc) = modal_doc {
            modal::begin(doc);
        }
        drive(future, done);
    }
}

/// Start a dialog for `request` and answer its future; see the module docs.
pub(crate) fn start(request: Request) -> Pending {
    let (ticket, pending) = Ticket::new(request);
    #[cfg(feature = "windowing")]
    let Some(ticket) = crate::shell::rinch_runtime::send_file_dialog(ticket) else {
        return pending;
    };
    ticket.show(None, None);
    pending
}

/// Drive `future` to its answer on a `rinch-dialog` thread, then call `done`
/// there. A thread that cannot be made, or a dialog that panics, answers
/// `None`, so the window it holds always gets its input back.
fn drive(future: DialogFuture, done: Box<dyn FnOnce(Answer) + Send>) {
    let done = Arc::new(Mutex::new(Some(done)));
    let finish = {
        let done = done.clone();
        move |answer: Answer| {
            let done = done.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(done) = done {
                done(answer);
            }
        }
    };
    let on_thread = finish.clone();
    let spawned = std::thread::Builder::new()
        .name("rinch-dialog".into())
        .spawn(move || {
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                super::portal_runtime::run(|| pollster::block_on(future))
            }))
            .unwrap_or_else(|_| {
                tracing::warn!("rinch dialogs: the file dialog panicked; answered as cancelled");
                None
            });
            on_thread(answer);
        });
    if let Err(e) = spawned {
        tracing::warn!("rinch dialogs: no thread for the file dialog ({e}); answered as cancelled");
        finish(None);
    }
}

/// The window a dialog is parented to.
pub(crate) trait Parent {
    /// Begin `request`'s dialog with this window as its parent, on the
    /// window's own thread: only there does its handle name it, and macOS
    /// begins the sheet there. `None` when it could not be begun.
    fn begin(&self, request: Request) -> Option<DialogFuture>;
}

/// A winit window as a dialog's parent.
#[cfg(feature = "windowing")]
pub(crate) struct WinitParent<'a>(pub(crate) &'a dyn winit::window::Window);

#[cfg(feature = "windowing")]
impl Parent for WinitParent<'_> {
    fn begin(&self, request: Request) -> Option<DialogFuture> {
        crate::shell::event_host::ask_window(self.0, move |window| {
            begin(&request, &|dialog| dialog.set_parent(&window))
        })
        .unwrap_or(None)
    }
}

/// Gives rfd's dialog its parent, or leaves it with none.
type SetParent<'a> = &'a dyn Fn(rfd::AsyncFileDialog) -> rfd::AsyncFileDialog;

/// Begin `request`'s dialog, on the event thread: rfd's asynchronous one, or
/// a test's own ([`backend::set`]). `None` when the backend panicked, which is
/// not to end that thread.
fn begin(request: &Request, set_parent: SetParent<'_>) -> Option<DialogFuture> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match backend::get() {
        Some(fake) => fake(request),
        None => show_rfd(request, set_parent),
    }))
    .inspect_err(|_| {
        tracing::warn!("rinch dialogs: the file dialog panicked; answered as cancelled");
    })
    .ok()
}

/// rfd's asynchronous dialog for `request`, begun now.
fn show_rfd(request: &Request, set_parent: SetParent<'_>) -> DialogFuture {
    use super::request::FileDialogKind as K;
    let dialog = set_parent(request.to_rfd_async());
    let paths = |handles: Option<Vec<rfd::FileHandle>>| {
        handles.map(|h| h.iter().map(|h| h.path().to_path_buf()).collect())
    };
    let one = |handle: Option<rfd::FileHandle>| handle.map(|h| vec![h.path().to_path_buf()]);
    // Each call begins the dialog where rfd's backend begins it (the macOS
    // sheet, the Windows thread) and is otherwise lazy (the portal request):
    // the `rinch-dialog` thread's first poll sends it.
    match request.kind {
        K::PickFile => {
            let f = dialog.pick_file();
            Box::pin(async move { one(f.await) })
        }
        K::PickFiles => {
            let f = dialog.pick_files();
            Box::pin(async move { paths(f.await) })
        }
        K::SaveFile => {
            let f = dialog.save_file();
            Box::pin(async move { one(f.await) })
        }
        K::PickFolder => {
            let f = dialog.pick_folder();
            Box::pin(async move { one(f.await) })
        }
        K::PickFolders => {
            let f = dialog.pick_folders();
            Box::pin(async move { paths(f.await) })
        }
    }
}

/// The dialog backend a test puts in rfd's place, per thread.
pub(crate) mod backend {
    use super::{DialogFuture, Request};
    use std::cell::RefCell;
    use std::rc::Rc;

    type Fake = Rc<dyn Fn(&Request) -> DialogFuture>;

    thread_local! {
        static FAKE: RefCell<Option<Fake>> = const { RefCell::new(None) };
    }

    pub(super) fn get() -> Option<Fake> {
        FAKE.try_with(|f| f.borrow().clone()).ok().flatten()
    }

    /// Show this thread's dialogs with `fake` instead of rfd, until the
    /// guard drops.
    #[cfg(test)]
    pub(crate) fn set(fake: impl Fn(&Request) -> DialogFuture + 'static) -> Guard {
        FAKE.with(|f| *f.borrow_mut() = Some(Rc::new(fake)));
        Guard(())
    }

    #[cfg(test)]
    pub(crate) struct Guard(());

    #[cfg(test)]
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = FAKE.try_with(|f| f.borrow_mut().take());
        }
    }
}

#[cfg(test)]
#[path = "pending_tests.rs"]
mod tests;
