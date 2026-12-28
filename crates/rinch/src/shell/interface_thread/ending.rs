//! How a program with an interface thread ends: the interface's own end, seen
//! by the event thread without waiting for it, and the end of a program whose
//! interface no longer answers.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use winit::window::WindowId;

use super::closes::Closes;
use crate::RunError;
use crate::shell::event_host::dialogs::Dialogs;

/// How long the end of an event loop that failed under the interface waits
/// for the interface to end too.
pub(super) const LATE: Duration = Duration::from_secs(5);

pub(super) type Outcome = Result<Result<(), RunError>, Box<dyn Any + Send>>;

#[derive(Default)]
struct Ended {
    over: bool,
    outcome: Option<Outcome>,
}

/// Whether the interface's thread is over, thread-locals included.
#[derive(Default)]
pub(super) struct Ending {
    ended: Mutex<Ended>,
    changed: Condvar,
}

impl Ending {
    /// Join `interface` on a thread of its own, which then calls `wake`: the
    /// event thread goes on answering until the last thread-local of the
    /// interface is dropped.
    pub(super) fn watch(
        self: &Arc<Self>,
        interface: JoinHandle<Result<(), RunError>>,
        wake: impl FnOnce() + Send + 'static,
    ) {
        let ending = self.clone();
        std::thread::Builder::new()
            .name("rinch-interface-end".into())
            .spawn(move || {
                let outcome = interface.join();
                {
                    let mut ended = ending.ended.lock().unwrap_or_else(PoisonError::into_inner);
                    ended.over = true;
                    ended.outcome = Some(outcome);
                }
                ending.changed.notify_all();
                wake();
            })
            .expect("a thread to wait for the interface's end");
    }

    pub(super) fn is_over(&self) -> bool {
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .over
    }

    /// Wait at most `limit` for the end. Only once the event loop is over.
    pub(super) fn wait_over(&self, limit: Duration) -> bool {
        let ended = self.ended.lock().unwrap_or_else(PoisonError::into_inner);
        self.changed
            .wait_timeout_while(ended, limit, |e| !e.over)
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .over
    }

    /// What the interface's thread ended with, once.
    pub(super) fn take_outcome(&self) -> Option<Outcome> {
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .outcome
            .take()
    }
}

/// What to do about an interface that does not answer
/// ([`App::on_unresponsive`](crate::App::on_unresponsive)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unresponsive {
    /// Go on: a later request to close the window asks again.
    Wait,
    /// End the process with status 1, without waiting for the interface.
    /// What the interface has not saved is lost.
    Exit,
}

/// The app's handler, which runs on a thread of its own.
pub(crate) type Handler = Box<dyn Fn() -> Unresponsive + Send>;

/// Decides when the interface is unresponsive, and asks the app.
pub(super) struct Watch {
    pub(super) closes: Closes,
    handler: Arc<Mutex<Option<Handler>>>,
    asking: Arc<AtomicBool>,
    /// Ends the process.
    exit: Arc<dyn Fn() + Send + Sync>,
}

impl Watch {
    pub(super) fn new(
        handler: Option<Handler>,
        exit: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            closes: Closes::default(),
            handler: Arc::new(Mutex::new(handler)),
            asking: Arc::default(),
            exit: Arc::new(exit),
        })
    }

    /// The user asked `window` to close at `now`. Never waits: the handler
    /// gets a thread, one at a time, for as long as it likes.
    pub(super) fn close_requested(
        self: &Arc<Self>,
        window: WindowId,
        now: Instant,
        dialogs: Dialogs,
    ) {
        if !self.closes.requested(window, now, dialogs) || self.asking.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let this = self.clone();
        let spawned = std::thread::Builder::new()
            .name("rinch-unresponsive".into())
            .spawn(move || this.ask(window));
        if let Err(e) = spawned {
            tracing::error!("rinch: no thread to ask about an unresponsive interface: {e}");
            self.asking.store(false, Ordering::Release);
        }
    }

    fn ask(&self, window: WindowId) {
        let action = {
            // Only this thread takes it: `asking` admits one.
            let handler = self.handler.lock().unwrap_or_else(PoisonError::into_inner);
            match &*handler {
                Some(handler) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(handler))
                    .unwrap_or(Unresponsive::Exit),
                None => Unresponsive::Exit,
            }
        };
        match action {
            // The interface answered while the app thought: it is well, and
            // what it has not saved is not to be lost.
            Unresponsive::Exit if !self.closes.is_waiting(window) => {
                tracing::warn!("rinch: the interface answers again; the process goes on");
            }
            Unresponsive::Exit => {
                tracing::error!("rinch: the interface does not answer; the process ends");
                (self.exit)();
            }
            Unresponsive::Wait => self.closes.wait_on(Instant::now()),
        }
        self.asking.store(false, Ordering::Release);
    }
}

#[cfg(test)]
#[path = "ending_tests.rs"]
mod tests;
