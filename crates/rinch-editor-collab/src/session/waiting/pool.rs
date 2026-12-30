//! The blocks that wait, each on its own, whatever update brought it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Bound::{Excluded, Unbounded};

use yrs::{ClientID, ID, IdSet, StateVector};

use crate::sync::{Block, Links, write_update};

/// Blocks a document could not take in yet, by writer and clock.
///
/// Peers cut the same insertions into different blocks (an answer to a state vector starts
/// where that ends), so two can overlap. One that others cover is not kept: of a writer's
/// blocks in order, only neighbours overlap, and all of them hold what was written twice at
/// the most, however often and in whatever pieces it was sent.
#[derive(Debug, Default)]
pub(super) struct Pool {
    clients: BTreeMap<ClientID, Writer>,
    /// Those that make a character an atom, and which one.
    marks: BTreeMap<(ClientID, u32), Option<ID>>,
    /// The items that blocks here come right after, and how many each. After the value of a
    /// map's key comes only one that replaces it.
    followed: BTreeMap<(ClientID, u32), usize>,
    size: usize,
}

#[derive(Debug, Default)]
struct Writer {
    blocks: BTreeMap<u32, Held>,
    size: usize,
}

#[derive(Debug)]
struct Held {
    links: Links,
    atoms: Box<[u32]>,
    bytes: Box<[u8]>,
}

impl Held {
    /// About what it takes in memory.
    fn size(&self) -> usize {
        size_of::<Held>() + 64 + self.bytes.len() + self.atoms.len() * 4
    }
}

/// The blocks of a [`Pool`] that a document can take in together, by where each starts.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Chosen(BTreeMap<ClientID, Vec<u32>>);

impl Chosen {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn contains(&self, client: ClientID, clock: u32) -> bool {
        let blocks = self.0.get(&client);
        blocks.is_some_and(|blocks| blocks.binary_search(&clock).is_ok())
    }
}

impl Pool {
    pub(super) fn is_empty(&self) -> bool {
        self.clients.is_empty()
    }

    /// About how much memory it takes.
    pub(super) fn size(&self) -> usize {
        self.size
    }

    /// How many writers' blocks it has.
    pub(super) fn writers(&self) -> usize {
        self.clients.len()
    }

    /// Whether a block here is a new value in the place of the one of a map's key which
    /// `client` wrote at `clock`.
    pub(super) fn replaces(&self, client: ClientID, clock: u32) -> bool {
        self.followed.contains_key(&(client, clock))
    }

    pub(super) fn add(&mut self, block: &Block) {
        let Block { client, links, .. } = *block;
        let needs = |links: &Links| links.needs().next().is_some();
        let blocks = self.clients.get(&client).map(|writer| &writer.blocks);
        if let Some(blocks) = blocks {
            let before = blocks.range(..=links.clock).next_back();
            if let Some((_, before)) = before {
                let same = before.links.clock == links.clock && before.links.end == links.end;
                // What its document collected needs nothing any more, though it did when it
                // was written.
                let is_freer = |held: &Held| !needs(&links) && needs(&held.links);
                // The one that still has its content says more.
                let better = same && (before.links.gone && !links.gone || is_freer(before));
                if before.links.end >= links.end && !better {
                    return;
                }
                let after = blocks.range((Excluded(links.clock), Unbounded)).next();
                if !better
                    && after.is_some_and(|(&start, after)| {
                        let replaces = (before.links.clock == links.clock && is_freer(before))
                            || (after.links.end == links.end && is_freer(after));
                        start <= before.links.end && after.links.end >= links.end && !replaces
                    })
                {
                    return;
                }
            }
            let covered: Vec<u32> = (blocks.range(links.clock..))
                .take_while(|(_, held)| held.links.end <= links.end)
                .map(|(&start, _)| start)
                .collect();
            for start in covered {
                self.remove(client, start);
            }
        }
        self.insert(block);
        // A neighbour which this and the one beyond it cover.
        let blocks = &self.clients[&client].blocks;
        let mut before = blocks.range(..links.clock).rev();
        let mut after = blocks.range((Excluded(links.clock), Unbounded));
        let mut covered = Vec::new();
        if let (Some((&near, _)), Some((_, far))) = (before.next(), before.next())
            && far.links.end >= links.clock
        {
            covered.push(near);
        }
        if let (Some((&near, _)), Some((&far, _))) = (after.next(), after.next())
            && links.end >= far
        {
            covered.push(near);
        }
        for start in covered {
            self.remove(client, start);
        }
    }

