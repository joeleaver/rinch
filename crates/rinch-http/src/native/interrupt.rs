//! Ending a request from another thread, whatever it is waiting for.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Shared by a request and whoever may give it up.
#[derive(Clone, Default)]
pub(crate) struct Interrupt(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    given_up: bool,
    /// Ends the wait the request is in, or the next one of the same kind.
    stop: Option<Box<dyn FnOnce() + Send>>,
}

/// The request was given up; nobody is there to be told.
#[derive(Debug)]
pub(super) struct GivenUp;

impl Interrupt {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// End the request: now if it waits for a name or on its connection, and
    /// else before its next step.
    pub(crate) fn give_up(&self) {
        let stop = {
            let mut state = self.lock();
            state.given_up = true;
            state.stop.take()
        };
        if let Some(stop) = stop {
            stop();
        }
    }

    /// Say how to end what the request does from here on. An error if it is
    /// already given up: `stop` would come too late.
    pub(super) fn on_give_up(&self, stop: impl FnOnce() + Send + 'static) -> Result<(), GivenUp> {
        let mut state = self.lock();
        if state.given_up {
            return Err(GivenUp);
        }
        state.stop = Some(Box::new(stop));
        Ok(())
    }
}
