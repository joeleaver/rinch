//! Updates that wait, and documents merged in that no editor shows yet (see the
//! [module docs](super)): what is kept beside the shared document, and when it goes in.

use yrs::updates::decoder::Decode;
use yrs::{ClientID, IdSet, StateVector, Update, merge_updates_v1};

use rinch_editor_core::{Node, Schema};

use super::CollabSession;
use crate::error::Result;
use crate::projection::{CollabDoc, uncounted};
use crate::sync::{Contents, held_bytes};

/// Updates that build on something the session's document lacks, as they came.
#[derive(Debug, Default)]
pub(super) struct Waiting(Vec<(Vec<u8>, Contents)>);

impl Waiting {
    /// Beyond this many they are made one, so that what a writer sent in many overlapping
    /// pieces, over a long time, takes no more room than its content.
    const MANY: usize = 64;

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn bytes(&self) -> impl Iterator<Item = &[u8]> {
        self.0.iter().map(|(bytes, _)| bytes.as_slice())
    }

    fn add(&mut self, bytes: &[u8]) -> Result<()> {
        if self.bytes().any(|held| held == bytes) {
            return Ok(());
        }
        // That it decodes is what lets it be applied later.
        Update::decode_v1(bytes)?;
        self.0.push((bytes.to_vec(), Contents::of(bytes)?));
        if self.0.len() > Waiting::MANY {
            let one = merge_updates_v1(self.bytes())?;
            let contents = Contents::of(&one)?;
            self.0 = vec![(one, contents)];
        }
        Ok(())
    }

    /// Those a document with all of `seen` and `with` can take together: two can each hold
    /// what the other lacks.
    fn ready(&self, seen: &StateVector, with: &IdSet) -> Vec<&[u8]> {
        let mut ready: Vec<_> = self.0.iter().collect();
        loop {
            let before = ready.len();
            let mut all = with.clone();
            for (_, contents) in &ready {
                contents.add_to(&mut all);
            }
            ready.retain(|(_, contents)| contents.lacks_nothing(seen, &all));
            if ready.len() == before {
                return ready.iter().map(|(bytes, _)| bytes.as_slice()).collect();
            }
        }
    }

    /// Drop what a document that has all of `seen` was given.
    fn forget(&mut self, seen: &StateVector) {
        self.0
            .retain(|(_, contents)| !contents.lacks_nothing(seen, &IdSet::new()));
    }
}

/// The session's document with another [merged](CollabSession::merge) into it, which no
/// editor has been given yet.
#[derive(Debug)]
pub(super) struct Merged {
    doc: CollabDoc,
    /// The [`CollabDoc::epoch`] of the session's document when this last got all of it.
    synced: u64,
}

impl Merged {
    /// Have what was written to the session's document since the last time.
    fn follow(&mut self, cdoc: &CollabDoc) -> Result<()> {
        if self.synced != cdoc.epoch() {
            let news = cdoc.diff_since(&self.doc.state_vector());
            self.doc.apply_update(&news)?;
            self.synced = cdoc.epoch();
        }
        Ok(())
    }

    fn news_for(&self, cdoc: &CollabDoc) -> Vec<u8> {
        self.doc.diff_since(&cdoc.state_vector())
    }
}

impl CollabSession {
    /// What to apply to the session's document for the update in `bytes`, which is `update`:
    /// that itself, or with it what waited for it and what was merged. When it waits as
    /// well, the document stays as it is: `None`, or `Err` if it could not be read with all
    /// that was received ([`Self::reads_with_waiting`]).
    ///
    /// Whatever this answers **lacks nothing**: yrs takes all of it in and parks none.
    pub(super) fn admit(
        &mut self,
        schema: &Schema,
        bytes: &[u8],
        update: Update,
        held: &[&[u8]],
    ) -> Result<Option<Update>> {
        let contents = Contents::of(bytes)?;
        for held in held {
            self.waiting.add(held)?;
        }
        let seen = self.shared().state_vector();
        let mut with = self.shared().past_a_hole()?;
        let waits = !contents.lacks_nothing(&seen, &with);
        if waits {
            self.waiting.add(bytes)?;
        } else {
            contents.add_to(&mut with);
        }
        let ready = self.waiting.ready(&seen, &with);
        if waits && ready.is_empty() {
            self.guard()?;
            return self.reads_with_waiting(schema).map(|()| None);
        }
        if ready.is_empty() && self.merged.is_none() {
            return Ok(Some(update));
        }
        let merged = self.merged.as_ref().map(|m| m.news_for(&self.cdoc));
        let this = (!waits).then_some(bytes);
        let all = merged.as_deref().into_iter().chain(this).chain(ready);
        Ok(Some(Update::decode_v1(&merge_updates_v1(all)?)?))
    }