    fn insert(&mut self, block: &Block) {
        let Block { client, links, .. } = *block;
        let held = Held {
            links,
            atoms: block.atoms.as_slice().into(),
            bytes: block.bytes.into(),
        };
        if links.atom_mark {
            self.marks.insert((client, links.clock), links.atom_for);
        }
        if let Some(old) = links.origin {
            *self.followed.entry((old.client, old.clock)).or_default() += 1;
        }
        let writer = self.clients.entry(client).or_default();
        self.size += held.size();
        writer.size += held.size();
        writer.blocks.insert(links.clock, held);
    }

    fn remove(&mut self, client: ClientID, start: u32) {
        let Some(writer) = self.clients.get_mut(&client) else {
            return;
        };
        let Some(held) = writer.blocks.remove(&start) else {
            return;
        };
        self.size -= held.size();
        writer.size -= held.size();
        if writer.blocks.is_empty() {
            self.clients.remove(&client);
        }
        if held.links.atom_mark {
            self.marks.remove(&(client, start));
        }
        if let Some(old) = held.links.origin
            && let Some(count) = self.followed.get_mut(&(old.client, old.clock))
        {
            *count -= 1;
            if *count == 0 {
                self.followed.remove(&(old.client, old.clock));
            }
        }
    }

    /// Everything a document with all of `seen` and `with` can take in: each block whose
    /// writer's earlier ones, neighbours and parent are there or go in too. What `bars` holds
    /// does not, nor what builds on it.
    ///
    /// Each writer's blocks are gone through in order up to the first that lacks something,
    /// and again from there once that is there. So it costs what goes in, and one look for
    /// each writer.
    pub(super) fn choose(&self, seen: &StateVector, with: &IdSet, bars: &IdSet) -> Chosen {
        let mut chosen = Chosen::default();
        let mut reached: HashMap<ClientID, u32> = HashMap::new();
        // Whose blocks wait for which id.
        let mut stopped: BTreeMap<(ClientID, u32), Vec<ClientID>> = BTreeMap::new();
        let mut queue: Vec<ClientID> = self.clients.keys().copied().collect();
        while let Some(client) = queue.pop() {
            let Some(writer) = self.clients.get(&client) else {
                continue;
            };
            let from = *(reached.entry(client)).or_insert_with(|| seen.get(&client));
            let mut at = from;
            loop {
                if let Some(end) = end_in(with, client, at) {
                    at = end;
                }
                // Of those that start by then, the last goes furthest.
                let next = writer.blocks.range(..=at).next_back();
                let Some((&start, held)) = next.filter(|(_, held)| held.links.end > at) else {
                    break;
                };
                if bars.contains(&ID::new(client, start)) {
                    break;
                }
                let there = |id: &ID| {
                    let reach = match reached.get(&id.client) {
                        _ if id.client == client => at,
                        Some(&reach) => reach,
                        None => seen.get(&id.client),
                    };
                    id.clock < reach || with.contains(id)
                };
                if let Some(lacks) = held.links.needs().find(|id| !there(id)) {
                    let waits = stopped.entry((lacks.client, lacks.clock)).or_default();
                    waits.push(client);
                    break;
                }
                chosen.0.entry(client).or_default().push(start);
                at = held.links.end;
            }
            if at > from {
                reached.insert(client, at);
                while let Some((&id, _)) = stopped.range((client, 0)..(client, at)).next() {
                    queue.extend(stopped.remove(&id).into_iter().flatten());
                }
            }
        }
        chosen
    }

    /// The ids of what is in `chosen`.
    pub(super) fn ids(&self, chosen: &Chosen) -> IdSet {
        let mut ids = IdSet::new();
        for (&client, starts) in &chosen.0 {
            for start in starts {
                let links = &self.clients[&client].blocks[start].links;
                ids.insert(ID::new(client, links.clock), links.end - links.clock);
            }
        }
        ids
    }

    /// What in `chosen` could leave a map's key without a value, or an atom without what makes
    /// it one: a value that was deleted before it got here, as the one that took its place can
    /// be missing, and a character that stands for an atom, while such formatting waits.
    ///
    /// The document has `seen`, and `is_entry` says of an item of it whether it is a value of a
    /// map's key.
    pub(super) fn doubt(
        &self,
        chosen: &Chosen,
        seen: &StateVector,
        is_entry: impl Fn(&ID) -> bool,
    ) -> Option<Doubt> {
        let mut known = HashMap::new();
        let mut doubt = Doubt::default();
        for (&client, starts) in &chosen.0 {
            for &start in starts {
                let held = &self.clients[&client].blocks[&start];
                if held.links.gone && self.is_entry((client, start), &is_entry, &mut known) {
                    doubt.entries.push((client, start));
                }
                if !held.atoms.is_empty() {
                    doubt.atoms.push((client, start));
                }
            }
        }
        if !self.keeps_marks(chosen, seen) {
            doubt.atoms.clear();
        }
        (!doubt.entries.is_empty() || !doubt.atoms.is_empty()).then_some(doubt)
    }

