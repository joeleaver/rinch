//! Noticing that a decoder process has ended while its player is not polled.
//!
//! A player is polled only while it plays or has something to learn
//! ([`Polling`](crate::Polling)): a paused or ended one is not, and nothing
//! would read its socket. A thread per decoder process waits for the process
//! to exit and has the player polled on the main thread then, which finds the
//! socket closed and reports why.
//!
//! A decoder that hangs while nothing is asked of it is not noticed: it costs
//! the app nothing then, and the next request to it times out.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use super::process::Process;
use crate::player::VideoPlayerBackend;

type Backend = RefCell<Box<dyn VideoPlayerBackend>>;

thread_local! {
    /// The isolated players of this thread, by key. Weak: the registry keeps
    /// no player, or its decoder process, alive.
    static PLAYERS: RefCell<HashMap<u64, Weak<Backend>>> = RefCell::default();
}

/// A key for a new player.
pub(super) fn new_key() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Have the player under `key` polled when it needs it.
pub(super) fn register(key: u64, backend: &Rc<Backend>) {
    PLAYERS.with(|players| players.borrow_mut().insert(key, Rc::downgrade(backend)));
}

/// The player under `key` is gone.
pub(super) fn unregister(key: u64) {
    // `try_with`: a player dropped as its thread exits.
    let _ = PLAYERS.try_with(|players| players.borrow_mut().remove(&key));
}

/// Poll the player under `key` when `process` exits, on the main thread.
pub(super) fn watch(process: &Process, key: u64) {
    // The thread whose registry holds the player: under `TestApp` there are
    // several, and the wake must reach this one.
    #[cfg(not(test))]
    let home = rinch_core::HostThread::current();
    #[cfg(test)]
    let pid = process.id();
    process.on_exit(move || {
        #[cfg(not(test))]
        home.run(move || wake(key));
        #[cfg(test)]
        tests_woken::record(pid, key);
    });
}

/// Poll the player under `key`, if it is on this thread and still there.
pub(super) fn wake(key: u64) {
    let backend = PLAYERS
        .try_with(|players| players.borrow().get(&key).and_then(Weak::upgrade))
        .ok()
        .flatten();
    // Not while the player is borrowed for a change: that change is followed
    // by a poll anyway, or the player is being torn down.
    if let Some(backend) = backend
        && let Ok(backend) = backend.try_borrow()
    {
        backend.poll_updates();
    }
}

/// What the watchers would have sent to the main thread, which tests have
/// none of. A test takes its own processes' and calls [`wake`] itself.
#[cfg(test)]
pub(super) mod tests_woken {
    use std::sync::Mutex;

    static WOKEN: Mutex<Vec<(u32, u64)>> = Mutex::new(Vec::new());

    pub fn record(pid: u32, key: u64) {
        WOKEN.lock().unwrap().push((pid, key));
    }

    /// The key to wake for process `pid`, if it has exited.
    pub fn take(pid: u32) -> Option<u64> {
        let mut woken = WOKEN.lock().unwrap();
        let at = woken.iter().position(|&(p, _)| p == pid)?;
        Some(woken.swap_remove(at).1)
    }
}
