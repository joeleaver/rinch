//! What was dropped for want of room, noted until the document has it.

use std::collections::BTreeMap;

use yrs::{ClientID, ID, IdSet, StateVector};

use crate::projection::CollabDoc;

/// What was dropped: all of it, so that [`super::CollabSession::waits_for_updates`] ends
/// neither before the document has it nor later.
///
/// Insertions come in the order of their writer's clocks, so where they end says enough. Of
/// deletions nothing less than each one does: a target can come without its deletion, and a
/// late update can delete the last target and none before it.
#[derive(Debug, Default)]
pub(super) struct Dropped {
    /// Up to where in each writer's clocks insertions were dropped.
    pub(super) blocks: BTreeMap<ClientID, u32>,
    /// What the dropped deletions delete and the document has not deleted.
    pub(super) deletes: IdSet,
}

impl Dropped {
    /// How many bytes the noted deletions may take: some two million apart from each other.
    /// They are only looked at once a target of them is here, so they can be many more than
    /// may wait.
    const DELETES: usize = 16 << 20;

    /// Of how many writers it is noted that insertions were dropped.
    const WRITERS: usize = 1 << 18;

    pub(super) fn is_empty(&self) -> bool {
        self.blocks.is_empty() && self.deletes.is_empty()
    }

    /// Note more. Past the limits every second note goes, evenly over all there are. An
    /// answer brings those too; only updates that bring all that is still noted and not the
    /// others would end the wait too early.
    pub(super) fn add(
        &mut self,
        blocks: impl IntoIterator<Item = (ClientID, u32)>,
        deletes: IdSet,
    ) {
        for (client, end) in blocks {
            let last = self.blocks.entry(client).or_default();
            *last = end.max(*last);
        }
        let mut nth = 0;
        let mut second = || {
            nth += 1;
            nth % 2 == 0
        };
        while self.blocks.len() > Self::WRITERS {
            self.blocks.retain(|_, _| !second());
        }
        self.deletes.merge_with(deletes);
        while size_of_ids(&self.deletes) > Self::DELETES {
            let mut kept = IdSet::new();
            for (&client, ranges) in self.deletes.iter() {
                for range in ranges.iter().filter(|_| !second()) {
                    kept.insert(ID::new(client, range.start), range.end - range.start);
                }
            }
            self.deletes = kept;
        }
    }

    /// Forget what `doc`, whose state vector is `seen`, has.
    pub(super) fn forget(&mut self, doc: &CollabDoc, seen: &StateVector) {
        while let Some(first) = self.blocks.first_entry()
            && *first.get() <= seen.get(first.key())
        {
            first.remove();
        }
        let some_target_is_here = self.deletes.iter().any(|(client, ranges)| {
            (ranges.iter().next()).is_some_and(|first| first.start < seen.get(client))
        });
        if some_target_is_here {
            self.deletes.diff_with(&doc.deleted());
        }
    }
}

/// About how many bytes of memory `ids` take: a range is eight.
pub(super) fn size_of_ids(ids: &IdSet) -> usize {
    ids.iter().map(|(_, ranges)| 64 + ranges.len() * 8).sum()
}
