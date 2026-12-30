//! [`shutdown()`]: close every peer made before it, on every thread.
//!
//! Peers and their async calls have ids from one counter ([`next_id`]), and what
//! hangs on a peer (channels, senders, remote tracks, their callbacks) knows its
//! peer's. So "made before the call" is one number, [`BELOW`]. Raising it is the
//! shutdown: from then on, on every thread, a peer below it reads as closed and
//! no callback of it starts ([`is_shut`], asked where a handle is read and where
//! a callback is about to run). What was queued before finds the same answer, so
//! nothing has to be recalled, and a peer that is just being made needs no case
//! of its own.
//!
//! Local tracks and device listeners hang on no peer, and are never asked for: a
//! camera's preview outlives the calls it was sent in.
//!
//! The rest lets go of what is held, and nothing about the promise waits for
//! it: pending calls are woken ([`or_shut`]), the worker closes the peers and
//! tells the far ends, and each thread drops its own entries and callbacks
//! ([`sweep`]), which are `!Send`.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};

use crate::next_id;

/// Every id below it was made before the last [`shutdown()`].
static BELOW: AtomicU64 = AtomicU64::new(0);

/// The calls that wait in [`or_shut`], by a ticket of their own.
static WAITING: Mutex<Option<HashMap<u64, Waker>>> = Mutex::new(None);

fn waiting() -> MutexGuard<'static, Option<HashMap<u64, Waker>>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the peer, or the call on one, with this id was made before a
/// [`shutdown()`].
pub(crate) fn is_shut(id: u64) -> bool {
    id < BELOW.load(Ordering::Acquire)
}

/// From here on every peer made so far is shut. All that process exit does of
/// this module: it touches no lock, no queue and no thread-local.
pub(crate) fn raise() {
    BELOW.fetch_max(next_id(), Ordering::AcqRel);
}

/// Close every peer now, on every thread, and wait (at most about half a second)
/// until the far ends have been told, closes already under way included. On the
/// web it closes every peer at once (the browser sends the closes; there is
/// nothing to wait for). Done automatically at normal process exit on native
/// (see the [crate docs](crate#process-exit)); call it before
/// `std::process::exit` on Windows, or whenever the program is about to stop
/// without returning from `main`.
///
/// It closes the peers made before the call, on whatever thread and in whatever
/// state, silently, with everything that hangs on one: data channels, senders,
/// transceivers and remote tracks.
///
/// - **No callback of theirs starts any more**, those already queued on their
///   thread included. One that another thread is running, or just about to
///   enter, as this is called may finish, also after it has returned.
/// - **Every handle reads as closed or ended** at once.
/// - **Every pending call of theirs finishes**, with
///   [`RtcError::Closed`](crate::RtcError::Closed).
///
/// What hangs on no peer goes on: local tracks, also those a closed peer was
/// sending (a camera's preview stays open; `LocalTrack::stop` ends it), their
/// callbacks, a camera, microphone or screen being opened, and the listeners for
/// device changes and a lost audio output.
///
/// It waits for no other interface thread, and may be called inside a callback.
/// So another thread lets go of its callbacks only when it next runs its queued
/// ones.
///
/// A peer made after the call works as usual.
pub fn shutdown() {
    raise();
    // After the raise: a call that is not in here yet looks again once it is.
    let woken = waiting().take();
    for waker in woken.into_iter().flatten().map(|(_, waker)| waker) {
        waker.wake();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Also queued for the main thread to come: a peer made before `App::run`.
        rinch_core::HostThread::run_on_all(sweep);
        workers::sweep_all();
        crate::native::close_shut_peers();
    }
    sweep();
}

/// Drop what this thread still holds of what is shut.
fn sweep() {
    crate::registry::sweep_shut();
    #[cfg(feature = "media-core")]
    crate::media::level::sweep_shut();
}

/// `fut`, or `None` once a [`shutdown()`] has ended call `id`, whatever `fut` waits
/// for. `id` is taken when the app makes the call, not at the first poll.
pub(crate) async fn or_shut<T>(id: u64, fut: impl Future<Output = T>) -> Option<T> {
    /// Off the list when the call finishes or is dropped.
    struct Ticket(u64);
    impl Drop for Ticket {
        fn drop(&mut self) {
            let waker = waiting().as_mut().and_then(|w| w.remove(&self.0));
            drop(waker);
        }
    }
    let ticket = Ticket(next_id());
    let mut fut = std::pin::pin!(fut);
    std::future::poll_fn(|cx| {
        if is_shut(id) {
            return Poll::Ready(None);
        }
        if let Poll::Ready(v) = fut.as_mut().poll(cx) {
            return Poll::Ready(Some(v));
        }
        let waker = cx.waker().clone();
        let old = waiting().get_or_insert_default().insert(ticket.0, waker);
        drop(old);
        // Listed too late for a shutdown meanwhile to have woken it.
        if is_shut(id) {
            Poll::Ready(None)
        } else {
            Poll::Pending
        }
    })
    .await
}

/// Peer `id` is being made on this thread, which must sweep when it is shut.
pub(crate) fn made_here(#[cfg_attr(target_arch = "wasm32", allow(unused_variables))] id: u64) {
    #[cfg(not(target_arch = "wasm32"))]
    workers::made_here(id);
}

/// The `rinch::worker` loops that have made a peer. The interface threads
/// rinch-core knows itself.
#[cfg(not(target_arch = "wasm32"))]
mod workers {
    use super::*;
    use rinch_core::worker_loop::{Home, WorkerLoop};

    static LOOPS: Mutex<Vec<WorkerLoop>> = Mutex::new(Vec::new());

    fn loops() -> MutexGuard<'static, Vec<WorkerLoop>> {
        LOOPS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn made_here(id: u64) {
        let Home::Worker(here) = Home::current() else {
            return;
        };
        {
            let mut loops = loops();
            loops.retain(|w| !w.is_closed());
            if !loops.contains(&here) {
                loops.push(here.clone());
            }
        }
        // Listed too late for a shutdown meanwhile to have told it.
        if is_shut(id) {
            Home::Worker(here).run(sweep);
        }
    }

    pub(super) fn sweep_all() {
        let all = loops().clone();
        for w in all {
            Home::Worker(w).run(sweep);
        }
    }
}