    /// Whether something that makes a character an atom still waits once a document that has
    /// `seen` takes `chosen` in.
    pub(super) fn keeps_marks(&self, chosen: &Chosen, seen: &StateVector) -> bool {
        self.marks_kept(chosen, seen).next().is_some()
    }

    fn marks_kept(&self, chosen: &Chosen, seen: &StateVector) -> impl Iterator<Item = Option<ID>> {
        let waits = |&(c, at): &(_, _)| !chosen.contains(c, at) && at >= seen.get(&c);
        let kept = self.marks.iter().filter(move |(at, _)| waits(at));
        kept.map(|(_, atom)| *atom)
    }

    /// Whether the block at `at` is the value of a map's key: it says so, or it comes after
    /// one that is. `known` keeps the answers.
    fn is_entry(
        &self,
        at: (ClientID, u32),
        in_document: &impl Fn(&ID) -> bool,
        known: &mut HashMap<(ClientID, u32), bool>,
    ) -> bool {
        let mut passed = Vec::new();
        let mut next = Some(at);
        let answer = loop {
            let Some(at) = next else {
                break false;
            };
            if let Some(&answer) = known.get(&at) {
                break answer;
            }
            // Should they go round in a circle, none of them is one.
            known.insert(at, false);
            passed.push(at);
            let links = self.clients[&at.0].blocks[&at.1].links;
            if links.entry {
                break true;
            }
            let Some(origin) = links.origin else {
                break false;
            };
            next = self.block_with(&origin);
            if next.is_none() {
                break in_document(&origin);
            }
        };
        known.extend(passed.into_iter().map(|at| (at, answer)));
        answer
    }

    /// Where the block that has `id` starts.
    fn block_with(&self, id: &ID) -> Option<(ClientID, u32)> {
        let blocks = &self.clients.get(&id.client)?.blocks;
        let (&start, held) = blocks.range(..=id.clock).next_back()?;
        (held.links.end > id.clock).then_some((id.client, start))
    }

    /// The blocks of `doubt` in `chosen` with a character that stands for an atom and whose
    /// formatting waits. `own` says what it has without that: none, or one that was written
    /// for it, or not. yrs extends formatting over what is typed beside it, so a character can
    /// be without one of its own for good; it is held back only if the one here can be its.
    pub(super) fn literals(
        &self,
        doubt: &Doubt,
        chosen: &Chosen,
        seen: &StateVector,
        own: impl Fn(&ID) -> Option<bool>,
    ) -> IdSet {
        let mut ids = IdSet::new();
        if doubt.atoms.is_empty() {
            return ids;
        }
        let kept = self.marks_kept(chosen, seen);
        let named: BTreeSet<_> = kept.map(|atom| atom.map(|a| (a.client, a.clock))).collect();
        let is_atom = |id: &ID| match own(id) {
            None => false,
            Some(true) => true,
            Some(false) => !named.contains(&None) && !named.contains(&Some((id.client, id.clock))),
        };
        for &(client, start) in &doubt.atoms {
            let atoms = &self.clients[&client].blocks[&start].atoms;
            let is_there = chosen.contains(client, start);
            if is_there && !atoms.iter().all(|&clock| is_atom(&ID::new(client, clock))) {
                ids.insert(ID::new(client, start), 1);
            }
        }
        ids
    }

    /// The values in `doubt` that `chosen` brings already deleted and `is_missed` says of that
    /// their key now has none, with the map each is in if that is new too.
    pub(super) fn missed(
        &self,
        doubt: &Doubt,
        chosen: &Chosen,
        is_missed: impl Fn(&ID) -> bool,
    ) -> IdSet {
        let mut ids = IdSet::new();
        for &(client, start) in &doubt.entries {
            // One block can hold several values of a key; each took the place of the one before.
            let end = self.clients[&client].blocks[&start].links.end;
            if is_missed(&ID::new(client, end - 1)) {
                ids.insert(ID::new(client, start), 1);
            }
        }
        ids.merge(&self.around(&ids, chosen))
    }

    /// The new types in `chosen` that what is at `ids` is in, each the innermost.
    pub(super) fn around(&self, ids: &IdSet, chosen: &Chosen) -> IdSet {
        let mut around = IdSet::new();
        for (client, ranges) in ids.iter() {
            for start in ranges.iter().cloned().flatten() {
                if let Some((client, start)) = self.parent_in(chosen, (*client, start)) {
                    around.insert(ID::new(client, start), 1);
                }
            }
        }
        around
    }

    /// All the new types in `chosen` that what is at `ids` is in.
    pub(super) fn all_around(&self, ids: &IdSet, chosen: &Chosen) -> IdSet {
        let mut all = IdSet::new();
        let mut next = self.around(ids, chosen);
        while !next.is_empty() {
            all.merge_with(next.clone());
            next = self.around(&next, chosen).diff(&all);
        }
        all
    }

