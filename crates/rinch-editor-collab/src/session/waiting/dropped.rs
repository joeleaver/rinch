//! What was dropped for want of room, noted until the document has it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use yrs::{ClientID, Doc, ID, IdSet, StateVector};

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
    /// What a document deleted since `deletes` was last compared with all it has deleted.
    since: Option<Since>,
}

/// What the document `uid` ([`CollabDoc::uid`]) deletes from some moment on, for as long as
/// this is kept: each transaction pays for the observer, so it goes with this.
#[derive(Debug)]
struct Since {
    uid: u64,
    doc: Doc,
    deleted: Arc<Mutex<IdSet>>,
}

impl Since {
    /// The key of the observer. Another on the same document takes its place.
    const OBSERVER: &str = "rinch-editor-collab/dropped";

    /// From now on.
    fn now(doc: &CollabDoc) -> Option<Since> {
        let deleted = Arc::new(Mutex::new(IdSet::new()));
        let sink = Arc::downgrade(&deleted);
        let observing = doc
            .doc
            .observe_transaction_cleanup(Self::OBSERVER, move |_, e| {
                if let Some(sink) = sink.upgrade()
                    && !e.delete_set.is_empty()
                {
                    let mut deleted = sink.lock().unwrap_or_else(PoisonError::into_inner);
                    deleted.merge_with(e.delete_set.clone());
                }
            });
        observing.ok().map(|()| Since {
            uid: doc.uid,
            doc: doc.doc.clone(),
            deleted,
        })
    }

    fn take(&self) -> IdSet {
        std::mem::take(&mut *self.deleted.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Drop for Since {
    fn drop(&mut self) {
        // Refused only while a transaction is open, and none is where one of these is dropped.
        let _ = self.doc.unobserve_transaction_cleanup(Self::OBSERVER);
    }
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

    /// Note what another session dropped or a snapshot says was. The document can have made
    /// some of these deletions already.
    pub(super) fn add_noted(
        &mut self,
        blocks: impl IntoIterator<Item = (ClientID, u32)>,
        deletes: IdSet,
    ) {
        self.since = None;
        self.add(blocks, deletes);
    }

    /// Note more, whose targets the document lacks. Past the limits every second note goes,
    /// evenly over all there are. An answer brings those too; only updates that bring all that
    /// is still noted and not the others would end the wait too early.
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
        if !some_target_is_here {
            return;
        }
        // All that is deleted is a walk over every block of the document, so that is asked
        // once, and then only what was deleted since.
        match self.since.as_ref().filter(|since| since.uid == doc.uid) {
            Some(since) => {
                let deleted = since.take();
                if !deleted.is_empty() {
                    self.deletes.diff_with(&deleted);
                }
            }
            None => {
                // The old one first: it takes the observer of its key with it.
                self.since = None;
                self.since = Since::now(doc);
                self.deletes.diff_with(&doc.deleted());
            }
        }
        if self.deletes.is_empty() {
            self.since = None;
        }
    }
}

/// About how many bytes of memory `ids` take: a range is eight.
pub(super) fn size_of_ids(ids: &IdSet) -> usize {
    ids.iter().map(|(_, ranges)| 64 + ranges.len() * 8).sum()
}