    /// Whether the document can be read with all that waits, which is tried on a copy. If
    /// not, the caller is told: its document lacks something, not only a peer's latest.
    fn reads_with_waiting(&self, schema: &Schema) -> Result<()> {
        let mut copy = self.shared().fork()?;
        for held in self.waiting.bytes() {
            copy.apply_update(held)?;
        }
        uncounted(|| copy.to_doc(schema)).map(drop)
    }

    /// What [`Self::admit`] answered is in the document.
    pub(super) fn admitted(&mut self) {
        self.merged = None;
        if !self.waiting.is_empty() {
            self.waiting.forget(&self.cdoc.state_vector());
        }
    }

    /// Before an editor's `doc` is taken for what the session's document reads as: if it is
    /// that with what was [merged](Self::merge) into it, have that in the document too.
    pub(super) fn adopt_merged(&mut self, schema: &Schema, doc: &Node) -> Result<()> {
        let shows = |merged: &mut Merged| {
            uncounted(|| merged.doc.to_doc(schema)).is_ok_and(|read| read == *doc)
        };
        if let Some(merged) = self.merged.take_if(shows) {
            self.touch();
            self.cdoc.apply_update(&merged.news_for(&self.cdoc))?;
        }
        Ok(())
    }

    /// Something was written to the document: what is shared has it at once.
    pub(super) fn wrote(&mut self) -> Result<()> {
        match &mut self.merged {
            Some(merged) => merged.follow(&self.cdoc),
            None => Ok(()),
        }
    }

    /// The document as the other replicas are to have it: with what was merged into it, and
    /// without what waits.
    pub(super) fn shared(&self) -> &CollabDoc {
        self.merged.as_ref().map_or(&self.cdoc, |m| &m.doc)
    }

    /// The whole document as bytes, and beside it what waits ([`held_bytes`]).
    pub(super) fn saved(&self) -> Vec<u8> {
        held_bytes::join(self.shared().save(), self.waiting.bytes())
    }

    /// Loaded bytes can have updates parked in the document itself, or blocks past a hole
    /// (yrs merged them, or an older build of this crate saved them). They wait beside it
    /// from here on, if what is left is a document; if not, it is taken as it is.
    pub(super) fn part_from_waiting(cdoc: CollabDoc, id: ClientID) -> (CollabDoc, Option<Vec<u8>>) {
        if !cdoc.waits() {
            return (cdoc, None);
        }
        let document = cdoc.diff_since(&StateVector::default());
        match CollabDoc::load_with_client_id(&document, Some(id)) {
            Ok(apart) if !apart.waits() => (apart, Some(cdoc.save())),
            _ => (cdoc, None),
        }
    }

    /// Have the updates in `held` wait in a session just made of the document they were
    /// beside. The next update brings in those that lack nothing.
    pub(super) fn with_waiting<'a>(
        mut self,
        held: impl IntoIterator<Item = &'a [u8]>,
    ) -> Result<CollabSession> {
        for held in held {
            self.waiting.add(held)?;
        }
        Ok(self)
    }

    pub(super) fn merge_from(&mut self, other: &CollabSession) -> Result<()> {
        for held in other.waiting.bytes() {
            self.waiting.add(held)?;
        }
        let seen = self.shared().state_vector();
        let theirs = other.shared().diff_since(&seen);
        let mut with = self.shared().past_a_hole()?;
        Contents::of(&theirs)?.add_to(&mut with);
        let ready = self.waiting.ready(&seen, &with);
        let news = merge_updates_v1([theirs.as_slice()].into_iter().chain(ready))?;
        let mut merged = match self.merged.take() {
            Some(merged) => merged,
            None => Merged {
                doc: self.cdoc.fork()?,
                synced: self.cdoc.epoch(),
            },
        };
        let applied = merged.doc.apply_update(&news);
        self.waiting.forget(&merged.doc.state_vector());
        self.merged = Some(merged);
        applied
    }
}
