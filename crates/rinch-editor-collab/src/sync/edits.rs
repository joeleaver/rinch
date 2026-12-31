//! What one update did to the document, and where.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use yrs::types::{Change, Delta, Event, Path};
use yrs::{Any, Out, Text, TransactionMut};

/// Everything an update did to the document, and to which shared type.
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
    /// The path from the `content` root to the type, as [`AppliedChanges::paths`] has it.
    ///
    /// [`AppliedChanges::paths`]: super::AppliedChanges::paths
    pub path: Path,
    pub what: Edited,
    /// For a text or an array: the places something was put in or taken out, in order. What is
    /// between them is what was there before, item for item.
    pub replaced: Vec<Replaced>,
    /// How long a text is now, in UTF-16 units. 0 for the others.
    pub text_len: u32,
}

/// One place of a text or an array where an update put in or took out something: in UTF-16
/// units, or in items.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Replaced {
    /// Where it is now.
    pub at: u32,
    pub deleted: u32,
    pub inserted: u32,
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
    /// Note what `event` says was done.
    pub(super) fn note(&mut self, txn: &TransactionMut, event: &Event, path: &Path) {
        let mut replaced = Vec::new();
        let mut text_len = 0;
        let what = match event {
            Event::Text(e) => {
                text_len = e.target().len(txn);
                let delta = e.delta(txn);
                replaced = places(delta.iter().map(|d| match d {
                    Delta::Inserted(what, _) => Run::Inserted(utf16_len(what)),
                    Delta::Retain(len, _) => Run::Kept(*len),
                    Delta::Deleted(len) => Run::Deleted(*len),
                }));
                let stretches = ranges(delta.iter().map(|d| match d {
                    Delta::Inserted(what, _) => (utf16_len(what), true),
                    Delta::Retain(len, format) => (*len, format.is_some()),
                    Delta::Deleted(_) => (0, true),
                }));
                Edited::Text(stretches)
            }
            Event::Array(e) => {
                let delta = e.delta(txn);
                replaced = places(delta.iter().map(|c| match c {
                    Change::Added(items) => Run::Inserted(items.len() as u32),
                    Change::Retain(len) => Run::Kept(*len),
                    Change::Removed(len) => Run::Deleted(*len),
                }));
                let items = ranges(delta.iter().map(|c| match c {
                    Change::Added(items) => (items.len() as u32, true),
                    Change::Retain(len) => (*len, false),
                    Change::Removed(_) => (0, true),
                }));
                Edited::Items(items)
            }
            Event::Map(e) => {
                let keys = e.keys(txn).keys().cloned().collect();
                Edited::Keys(keys)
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
                path: path.clone(),
                what,
                replaced,
                text_len,
            });
        }
    }

    /// Note a change of entry `key` (`"<identity>/<attribute>"`) of the `atoms` map.
    pub(super) fn note_atom(&mut self, key: &str) {
        let identity = key.split_once('/').map_or(key, |(identity, _)| identity);
        self.atoms.insert(identity.to_string());
    }
}

/// One run of what an event says was done to a text or an array, and how long it is.
enum Run {
    Kept(u32),
    Deleted(u32),
    Inserted(u32),
}

/// The places between the runs that were kept.
fn places(runs: impl Iterator<Item = Run>) -> Vec<Replaced> {
    let mut out: Vec<Replaced> = Vec::new();
    let mut at = 0;
    for run in runs {
        let (deleted, inserted) = match run {
            Run::Kept(len) => {
                at += len;
                continue;
            }
            Run::Deleted(len) => (len, 0),
            Run::Inserted(len) => (0, len),
        };
        match out.last_mut() {
            Some(last) if last.at + last.inserted == at => {
                last.deleted += deleted;
                last.inserted += inserted;
            }
            _ => out.push(Replaced {
                at,
                deleted,
                inserted,
            }),
        }
        at += inserted;
    }
    out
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
