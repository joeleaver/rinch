//! Where a peer's events go: the thread that made it (#3903).
//!
//! A peer's state and callbacks are thread-local to the thread that called
//! `Peer::new`, so its events must run there: on an interface thread (the main
//! one, or a `RinchContext`'s own), or between the messages of a
//! `rinch::worker`'s handler. The worker, the encoder pumps and the decoder
//! threads know a peer only by its id, so the way back is kept here, by id.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

use rinch_core::worker_loop::Home;

use crate::registry::{self, Event};

struct Destination {
    home: Home,
    /// The thread that holds the peer's entry.
    thread: ThreadId,
    /// [`misplaced`] has spoken about this peer.
    warned: bool,
}

static ROUTES: Mutex<Option<HashMap<u64, Destination>>> = Mutex::new(None);

fn routes() -> MutexGuard<'static, Option<HashMap<u64, Destination>>> {
    ROUTES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The way back to a peer, held by its registry entry. Dropped with it, on
/// whatever path: `close()`, the last handle, an unmount, `shutdown()`, or the
/// end of the thread, which drops every entry the thread still has. So a peer
/// whose thread has ended is closed on the worker, and nothing is sent after it.
pub(crate) struct Route(u64);

impl Route {
    /// Events of peer `id` come to the running code from now on.
    pub(crate) fn here(id: u64) -> Self {
        let to = Destination {
            home: Home::current(),
            thread: std::thread::current().id(),
            warned: false,
        };
        routes().get_or_insert_default().insert(id, to);
        Self(id)
    }
}

impl Drop for Route {
    fn drop(&mut self) {
        let gone = routes().as_mut().and_then(|r| r.remove(&self.0));
        drop(gone);
        // Does nothing for a peer that is closed already.
        super::close(self.0, false);
    }
}

/// Report `event` for peer `id` on the thread that made it; dropped when the
/// peer is gone. Always queued, never run inside this call.
///
/// Not `run_on_main_thread`: a peer made before the host has installed its
/// dispatcher (before `App::run`) has its events queued until the host drains
/// them, where `run_on_main_thread` would panic the worker.
pub(crate) fn emit(id: u64, event: Event) {
    let home = routes()
        .as_ref()
        .and_then(|r| r.get(&id))
        .map(|to| to.home.clone());
    if let Some(home) = home {
        home.run(move || registry::dispatch(id, event));
    }
}

/// Peer `id` was looked for on this thread, which has no such peer. If another
/// thread has it, say so, once per peer: a handle was used away from its peer,
/// or the peer was made on a thread its events cannot come back to.
pub(crate) fn misplaced(id: u64) {
    let warn = routes()
        .as_mut()
        .and_then(|r| r.get_mut(&id))
        .is_some_and(|to| {
            to.thread != std::thread::current().id() && !std::mem::replace(&mut to.warned, true)
        });
    if warn {
        tracing::warn!(
            "rinch-rtc: peer {id} belongs to the thread that made it, and reads as closed on this \
             one. Make and use a peer on one interface thread, or in one `rinch::worker` handler"
        );
    }
}

/// Every open peer, for [`remove`].
pub(crate) fn open_peers() -> Vec<u64> {
    routes()
        .as_ref()
        .map(|r| r.keys().copied().collect())
        .unwrap_or_default()
}

/// Have each of `peers` that is still open removed by its own thread, silently.
pub(crate) fn remove(peers: Vec<u64>) {
    for id in peers {
        let home = routes()
            .as_ref()
            .and_then(|r| r.get(&id))
            .map(|to| to.home.clone());
        if let Some(home) = home {
            home.run(move || registry::remove_peer(id));
        }
    }
}
