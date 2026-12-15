//! The read's depth limit (#3475): the shared document is read back at most
//! [`MAX_DEPTH`] containers deep, the limit the editor's readers keep.
//!
//! A peer writes the CRDT, so it can nest a container map inside another as
//! deep as it likes, and every read of it recursed once a level: checking a
//! node for a void container ([`map_is_void`](crate::projection::map_is_void)),
//! reading it back ([`read_map_data`](crate::projection::read_map_data)), then
//! building the model and everything that walks the model after. 5,000 nested
//! quotes in one update overflowed a 1 MiB stack in the first of them.
//!
//! Peers that keep the editor's own bound (#3484) never reach it, even by
//! merging concurrent edits (#3499): yrs never moves an item, so a node's map
//! is as deep in every replica as in the one that created it, and a wrap
//! writes new maps (or reuses old ones of the same type in place), never
//! sliding one between existing maps. The refusal is for a peer that writes
//! past the limit itself.
//!
//! The read now counts the containers it is inside, on this thread, and
//! refuses one more than the limit allows ([`CollabError::Unsupported`]). The
//! update is applied by then (yrs cannot take it back), so a session that
//! integrates it is poisoned, as by any other update it cannot read, until a
//! later update makes the document readable again; a session cannot join from
//! such a snapshot at all. A container costs one level and a table three (the
//! table, its row and its cell hold the cell's blocks), as in the readers.
//!
//! The count is a thread-local held by a guard ([`Level`]) for as long as one
//! container's children are being read, so the recursion keeps it without
//! passing it through every function that reads. A read that starts inside a
//! container, not at the top level, enters the containers above it first (a
//! table cell's blocks, read on their own by the incremental read, enter the
//! table's three levels).

use std::cell::Cell;

use rinch_editor_core::serialize::MAX_DEPTH;

use crate::error::{CollabError, Result};

thread_local! {
    /// How many containers deep the read in progress on this thread is.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Levels a read is inside, given back when it is dropped.
#[must_use = "the levels are left when the guard is dropped"]
pub(crate) struct Level(usize);

impl Level {
    /// Enter `cost` more levels, or `None` when that would be deeper than
    /// [`MAX_DEPTH`] (and nothing is entered).
    pub(crate) fn try_enter(cost: usize) -> Option<Level> {
        DEPTH.with(|depth| {
            let next = depth.get() + cost;
            (next <= MAX_DEPTH).then(|| {
                depth.set(next);
                Level(cost)
            })
        })
    }

    /// [`Self::try_enter`], failing with the error a read reports for a node
    /// nested too deep; `type_name` is the node's type.
    pub(crate) fn enter(cost: usize, type_name: &str) -> Result<Level> {
        Level::try_enter(cost).ok_or_else(|| {
            CollabError::unsupported(format!(
                "a `{type_name}` nested more than {MAX_DEPTH} containers deep in the CRDT"
            ))
        })
    }
}

impl Drop for Level {
    fn drop(&mut self) {
        DEPTH.with(|depth| depth.set(depth.get() - self.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_counted_and_given_back() {
        let outer = Level::try_enter(MAX_DEPTH - 3).unwrap();
        {
            let _table = Level::enter(3, "table").unwrap();
            assert!(Level::try_enter(1).is_none());
            let err = Level::enter(1, "blockquote").err().unwrap();
            assert!(err.to_string().contains("nested more than"), "{err}");
        }
        let _quote = Level::try_enter(1).unwrap();
        drop(_quote);
        drop(outer);
        assert_eq!(DEPTH.with(Cell::get), 0);
    }
}
