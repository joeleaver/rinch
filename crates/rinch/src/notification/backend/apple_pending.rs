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

use std::collections::HashSet;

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
