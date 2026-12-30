//! What waits, and documents merged in that no editor shows yet (see the
//! [module docs](super)): what is kept beside the shared document, and when it goes in.

use std::collections::BTreeMap;

use yrs::updates::decoder::Decode;
use yrs::{ClientID, ID, IdSet, StateVector, Update, merge_updates_v1};

use rinch_editor_core::{Node, Schema};

use super::CollabSession;
use crate::error::{CollabError, Result};
use crate::projection::{CollabDoc, uncounted};
use crate::sync::{Missing, Parts, Spared, all_known, held_bytes};

mod pool;
#[cfg(test)]
mod tests;
use pool::{Chosen, Doubt, Pool};

/// What peers sent that the session's document cannot take yet.
#[derive(Debug)]
pub(super) struct Waiting {
    /// Insertions that build on some the document lacks.
    blocks: Pool,
    /// Deletions of what the document lacks.
    deletes: IdSet,
    /// Deletions of what it has, which wait for what replaces it.
    spared: Spared,
    /// Up to where in each writer's clocks something was dropped for want of room
    /// ([`Waiting::ROOM`]), an insertion or the deletion of one, until the document has all
    /// before that. The answer that brings a dropped deletion's target brings the deletion
    /// too, if the peer that gives it has made it.
    dropped: BTreeMap<ClientID, u32>,
    room: usize,
    /// What was held back the last time so that the document reads, and what that was found
    /// for. It saves the reads that found it while only more comes that waits.
    held_back: Option<(Tried, IdSet)>,
}

/// All that says what [`Waiting::bars`] answers.
#[derive(Debug, PartialEq)]
struct Tried {
    /// The document, and its [`CollabDoc::epoch`]: what it holds decides too, as a value
    /// missing in a node that was deleted since matters no more.
    document: (u64, u64),
    ready: Ready,
    doubt: Doubt,
}

impl Default for Waiting {
    fn default() -> Self {
        Waiting {
            blocks: Pool::default(),
            deletes: IdSet::new(),
            spared: Spared::default(),
            dropped: BTreeMap::new(),
            room: Waiting::ROOM,
            held_back: None,
        }
    }
}

/// What [`Waiting::choose`] found a document can take in.
#[derive(Debug, PartialEq)]
struct Ready {
    blocks: Chosen,
    deletes: IdSet,
}

/// What [`CollabSession::admit`] has the document take in.
pub(super) struct Admitted {
    pub update: Update,
    /// Whether what still waits then makes a character an atom.
    pub atom_marks: bool,
}

impl Waiting {
    /// About how many bytes of memory may wait: many times what small blocks take in an
    /// update. Past it, all that waits of the writers with most is dropped. The document is
    /// then as if that had not arrived: what builds on it waits, and as it is not in the state
    /// vector, an answer to that brings it again.
    const ROOM: usize = 64 << 20;

    /// Of how many writers something may wait, as each update looks at every one of them.
    const WRITERS: usize = 4096;

    /// The part of the room that deletions may take, as each update goes through all of them.
    /// Past it everything that waits is dropped.
    const DELETES: usize = 64;

    /// How often what a document cannot take in is looked for one by one, a copy each time.
    /// After that all that could be meant is held back.
    const TRIES: usize = 8;

    pub(super) fn is_empty(&self) -> bool {
        self.blocks.is_empty()
            && self.deletes.is_empty()
            && self.spared.ids.is_empty()
            && self.dropped.is_empty()
    }

