//! Where the hotkey backend lives, and the way there.
//!
//! macOS's is made of the main thread's run loop and Carbon's application
//! target, so it lives on the event thread (`shell::event_host`): registering
//! waits for its answer, and unregistering is posted. The others keep a thread
//! of their own for the system's events, so theirs lives where the hotkeys are
//! registered, and nothing waits.

use std::cell::RefCell;

use super::backend::{self, BackendImpl};
use super::matcher::BindingKey;
use super::{Backend, HotkeyError};
use crate::shell::event_host::{ask_event_thread, on_event_thread};

thread_local! {
    static BACKEND: RefCell<Option<Box<dyn BackendImpl>>> = const { RefCell::new(None) };
}

/// Whether the backend lives on the event thread.
fn on_the_event_thread() -> bool {
    #[cfg(test)]
    if tests::FORCED.get() {
        return true;
    }
    cfg!(target_os = "macos")
}

/// Run `f` where the backend lives, and wait for its answer; `None` when the
/// event loop it lives on is over.
fn ask<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    if on_the_event_thread() {
        ask_event_thread(move |_| f()).ok()
    } else {
        Some(f())
    }
}

/// Run `f` with the backend, started by the first call.
pub(super) fn with_backend<R: Send + 'static>(
    f: impl FnOnce(&mut dyn BackendImpl) -> Result<R, HotkeyError> + Send + 'static,
) -> Result<R, HotkeyError> {
    ask(move || {
        BACKEND.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                *slot = Some(backend::create()?);
            }
            f(slot.as_mut().expect("just created").as_mut())
        })
    })
    .unwrap_or_else(|| Err(HotkeyError::Platform("the event loop has ended".into())))
}

/// Run `f` with the backend if one was started.
pub(super) fn with_running<R: Send + 'static>(
    f: impl FnOnce(&mut dyn BackendImpl) -> R + Send + 'static,
) -> Option<R> {
    ask(move || BACKEND.with(|b| b.borrow_mut().as_mut().map(|b| f(b.as_mut())))).flatten()
}

/// The running backend's kind, else the one this session would use.
pub(super) fn kind() -> Backend {
    with_running(|b| b.kind()).unwrap_or_else(backend::choose)
}

/// Unbind `key`, without waiting: a hotkey is dropped anywhere, a thread's
/// end included.
pub(super) fn unregister(key: BindingKey) {
    let unregister = move || {
        let _ = BACKEND.try_with(|b| {
            if let Ok(mut b) = b.try_borrow_mut()
                && let Some(b) = b.as_mut()
            {
                b.unregister(key);
            }
        });
    };
    if on_the_event_thread() {
        on_event_thread(move |_| unregister());
    } else {
        unregister();
    }
}

#[cfg(test)]
mod tests;
