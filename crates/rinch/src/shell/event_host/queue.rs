//! The closures the interface thread sends to the event thread.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

use super::{EventSide, LoopGone};

type Command = Box<dyn FnOnce(&mut EventSide<'_>) + Send>;

#[derive(Default)]
struct State {
    commands: VecDeque<Command>,
    /// The event loop is ending or over: nothing sent here runs any more.
    gone: bool,
}

/// One queue for posted closures and round trips, run in order by the event
/// thread. No closure runs, and none is dropped, under its lock.
pub(crate) struct Queue {
    state: Mutex<State>,
    /// Makes the event loop call [`Queue::run`] soon.
    wake: Box<dyn Fn() + Send + Sync>,
    event_thread: ThreadId,
}

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "made and run by the event thread from #3893's stage E4 on"
    )
)]
impl Queue {
    /// The queue of the calling thread, which is the event thread. It lives
    /// as long as the process: a thread-local dropped at any thread's end may
    /// still name it.
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static) -> &'static Self {
        Box::leak(Box::new(Self {
            state: Mutex::default(),
            wake: Box::new(wake),
            event_thread: std::thread::current().id(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queue `f`, or drop it when the loop is gone.
    pub(super) fn post(&self, f: impl FnOnce(&mut EventSide<'_>) + Send + 'static) {
        self.push(Box::new(f));
    }

    /// [`Self::post`] from a thread that is neither the interface nor the
    /// event thread.
    pub(crate) fn post_from_anywhere(&self, f: impl FnOnce(&mut EventSide<'_>) + Send + 'static) {
        self.push(Box::new(f));
    }

    fn push(&self, command: Command) {
        let refused = {
            let mut state = self.state();
            if state.gone {
                Some(command)
            } else {
                state.commands.push_back(command);
                None
            }
        };
        match refused {
            Some(command) => drop(command),
            None => (self.wake)(),
        }
    }

    /// Queue `f` and wait for its answer. A command that is dropped rather
    /// than run (the loop ended, before or during the wait) drops the sender,
    /// which is what ends the wait.
    pub(super) fn ask<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut EventSide<'_>) -> R + Send + 'static,
    ) -> Result<R, LoopGone> {
        debug_assert_ne!(
            std::thread::current().id(),
            self.event_thread,
            "the event thread asked its own queue and would wait for ever"
        );
        let (answer, wait) = mpsc::sync_channel(1);
        self.push(Box::new(move |side| {
            let _ = answer.send(f(side));
        }));
        wait.recv().map_err(|_| LoopGone)
    }

    /// Run everything queued, and what is queued meanwhile. On the event
    /// thread, at its loop's wake.
    ///
    /// A command that panics ends the loop with it, so the queue is closed on
    /// the way out: nothing would run what others wait for.
    pub(crate) fn run(&self, side: &mut EventSide<'_>) {
        struct CloseOnPanic<'a>(&'a Queue);
        impl Drop for CloseOnPanic<'_> {
            fn drop(&mut self) {
                self.0.close();
            }
        }
        let unwinding = CloseOnPanic(self);
        self.run_all(side);
        std::mem::forget(unwinding);
    }

    fn run_all(&self, side: &mut EventSide<'_>) {
        loop {
            // Taken in a statement of its own: the lock is not held while the
            // command runs.
            let next = self.state().commands.pop_front();
            let Some(command) = next else { return };
            command(side);
        }
    }

    /// The loop is ending: what is queued is dropped, whoever waits is
    /// answered [`LoopGone`], and so is every later question.
    pub(crate) fn close(&self) {
        let dropped = {
            let mut state = self.state();
            state.gone = true;
            std::mem::take(&mut state.commands)
        };
        drop(dropped);
    }

    /// How many closures wait.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.state().commands.len()
    }
}
