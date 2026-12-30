//! What one update did to the document, and where.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use yrs::branch::{Branch, BranchID};
use yrs::types::{Change, Delta, Event, Path};
use yrs::{Any, Out, TransactionMut};

/// Everything an update did to the document, and to which shared type. With updates before it
/// that did not reach the model, everything they all did ([`CollabDoc::apply_decoded`]).
///
/// [`CollabDoc::apply_decoded`]: crate::projection::CollabDoc::apply_decoded
///
/// yrs works each event out from the ids of the items the transaction inserted and deleted,
/// so this is who wrote what, never a comparison of texts: a word deleted and typed again is
/// an edit, equal letters or not, and so is what an undo brings back.
#[derive(Debug, Clone, Default)]
pub(crate) struct UpdateEdits {
    /// The shared types of the document that changed. A type the update created is not here:
    /// it is among what was put into its parent.
    pub in_types: Vec<TypeEdit>,
    /// The identities of the inline atoms with a changed entry in the `atoms` map.
    pub atoms: HashSet<String>,
    /// There may be more than is noted here.
    pub unknown: bool,
}

/// What was done to one shared type.
#[derive(Debug, Clone)]
pub(crate) struct TypeEdit {
    /// The type.
    pub id: BranchID,
    /// The path from the `content` root, as [`AppliedChanges::paths`] has it.
    ///
    /// [`AppliedChanges::paths`]: super::AppliedChanges::paths
    pub path: Path,
    pub what: Edited,
}

#[derive(Debug, Clone)]
pub(crate) enum Edited {
    /// The stretches of a text that were typed, or given another format, in the UTF-16
    /// offsets it has now. An empty one is where something was deleted.
    Text(Vec<Range<u32>>),
    /// The items put into an array, by their raw index now. An empty range is where some
    /// were deleted.
    Items(Vec<Range<u32>>),
    /// The keys of a map with another value, or none any more.
    Keys(Vec<Arc<str>>),
}

impl UpdateEdits {
    /// Something was done, and nothing tells what.
    pub(super) fn unknown() -> UpdateEdits {
        UpdateEdits {
            unknown: true,
            ..UpdateEdits::default()
        }
    }

    /// Note what `event` says was done.
    pub(super) fn note(&mut self, txn: &TransactionMut, event: &Event, path: &Path) {
        let (branch, what): (&Branch, _) = match event {
            Event::Text(e) => {
                let stretches = ranges(e.delta(txn).iter().map(|d| match d {
                    Delta::Inserted(what, _) => (utf16_len(what), true),
                    Delta::Retain(len, format) => (*len, format.is_some()),
                    Delta::Deleted(_) => (0, true),
                }));
                (e.target().as_ref(), Edited::Text(stretches))
            }
            Event::Array(e) => {
                let items = ranges(e.delta(txn).iter().map(|c| match c {
                    Change::Added(items) => (items.len() as u32, true),
                    Change::Retain(len) => (*len, false),
                    Change::Removed(_) => (0, true),
                }));
                (e.target().as_ref(), Edited::Items(items))
            }
            Event::Map(e) => {
                let keys = e.keys(txn).keys().cloned().collect();
                (e.target().as_ref(), Edited::Keys(keys))
            }
            // The document is written with no other type.
            _ => {
                self.unknown = true;
                return;
            }
        };
        let is_empty = match &what {
            Edited::Text(ranges) | Edited::Items(ranges) => ranges.is_empty(),
            Edited::Keys(keys) => keys.is_empty(),
        };
        if !is_empty {
            self.in_types.push(TypeEdit {
                id: branch.id(),
                path: path.clone(),
                what,
            });
        }
    }

    /// Note a change of entry `key` (`"<identity>/<attribute>"`) of the `atoms` map.
    pub(super) fn note_atom(&mut self, key: &str) {
        let identity = key.split_once('/').map_or(key, |(identity, _)| identity);
        self.atoms.insert(identity.to_string());
    }
}

/// Where the stretches that count are, of consecutive ones given by their length.
fn ranges(stretches: impl Iterator<Item = (u32, bool)>) -> Vec<Range<u32>> {
    let mut at = 0;
    let mut out = Vec::new();
    for (len, counts) in stretches {
        if counts {
            out.push(at..at + len);
        }
        at += len;
    }
    out
}

fn utf16_len(what: &Out) -> u32 {
    match what {
        Out::Any(Any::String(s)) => s.encode_utf16().count() as u32,
        _ => 1,
    }
}
