//! What updates did that the model has not been read from since.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use yrs::branch::{Branch, BranchID, BranchPtr};
use yrs::types::{Path, PathSegment};
use yrs::{Array, ArrayRef, Assoc, Map, Out, ReadTxn, StickyIndex};

use super::{AppliedChanges, Edited, TypeEdit, UpdateEdits};

/// The [`UpdateEdits`] of updates that were applied and never reached the model (a document
/// that cannot be read until another peer's update arrives), held by id while the next update
/// is applied, which moves the places they are noted at.
pub(super) struct UnreadEdits {
    types: Vec<(BranchID, Held)>,
    atoms: HashSet<String>,
    unknown: bool,
}

enum Held {
    /// The two ends of each stretch of a text or an array.
    Text(Vec<[StickyIndex; 2]>),
    Items(Vec<[StickyIndex; 2]>),
    Keys(Vec<std::sync::Arc<str>>),
}

impl UnreadEdits {
    /// Hold `edits`, whose places must be those of the document as `txn` sees it.
    pub(super) fn hold<T: ReadTxn>(txn: &T, edits: UpdateEdits) -> UnreadEdits {
        let mut held = UnreadEdits {
            types: Vec::new(),
            atoms: edits.atoms,
            unknown: edits.unknown,
        };
        for edit in edits.in_types {
            let ends = |stretches| ends_of(txn, &edit.id, stretches);
            let what = match edit.what {
                Edited::Text(stretches) => ends(stretches).map(Held::Text),
                Edited::Items(items) => ends(items).map(Held::Items),
                Edited::Keys(keys) => Some(Held::Keys(keys)),
            };
            match what {
                Some(what) => held.types.push((edit.id, what)),
                None => held.unknown = true,
            }
        }
        held
    }

    /// Add these to `edits`, at the places they have in the document as `txn` sees it.
    ///
    /// A type that is no longer in the document is left out: the update that took it out, or
    /// something around it, is noted as an edit of what it was taken from.
    pub(super) fn add_to<T: ReadTxn>(self, txn: &T, content: &ArrayRef, edits: &mut UpdateEdits) {
        edits.atoms.extend(self.atoms);
        edits.unknown |=
            self.unknown || self.types.len() + edits.in_types.len() > AppliedChanges::MAX_PATHS;
        if edits.unknown {
            // Nothing asks where they are any more.
            edits.in_types.clear();
            return;
        }
        let paths = paths_of(txn, content, self.types.iter().map(|(id, _)| id.clone()));
        for (id, held) in self.types {
            let Some(path) = paths.get(&id) else {
                continue;
            };
            let places = |ends| places_of(txn, &id, ends);
            let what = match held {
                Held::Text(ends) => places(ends).map(Edited::Text),
                Held::Items(ends) => places(ends).map(Edited::Items),
                Held::Keys(keys) => Some(Edited::Keys(keys)),
            };
            match what {
                Some(what) => edits.in_types.push(TypeEdit {
                    id,
                    path: path.clone(),
                    what,
                }),
                None => edits.unknown = true,
            }
        }
    }
}

/// Hold each stretch by what stands right before and right after it: whatever comes to stand
/// between those two is an edit as well, of an update applied since.
fn ends_of<T: ReadTxn>(
    txn: &T,
    id: &BranchID,
    stretches: Vec<Range<u32>>,
) -> Option<Vec<[StickyIndex; 2]>> {
    let branch = id.get_branch(txn)?;
    let end = |at, assoc| StickyIndex::at(txn, branch, at, assoc);
    let ends = |s: Range<u32>| Some([end(s.start, Assoc::Before)?, end(s.end, Assoc::After)?]);
    stretches.into_iter().map(ends).collect()
}

/// Where the stretches held as `ends` are now in the type `id`.
fn places_of<T: ReadTxn>(
    txn: &T,
    id: &BranchID,
    ends: Vec<[StickyIndex; 2]>,
) -> Option<Vec<Range<u32>>> {
    let place = |end: &StickyIndex| {
        let found = end.get_offset(txn)?;
        (found.branch.id() == *id).then_some(found.index)
    };
    let stretch = |[from, to]: [StickyIndex; 2]| {
        let stretch = place(&from)?..place(&to)?;
        (stretch.start <= stretch.end).then_some(stretch)
    };
    ends.into_iter().map(stretch).collect()
}

/// The path from `content` to each of the types `ids` that is under it, as yrs gives it with
/// an event. One walk of the document, which may be nested to any depth.
fn paths_of<T: ReadTxn>(
    txn: &T,
    content: &ArrayRef,
    ids: impl Iterator<Item = BranchID>,
) -> HashMap<BranchID, Path> {
    let mut wanted: HashSet<BranchID> = ids.collect();
    let mut found = HashMap::new();
    // Every type met but the root: the one it is in, and its place there.
    let mut met: Vec<(Option<usize>, PathSegment)> = Vec::new();
    let mut open = vec![(None, Out::YArray(content.clone()))];
    while let Some((at, shared)) = open.pop() {
        if wanted.is_empty() {
            break;
        }
        let Some(branch) = branch_of(&shared) else {
            continue;
        };
        if let Some(id) = wanted.take(&branch.id()) {
            let mut path = Path::new();
            let mut up: Option<usize> = at;
            while let Some((parent, segment)) = up.map(|i| &met[i]) {
                path.push_front(segment.clone());
                up = *parent;
            }
            found.insert(id, path);
        }
        let mut meet = |segment, child: Out| {
            if branch_of(&child).is_some() {
                met.push((at, segment));
                open.push((Some(met.len() - 1), child));
            }
        };
        match &shared {
            Out::YArray(array) => {
                for (i, child) in array.iter(txn).enumerate() {
                    meet(PathSegment::Index(i as u32), child);
                }
            }
            Out::YMap(map) => {
                for (key, child) in map.iter(txn) {
                    meet(PathSegment::Key(key.into()), child);
                }
            }
            _ => {}
        }
    }
    found
}

/// The types a document is written with; see [`UpdateEdits::note`].
fn branch_of(shared: &Out) -> Option<BranchPtr> {
    let branch: &Branch = match shared {
        Out::YArray(array) => array.as_ref(),
        Out::YMap(map) => map.as_ref(),
        Out::YText(text) => text.as_ref(),
        _ => return None,
    };
    Some(BranchPtr::from(branch))
}
