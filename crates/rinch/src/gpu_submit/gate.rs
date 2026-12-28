//! The gate between threads that submit and a thread that configures a
//! surface: many of the first at once, or the second alone.
//!
//! It is not an `RwLock` because of what its users do:
//!
//! - One thread may take it again while it holds it: a guard inside a guard,
//!   a configure under a guard (a guard held across a call into rinch), a
//!   guard in a callback wgpu runs during a configure. Each is granted at
//!   once.
//! - A thread waiting to configure submits nothing, so the guards it holds
//!   itself do not keep another thread from configuring: two such threads do
//!   not wait for each other.
//! - Every wait has a limit, and goes ahead at its end. A guard held while
//!   its thread waits for the configuring one delays both and no more; what
//!   then fails is a configure, which is tried again.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

/// How long a configure waits for the guards of other threads.
pub(super) const CONFIGURE_WAIT: Duration = Duration::from_millis(250);
/// How long a guard waits for a configure of another thread.
pub(super) const ENTER_WAIT: Duration = Duration::from_secs(1);

pub(super) struct Gate {
    state: Mutex<State>,
    changed: Condvar,
    /// [`CONFIGURE_WAIT`], but for a test.
    configure_wait: Duration,
}

/// The threads at the gate, one entry for each time a thread entered.
struct State {
    submitting: Vec<ThreadId>,
    waiting_to_configure: Vec<ThreadId>,
    configuring: Vec<ThreadId>,
    /// The threads that want to know of others' submissions, and whether
    /// there was one ([`Gate::watch`]).
    watching: Vec<(ThreadId, bool)>,
}

fn leave(threads: &mut Vec<ThreadId>, me: ThreadId) {
    if let Some(at) = threads.iter().rposition(|t| *t == me) {
        threads.swap_remove(at);
    }
}

impl State {
    /// A configure of another thread runs, or waits: a waiting one goes
    /// first, or guards taken in turn by two threads would keep it out.
    fn keeps_out_submits(&self, me: ThreadId) -> bool {
        !self.submitting.contains(&me)
            && !self.configuring.contains(&me)
            && !(self.configuring.is_empty() && self.waiting_to_configure.is_empty())
    }

    /// Another thread configures, or holds a guard and is not itself waiting
    /// here.
    fn keeps_out_configure(&self, me: ThreadId) -> bool {
        self.configuring.iter().any(|t| *t != me)
            || self
                .submitting
                .iter()
                .any(|t| *t != me && !self.waiting_to_configure.contains(t))
    }
}

impl Gate {
    pub(super) const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                submitting: Vec::new(),
                waiting_to_configure: Vec::new(),
                configuring: Vec::new(),
                watching: Vec::new(),
            }),
            changed: Condvar::new(),
            configure_wait: CONFIGURE_WAIT,
        }
    }

    /// One whose configures wait for guards as long as it takes.
    #[cfg(test)]
    pub(super) fn without_configure_limit() -> Self {
        Self {
            configure_wait: Duration::MAX,
            ..Self::new()
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait until `kept_out` is false, `limit` at most.
    fn wait<'a>(
        &self,
        state: MutexGuard<'a, State>,
        limit: Duration,
        kept_out: impl Fn(&State) -> bool,
    ) -> MutexGuard<'a, State> {
        if !kept_out(&state) {
            return state;
        }
        let since = Instant::now();
        let (state, timeout) = self
            .changed
            .wait_timeout_while(state, limit, |s| kept_out(s))
            .unwrap_or_else(PoisonError::into_inner);
        if timeout.timed_out() {
            tracing::debug!(
                "the GPU submit gate went ahead after {:?}: a guard is held too long",
                since.elapsed()
            );
        }
        state
    }

    /// Submissions of this thread, until the answer is dropped.
    pub(super) fn enter(&self) -> Hold<'_> {
        let me = std::thread::current().id();
        let mut state = self.wait(self.lock(), ENTER_WAIT, |s| s.keeps_out_submits(me));
        state.submitting.push(me);
        for (watcher, saw) in &mut state.watching {
            *saw |= *watcher != me;
        }
        Hold { gate: self, me }
    }

    /// Note from now on whether another thread may submit: it holds a guard
    /// already, or takes one. One watch at a time for a thread.
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn watch(&self) -> Watch<'_> {
        let me = std::thread::current().id();
        let mut state = self.lock();
        let saw = state.submitting.iter().any(|t| *t != me);
        state.watching.push((me, saw));
        Watch { gate: self, me }
    }

    /// A configure of this thread, until the answer is dropped.
    // An embed-only build configures no surface: its host does.
    #[cfg_attr(
        not(any(feature = "gpu-renderer", feature = "android-gpu", test)),
        allow(dead_code)
    )]
    pub(super) fn configure(&self) -> Configuring<'_> {
        let me = std::thread::current().id();
        let mut state = self.lock();
        state.waiting_to_configure.push(me);
        // This thread's own guards no longer count: another may go now.
        self.changed.notify_all();
        let mut state = self.wait(state, self.configure_wait, |s| s.keeps_out_configure(me));
        leave(&mut state.waiting_to_configure, me);
        state.configuring.push(me);
        Configuring { gate: self, me }
    }
}

/// [`Gate::enter`]'s. It stays on its thread ([`super::GpuSubmitGuard`]).
pub(super) struct Hold<'a> {
    gate: &'a Gate,
    me: ThreadId,
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        leave(&mut self.gate.lock().submitting, self.me);
        self.gate.changed.notify_all();
    }
}

/// [`Gate::watch`]'s.
#[cfg(feature = "gpu-renderer")]
pub(crate) struct Watch<'a> {
    gate: &'a Gate,
    me: ThreadId,
}

#[cfg(feature = "gpu-renderer")]
impl Watch<'_> {
    /// Whether another thread may have submitted since it began.
    pub(crate) fn saw_others(&self) -> bool {
        let state = self.gate.lock();
        state.watching.iter().any(|(t, saw)| *t == self.me && *saw)
    }
}

#[cfg(feature = "gpu-renderer")]
impl Drop for Watch<'_> {
    fn drop(&mut self) {
        let me = self.me;
        self.gate.lock().watching.retain(|(t, _)| *t != me);
    }
}

/// [`Gate::configure`]'s.
#[allow(dead_code)] // as `Gate::configure`
pub(super) struct Configuring<'a> {
    gate: &'a Gate,
    me: ThreadId,
}

impl Drop for Configuring<'_> {
    fn drop(&mut self) {
        leave(&mut self.gate.lock().configuring, self.me);
        self.gate.changed.notify_all();
    }
}
