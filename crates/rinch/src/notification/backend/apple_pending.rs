//! The macOS notifications shown but not yet handed to the center (#3377).
//! Platform-neutral so it is tested everywhere.
//!
//! A macOS `show` adds its request to the center only later, from a
//! completion handler: once permission is answered, and for a notification
//! that needs a category, once the category is written
//! ([`super::apple_actions::Registry`]). A `close` in that window found
//! nothing delivered or pending in the center, and the request was added
//! afterwards and shown anyway. So the backend keeps the ids in that window
//! here: `close` takes the id out, and the add goes ahead only for an id
//! still in.
//!
//! Building a request (copying its icon file) happens outside the lock
//! ([`add_unless_closed`], #3495), so a `close` on the main thread never waits
//! for a disk copy; only the final check and the send are under it.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard};

/// The ids of notifications shown and not yet added to the center.
#[derive(Default)]
pub(crate) struct Pending {
    ids: HashSet<u64>,
}

impl Pending {
    /// `show` was called for `id`; it is added later.
    pub(crate) fn shown(&mut self, id: u64) {
        self.ids.insert(id);
    }

    /// The app closed `id`. Answers whether it was not yet added: it then
    /// never will be ([`Pending::take`] answers `false` for it).
    pub(crate) fn close(&mut self, id: u64) -> bool {
        self.ids.remove(&id)
    }

    /// Whether `id` is shown and not yet added or closed.
    pub(crate) fn contains(&self, id: u64) -> bool {
        self.ids.contains(&id)
    }

    /// `id` is about to be added (or has failed before it could be). Answers
    /// whether to go ahead: `false` if the app closed it meanwhile. Either way
    /// it is no longer pending, so a later `close` goes to the center.
    pub(crate) fn take(&mut self, id: u64) -> bool {
        self.ids.remove(&id)
    }

    /// How many are pending.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.ids.len()
    }
}

fn lock(pending: &Mutex<Pending>) -> MutexGuard<'_, Pending> {
    pending.lock().unwrap_or_else(|p| p.into_inner())
}

/// Add notification `id`, unless the app closed it meanwhile.
///
/// `prepare` builds what is sent (on macOS, the request and its icon copy)
/// **without** the lock held, so a `close` is never kept waiting by it; it is
/// skipped for an id already closed. Then, under the lock, `send` gets the
/// prepared value if `id` is still pending, and `discard` gets it if a `close`
/// took `id` out while it was being prepared (it deletes the icon copy). The
/// lock is held across `send`, so a `close` that finds `id` gone sends its
/// removal after the add.
pub(crate) fn add_unless_closed<P>(
    pending: &Mutex<Pending>,
    id: u64,
    prepare: impl FnOnce() -> P,
    send: impl FnOnce(P),
    discard: impl FnOnce(P),
) {
    if !lock(pending).contains(id) {
        return;
    }
    let prepared = prepare();
    let mut guard = lock(pending);
    if guard.take(id) {
        send(prepared);
        drop(guard);
    } else {
        drop(guard);
        discard(prepared);
    }
}