    /// Everything in `doubt`.
    pub(super) fn doubtful(doubt: &Doubt) -> IdSet {
        let mut ids = IdSet::new();
        for &(client, start) in doubt.entries.iter().chain(&doubt.atoms) {
            ids.insert(ID::new(client, start), 1);
        }
        ids
    }

    /// The block in `chosen` that brings the type which the block at `at` is in.
    fn parent_in(&self, chosen: &Chosen, mut at: (ClientID, u32)) -> Option<(ClientID, u32)> {
        let mut passed = BTreeSet::new();
        while passed.insert(at) {
            let links = &self.clients.get(&at.0)?.blocks.get(&at.1)?.links;
            let id = links.parent.or(links.origin).or(links.right_origin)?;
            at = self.block_with(&id)?;
            if !chosen.contains(at.0, at.1) {
                return None;
            }
            if links.parent.is_some() {
                return Some(at);
            }
        }
        None
    }

    /// Updates that together are the blocks of `chosen`, or all, and `deletes`. The first has
    /// each block that starts where the one before it ends, or later; those over another are in
    /// the second.
    pub(super) fn updates(&self, chosen: Option<&Chosen>, deletes: &IdSet) -> Vec<Vec<u8>> {
        let (mut first, mut second) = (Vec::new(), Vec::new());
        for (&client, writer) in &self.clients {
            let blocks: Vec<&Held> = match chosen.map(|chosen| chosen.0.get(&client)) {
                None => writer.blocks.values().collect(),
                Some(None) => continue,
                Some(Some(starts)) => starts.iter().map(|at| &writer.blocks[at]).collect(),
            };
            let (mut apart, mut over) = (Vec::new(), Vec::new());
            let mut end = 0;
            for held in blocks {
                let block = (held.links, &*held.bytes);
                if held.links.clock >= end {
                    end = held.links.end;
                    apart.push(block);
                } else {
                    over.push(block);
                }
            }
            first.push((client, apart));
            second.push((client, over));
        }
        let mut updates = Vec::new();
        if first.iter().any(|(_, blocks)| !blocks.is_empty()) || !deletes.is_empty() {
            updates.push(write_update(first, deletes));
        }
        if second.iter().any(|(_, blocks)| !blocks.is_empty()) {
            updates.push(write_update(second, &IdSet::new()));
        }
        updates
    }

    /// Drop what a document with all of `seen` and `with` has.
    pub(super) fn forget(&mut self, seen: &StateVector, with: &IdSet) {
        let mut there = Vec::new();
        for (&client, writer) in &self.clients {
            let clock = seen.get(&client);
            let known = |held: &Held| {
                held.links.end <= clock
                    || end_in(with, client, held.links.clock.max(clock))
                        .is_some_and(|end| held.links.end <= end)
            };
            let blocks = writer.blocks.iter();
            if with.is_empty() {
                let known = blocks.take_while(|(_, held)| known(held));
                there.extend(known.map(|(&start, _)| (client, start)));
            } else {
                let known = blocks.filter(|(_, held)| known(held));
                there.extend(known.map(|(&start, _)| (client, start)));
            }
        }
        for (client, start) in there {
            self.remove(client, start);
        }
    }

    /// Drop all that is here of a writer, whoever has most first, until the rest takes no more
    /// than `size` and is of no more than `writers`. Answers where the blocks of each ended.
    ///
    /// Never a part of a writer's: a cut can fall inside what one edit wrote, and the blocks
    /// before it would go in without the others and leave a document that does not read.
    pub(super) fn shrink_to(&mut self, size: usize, writers: usize) -> Vec<(ClientID, u32)> {
        let sizes = self.clients.iter().map(|(&client, w)| (w.size, client));
        let mut largest: Vec<(usize, ClientID)> = sizes.collect();
        largest.sort_unstable_by(|a, b| b.cmp(a));
        let mut dropped = Vec::new();
        for (_, client) in largest {
            if self.size <= size && self.clients.len() <= writers {
                break;
            }
            let blocks = &self.clients[&client].blocks;
            dropped.extend(blocks.values().last().map(|held| (client, held.links.end)));
            for start in blocks.keys().copied().collect::<Vec<_>>() {
                self.remove(client, start);
            }
        }
        dropped
    }
}

/// Where the range of `ids` that has `clock` ends.
fn end_in(ids: &IdSet, client: ClientID, clock: u32) -> Option<u32> {
    let mut ranges = ids.get(&client)?.iter();
    ranges.find_map(|(range, _)| range.contains(&clock).then_some(range.end))
}

/// See [`Pool::doubt`].
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Doubt {
    entries: Vec<(ClientID, u32)>,
    /// The blocks with characters that stand for atoms.
    atoms: Vec<(ClientID, u32)>,
}