    /// What the document lacks of what is here. `atom_marks` is what [`Pool::keeps_marks`]
    /// answers for it with what goes in.
    pub(super) fn missing(
        &self,
        atom_marks: bool,
    ) -> Missing<impl Fn(ClientID, u32) -> bool + use<'_>> {
        Missing {
            replaces: |client, clock| self.blocks.replaces(client, clock),
            atom_marks,
        }
    }

    /// Whether the document would not read without something `deletes` deletes.
    pub(super) fn spared_needed(&self, deletes: &IdSet) -> bool {
        !self.spared.needed.intersect(deletes).is_empty()
    }

    fn add(&mut self, parts: &Parts) {
        for block in &parts.blocks {
            self.blocks.add(block);
        }
        self.deletes.merge_with(parts.deletes.clone());
    }

    /// All that waits, as v1 updates.
    fn updates(&self) -> Vec<Vec<u8>> {
        self.blocks
            .updates(None, &self.deletes.merge(&self.spared.ids))
    }

    /// Everything here that `doc` can take in. It then reads, if it does so now and each
    /// update was a document's of this crate: what would leave a map's key without a value is
    /// not in the answer.
    fn choose(&mut self, doc: &CollabDoc) -> Result<Ready> {
        let (seen, with) = (doc.state_vector(), doc.past_a_hole()?);
        self.blocks.forget(&seen, &with);
        let blocks = self.blocks.choose(&seen, &with, &IdSet::new());
        // A value that was replaced can come without its content, which a document that had it
        // collected, and takes the place of the one before it all the same. If the newest is
        // not here, there is none. Whether that matters only a read tells.
        let Some(doubt) = self.doubt(&blocks, doc, &seen) else {
            return Ok(self.ready(blocks, &seen, &with));
        };
        let tried = Tried {
            document: (doc.uid, doc.epoch()),
            ready: self.ready(blocks, &seen, &with),
            doubt,
        };
        let known = self.held_back.take_if(|(last, _)| *last == tried);
        let bars = match known {
            Some((_, bars)) => bars,
            None => self.bars(doc)?,
        };
        let blocks = self.blocks.choose(&seen, &with, &bars);
        self.held_back = Some((tried, bars));
        Ok(self.ready(blocks, &seen, &with))
    }

    fn doubt(&self, blocks: &Chosen, doc: &CollabDoc, seen: &StateVector) -> Option<Doubt> {
        self.blocks.doubt(blocks, seen, |id| doc.is_entry(id))
    }

    /// What not to take in for now, tried on copies of `doc`.
    fn bars(&self, doc: &CollabDoc) -> Result<IdSet> {
        if !doc.reads() {
            return Ok(IdSet::new());
        }
        let (mut bars, mut copy) = self.bars_once(doc)?;
        // What was held back may go in after all with what went in without it.
        for _ in 0..Self::TRIES {
            match copy {
                Some(with_more) if !bars.is_empty() => {
                    (bars, copy) = self.bars_once(&with_more)?;
                }
                _ => break,
            }
        }
        Ok(bars)
    }

    /// What `doc` cannot take in at once with the rest, and a copy that has the rest, if that
    /// is anything.
    fn bars_once(&self, doc: &CollabDoc) -> Result<(IdSet, Option<CollabDoc>)> {
        let mut bars = IdSet::new();
        let (seen, with) = (doc.state_vector(), doc.past_a_hole()?);
        // Each time round, something more is held back, and with it what builds on that, which
        // can be the newer values of others.
        for round in 0.. {
            let ready = self.ready(self.blocks.choose(&seen, &with, &bars), &seen, &with);
            if ready.blocks.is_empty() {
                break;
            }
            let atom_marks = self.blocks.keeps_marks(&ready.blocks, &seen);
            let mut copy = doc.fork()?;
            for update in self.blocks.updates(Some(&ready.blocks), &ready.deletes) {
                copy.apply_sparing(Update::decode_v1(&update)?, &self.missing(atom_marks))?;
            }
            let doubt = self.doubt(&ready.blocks, doc, &seen);
            if doubt.is_none() && bars.is_empty() {
                return Ok((bars, Some(copy)));
            }
            let doubt = doubt.unwrap_or_default();
            let blocks = &ready.blocks;
            let mut more = if uncounted(|| copy.reads()) {
                let gone = copy.deleted();
                let own = |id: &ID| match gone.contains(id) {
                    true => Some(true),
                    false => copy.own_atom(id),
                };
                self.blocks.literals(&doubt, blocks, &seen, own)
            } else {
                let missed = |needed| {
                    let is_missed = |id: &ID| copy.lacks_value(id, needed);
                    self.blocks.missed(&doubt, blocks, is_missed)
                };
                let or = |some: IdSet, others: &dyn Fn() -> IdSet| match some.is_empty() {
                    true => others(),
                    false => some,
                };
                // Without what is held back already, what that is in may not read either.
                let around = || or(self.blocks.around(&bars, blocks), &|| missed(false));
                or(missed(true), &around)
            };
            if round >= Self::TRIES && !more.is_empty() {
                more.merge_with(Pool::doubtful(&doubt));
                more.merge_with(self.blocks.all_around(&bars.merge(&more), blocks));
            }
            if more.is_empty() {
                // It reads; or something else does not, and that is not for this to hide.
                return Ok((bars, Some(copy)));
            }
            bars.merge_with(more);
        }
        Ok((bars, None))
    }

    /// `blocks`, and the deletions of what a document has with them.
    fn ready(&self, blocks: Chosen, seen: &StateVector, with: &IdSet) -> Ready {
        let deletes = self.deletes.merge(&self.spared.ids);
        let mut known = all_known(deletes.client_ids(), seen, with);
        known.merge_with(self.blocks.ids(&blocks));
        let deletes = deletes.intersect(&known);
        Ready { blocks, deletes }
    }

    /// `doc` was given all it can take, but for the deletions `spared`.
    fn settle(&mut self, doc: &CollabDoc, spared: Spared) -> Result<()> {
        self.spared = spared;
        if self.blocks.is_empty() && self.deletes.is_empty() && self.dropped.is_empty() {
            return Ok(());
        }
        let (seen, with) = (doc.state_vector(), doc.past_a_hole()?);
        self.dropped.retain(|client, end| seen.get(client) < *end);
        self.blocks.forget(&seen, &with);
        let known = all_known(self.deletes.client_ids(), &seen, &with);
        self.deletes.diff_with(&known);
        // A range is eight bytes.
        let sizes = (self.deletes.iter()).map(|(_, ranges)| 64 + ranges.len() * 8);
        let deletes: usize = sizes.sum();
        let ends = if deletes > self.room / Self::DELETES {
            // A block that came without its content was in something deleted. Without that
            // deletion the rest of it would go in and not read. So nothing waits any more.
            let last = self.deletes.iter();
            let last = last.map(|(&client, ranges)| (client, ranges.iter().next_back()));
            let mut ends: Vec<_> = last.filter_map(|(c, r)| Some((c, r?.end))).collect();
            self.deletes = IdSet::new();
            ends.extend(self.blocks.shrink_to(0, 0));
            ends
        } else if self.blocks.size() + deletes > self.room || self.blocks.writers() > Self::WRITERS
        {
            // Room for more, or the next one would have it done again.
            (self.blocks).shrink_to(self.room / 2, Self::WRITERS / 2)
        } else {
            return Ok(());
        };
        self.note_dropped(ends);
        self.held_back = None;
        Ok(())
    }

    /// Something was dropped, or was so before the document was saved: see [`Self::dropped`].
    fn note_dropped(&mut self, ends: Vec<(ClientID, u32)>) {
        for (client, end) in ends {
            let last = self.dropped.entry(client).or_default();
            *last = end.max(*last);
        }
        // That something was dropped stays known, only not all of it.
        while self.dropped.len() > Self::WRITERS {
            self.dropped.pop_first();
        }
    }

    /// Give `doc`, which no editor shows, all it can take. Whether that was anything.
    fn give(&mut self, doc: &mut CollabDoc) -> Result<bool> {
        let ready = self.choose(doc)?;
        let updates = self.blocks.updates(Some(&ready.blocks), &ready.deletes);
        if updates.is_empty() {
            self.settle(doc, Spared::default())?;
            return Ok(false);
        }
        let update = Update::decode_v1(&merge_updates_v1(updates)?)?;
        let atom_marks = (self.blocks).keeps_marks(&ready.blocks, &doc.state_vector());
        let spared = doc.apply_sparing(update, &self.missing(atom_marks))?;
        self.settle(doc, spared)?;
        Ok(true)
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
    /// What to apply to the session's document for `update`, whose parts are `parts`: that
    /// itself, or what of it lacks nothing with all that waited for it and what was merged.
    /// The rest waits. `None` if that is all of it: the document stays as it is.
    ///
    /// Whatever this answers **lacks nothing**: yrs takes all of it in and parks none.
    pub(super) fn admit(
        &mut self,
        parts: &Parts,
        update: Update,
        held: &[Parts],
    ) -> Result<Option<Admitted>> {
        if held.is_empty() && self.waiting.is_empty() && self.merged.is_none() {
            let cdoc = &self.cdoc;
            let is_complete = parts.lacks_nothing(&cdoc.state_vector(), &cdoc.past_a_hole()?);
            if is_complete && !parts.may_lack_a_value(|id| cdoc.is_entry(id)) {
                return Ok(Some(Admitted {
                    update,
                    atom_marks: false,
                }));
            }
        }
        for parts in held.iter().chain([parts]) {
            self.waiting.add(parts);
        }
        let shared = self.merged.as_ref().map_or(&self.cdoc, |m| &m.doc);
        let mut ready = self.waiting.choose(shared)?;
        let seen = shared.state_vector();
        let atom_marks = (self.waiting.blocks).keeps_marks(&ready.blocks, &seen);
        if ready.blocks.is_empty() {
            let spared = shared.spare(&mut ready.deletes, &self.waiting.missing(atom_marks));
            if ready.deletes.is_empty() {
                self.waiting.settle(shared, spared)?;
                return Ok(None);
            }
            ready.deletes.merge_with(spared.ids);
        }
        let ready = (self.waiting.blocks).updates(Some(&ready.blocks), &ready.deletes);
        let merged = self.merged.as_ref().map(|m| m.news_for(&self.cdoc));
        let all = merge_updates_v1(merged.into_iter().chain(ready))?;
        let update = Update::decode_v1(&all)?;
        Ok(Some(Admitted { update, atom_marks }))
    }

    /// What [`Self::admit`] answered is in the document, but for the deletions `spared`.
    pub(super) fn admitted(&mut self, spared: Spared) -> Result<()> {
        self.merged = None;
        self.waiting.settle(&self.cdoc, spared)
    }

    /// Whether what `deletes` deletes is still there, as the document would not read without.
    /// Then it lacks something, not only a peer's latest, and the caller is told.
    pub(super) fn lacks_a_replacement(&self, deletes: &IdSet) -> Result<()> {
        if self.waiting.spared_needed(deletes) {
            return Err(CollabError::schema(
                "an update takes out a part of a node, and what replaces it has not arrived",
            ));
        }
        Ok(())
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

    /// Something was written to the document: what is shared has it at once, and a deletion
    /// that waited for a replacement may have it.
    pub(super) fn wrote(&mut self) -> Result<()> {
        if let Some(merged) = &mut self.merged {
            merged.follow(&self.cdoc)?;
        }
        if !self.waiting.spared.ids.is_empty() {
            let mut deletes = self.waiting.spared.ids.clone();
            let shared = self.shared();
            let atom_marks =
                (self.waiting.blocks).keeps_marks(&Chosen::default(), &shared.state_vector());
            let spared = shared.spare(&mut deletes, &self.waiting.missing(atom_marks));
            if !deletes.is_empty() {
                // These wait for nothing any more, and are made with the next update.
                deletes.diff_with(&shared.deleted());
            }
            self.waiting.spared = spared;
            self.waiting.deletes.merge_with(deletes);
        }
        Ok(())
    }

    /// The document as the other replicas are to have it: with what was merged into it, and
    /// without what waits.
    pub(super) fn shared(&self) -> &CollabDoc {
        self.merged.as_ref().map_or(&self.cdoc, |m| &m.doc)
    }

    /// The whole document as bytes, and beside it what waits ([`held_bytes`]).
    pub(super) fn saved(&self) -> Vec<u8> {
        let waiting = self.waiting.updates();
        let dropped = &self.waiting.dropped;
        held_bytes::join(self.shared().save(), &waiting, dropped)
    }

    /// The document in `bytes` and what waits beside it.
    ///
    /// Loaded bytes can also have insertions parked in the document itself (a yrs server's
    /// have, and so do merged ones). Those wait beside it from here on. Blocks past a hole in
    /// their writer's clocks, whose neighbours are there, stay: yrs takes them in, and older
    /// builds of this crate showed them.
    pub(super) fn load(bytes: &[u8], id: Option<ClientID>) -> Result<(CollabDoc, Waiting)> {
        let (document, held, dropped) = held_bytes::split(bytes);
        let (mut cdoc, spared) = CollabDoc::load_sparing(document, id)?;
        let id = Some(cdoc.doc.client_id());
        let mut waiting = Waiting::default();
        if cdoc.waits() || !spared.ids.is_empty() {
            waiting.add(&Parts::of(document)?);
            cdoc = CollabDoc::load_with_client_id(&cdoc.diff_since(&StateVector::default()), id)?;
            waiting.settle(&cdoc, spared)?;
        }
        for held in held {
            // That it decodes is what lets it be applied later.
            Update::decode_v1(held)?;
            waiting.add(&Parts::of(held)?);
        }
        waiting.note_dropped(dropped);
        if !waiting.is_empty() && waiting.give(&mut cdoc)? {
            cdoc = CollabDoc::load_with_client_id(&cdoc.diff_since(&StateVector::default()), id)?;
        }
        Ok((cdoc, waiting))
    }

    pub(super) fn merge_from(&mut self, other: &CollabSession) -> Result<()> {
        let theirs = other.shared().diff_since(&self.shared().state_vector());
        self.waiting.add(&Parts::of(&theirs)?);
        for held in other.waiting.updates() {
            self.waiting.add(&Parts::of(&held)?);
        }
        let dropped = other.waiting.dropped.iter();
        (self.waiting).note_dropped(dropped.map(|(&client, &end)| (client, end)).collect());
        let mut merged = match self.merged.take() {
            Some(merged) => merged,
            None => Merged {
                doc: self.cdoc.fork()?,
                synced: self.cdoc.epoch(),
            },
        };
        let given = self.waiting.give(&mut merged.doc);
        self.merged = Some(merged);
        given.map(drop)
    }
}
