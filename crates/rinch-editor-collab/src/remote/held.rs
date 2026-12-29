//! The live selection, held to its characters while an update is applied.

use yrs::branch::{Branch, BranchID};
use yrs::{
    Assoc, ClientID, ID, IndexedSequence, ReadTxn, StateVector, StickyIndex, Text, TextRef,
    Transact,
};

use rinch_editor_core::{EditorState, Node, Pos, Selection};

use super::carry::{carried_into, flat_units};
use super::cell_of;
use crate::projection::CollabDoc;
use crate::sticky::{anchor_bytes, textblock_ranges};

/// The two ends of a text selection by the block and the characters they are at, taken
/// before a peer's update is applied and asked for after it ([`HeldEnds::now`]).
///
/// The text rule (`carry::carried_position`) pairs the changed blocks by index, which an
/// update that adds, removes, splits or joins a block breaks. The CRDT knows which block and
/// which character is which, so it is asked for those, and for nothing it cannot show.
///
/// Holding is paid for by every update, so it reads the caret's own block and no other. In
/// a table, whose cells are only found by reading it, nothing is held.
pub(crate) struct HeldEnds {
    anchor: Option<HeldEnd>,
    head: Option<HeldEnd>,
    /// What the CRDT held before the update: a block past it is one the update inserted.
    seen: StateVector,
}

/// Which end of the selection is asked about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum End {
    Anchor,
    Head,
}

/// Which character an end keeps to, while it has the choice.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Side {
    /// The one before it: a caret, and the later end of a range.
    Before,
    /// The one after it: the earlier end of a range, so that text a peer types there
    /// stays out.
    After,
}

/// Where [`HeldEnds::now`] finds an end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Found {
    /// Beside a character that was beside it.
    Beside(usize),
    /// In its own block, where the text rule puts it: both characters are gone.
    InBlock(usize),
}

struct HeldEnd {
    /// An anchor on the block's text as a whole that outlives the block
    /// ([`anchor_bytes`]).
    block: Vec<u8>,
    /// The characters before and after the end.
    beside: [Option<ID>; 2],
    /// The first and the last character of the block.
    edges: [Option<ID>; 2],
}

impl HeldEnds {
    /// Hold `state`'s selection. `None` unless it is a text selection with an end in
    /// text the CRDT holds. The caller answers for `state`'s document being the CRDT's read.
    pub(crate) fn hold(cdoc: &CollabDoc, state: &EditorState) -> Option<HeldEnds> {
        let Selection::Text(_) = &state.selection else {
            return None;
        };
        let held = HeldEnds {
            anchor: hold_at(cdoc, &state.doc, state.selection.anchor()),
            head: hold_at(cdoc, &state.doc, state.selection.head()),
            seen: cdoc.state_vector(),
        };
        (held.anchor.is_some() || held.head.is_some()).then_some(held)
    }

    /// Whether the character `id` names (`"<client>:<clock>"`, an inline atom's identity)
    /// was in the CRDT before the update.
    pub(super) fn had(&self, id: &str) -> bool {
        let Some((client, clock)) = id.split_once(':') else {
            return false;
        };
        let (Ok(client), Ok(clock)) = (client.parse(), clock.parse::<u32>()) else {
            return false;
        };
        clock < self.seen.get(&ClientID::new(client))
    }

    /// Where `end`, which was at `pos` of `old`, is in `target`, the document `cdoc` reads
    /// as now:
    ///
    /// 1. Beside the character it keeps to (`side`), if that is still there.
    /// 2. Where a split or a join, as this editor writes them, put that character
    ///    ([`Self::split_off`], [`Self::written_whole`]).
    /// 3. Beside the character on its other side.
    /// 4. In its own block, by the text rule, while the first or the last character of the
    ///    block is still there.
    ///
    /// `None` when it was not held, or its block is gone, or holds another text, and was not
    /// written again next to where it stood.
    pub(crate) fn now(
        &self,
        end: End,
        side: Side,
        pos: usize,
        cdoc: &CollabDoc,
        (old, target): (&Node, &Node),
    ) -> Option<Found> {
        let held = match end {
            End::Anchor => self.anchor.as_ref()?,
            End::Head => self.head.as_ref()?,
        };
        let was = old.resolve(Pos(pos)).ok()?;
        let units = flat_units(was.parent())?;
        let (at, stood) = cdoc.locate_with_place(target, &held.block)?;
        let end = HeldAt {
            held,
            units: &units,
            offset: was.parent_offset(),
        };
        if let Some(place) = stood {
            let start = self.written_whole(&end, was.start(was.depth()), place, cdoc, old, target);
            return Some(Found::Beside(start? + end.offset));
        }
        let start = at.pos.0;
        let txn = cdoc.doc.transact();
        let block = Stored::at(&txn, cdoc, target, start)?;
        // The earlier end of a range at the end of a text is held as such, so that what a
        // peer types on there stays out.
        let last = end.offset == units.len();
        let stop = start + block.units.len();
        if units.is_empty() {
            return Some(Found::Beside(match side {
                Side::Before => start,
                Side::After => stop,
            }));
        }
        // The start of a text is held as such by a caret, not by its first character: what
        // a peer types there goes after the caret, as the text rule has it.
        let beside = |after: bool| -> Option<usize> {
            let at = block.place_of(&txn, held.beside[usize::from(after)]?)?;
            Some(match after {
                true if end.offset == 0 && side == Side::Before => start,
                true => start + at,
                false if last && side == Side::After => stop,
                false => start + at + 1,
            })
        };
        // The side it keeps to, or the other one at an end of the text.
        let after = match side {
            Side::Before => end.offset == 0,
            Side::After => !last,
        };
        beside(after)
            .or_else(|| {
                let own = end.offset - usize::from(!after);
                self.split_off(&end, own, &txn, &block, cdoc, target)
            })
            .or_else(|| beside(!after))
            .map(Found::Beside)
            .or_else(|| {
                // A text can be given another paragraph's content whole: with neither edge
                // left it is no longer this one.
                let mut edges = held.edges.iter().flatten();
                edges.find(|id| block.place_of(&txn, **id).is_some())?;
                let (old_at, new_at) = (was.start(was.depth()) - 1, start - 1);
                let new = target.resolve(Pos(start)).ok()?;
                carried_into(was.parent(), new.parent(), old_at, new_at, pos).map(Found::InBlock)
            })
    }

    /// Where a split put an end whose character `own` (its index in the old text) is gone
    /// from its `block`. The projection has no move: a split deletes the shorter half and
    /// writes it as the text of a new block next to this one. So the block beside must be
    /// new, and what it was written with must be this text's end (or start, in the block
    /// before) as far as `own`, gone from here to its very edge.
    fn split_off<T: ReadTxn>(
        &self,
        end: &HeldAt,
        own: usize,
        txn: &T,
        block: &Stored,
        cdoc: &CollabDoc,
        target: &Node,
    ) -> Option<usize> {
        let blocks = textblock_ranges(target);
        let index = blocks.iter().position(|(start, _)| *start == block.start)?;
        let gone = |edge: Option<ID>| edge.is_some_and(|id| block.place_of(txn, id).is_none());
        let new_text = |index: usize| self.written(txn, cdoc, target, blocks.get(index)?.0);
        let len = end.units.len();
        if gone(end.held.edges[1])
            && let Some((start, tail)) = new_text(index + 1)
            && tail.len() < len
            && end.units.ends_with(&tail)
            && own >= len - tail.len()
        {
            return Some(start + end.offset - (len - tail.len()));
        }
        if gone(end.held.edges[0])
            && let Some((start, head)) = new_text(index.checked_sub(1)?)
            && head.len() < len
            && end.units.starts_with(&head)
            && own < head.len()
        {
            return Some(start + end.offset);
        }
        None
    }

    /// Where the whole text of an end's block, which is gone from `place`, starts now, if
    /// it was written again right there: as the text of a new block (one that changed kind),
    /// or at the near end of the block it was next to (a join), whose own text is unchanged.
    /// `old_start` is where the block's text started in `old`.
    fn written_whole(
        &self,
        end: &HeldAt,
        old_start: usize,
        place: usize,
        cdoc: &CollabDoc,
        old: &Node,
        target: &Node,
    ) -> Option<usize> {
        let text = end.units;
        if text.is_empty() {
            return None;
        }
        let (was, now) = (textblock_ranges(old), textblock_ranges(target));
        let old_index = was.iter().position(|(start, _)| *start == old_start)?;
        let next = now.partition_point(|(start, _)| *start < place);
        let txn = cdoc.doc.transact();
        // The block after the place, then the one before it, each with its old neighbour.
        let after = (Some(next), Some(old_index + 1));
        let before = (next.checked_sub(1), old_index.checked_sub(1));
        for (now_at, was_at, is_after) in [(after.0, after.1, true), (before.0, before.1, false)] {
            let Some((start, stop)) = now_at.and_then(|i| now.get(i)).copied() else {
                continue;
            };
            if let Some((start, written)) = self.written(&txn, cdoc, target, start)
                && written == text
            {
                return Some(start);
            }
            let units = |doc: &Node, start: usize| {
                cell_of(doc, start)
                    .is_none()
                    .then(|| flat_units(doc.resolve(Pos(start)).ok()?.parent()))
                    .flatten()
            };
            let Some(joined) = units(target, start) else {
                continue;
            };
            let Some(own) = was_at
                .and_then(|i| was.get(i))
                .and_then(|(start, _)| units(old, *start))
            else {
                continue;
            };
            // An empty block is never the one a join keeps.
            if own.is_empty() || joined.len() < own.len() + text.len() {
                continue;
            }
            if is_after && joined.starts_with(text) && joined.ends_with(&own) {
                return Some(start);
            }
            if !is_after && joined.starts_with(&own) && joined.ends_with(text) {
                return Some(stop - text.len());
            }
        }
        None
    }

    /// The text the block at `start` of `target` was written with, and where it starts, if
    /// the update inserted that block. A block's text is written with it, so its characters
    /// have the ids right after the `Text`'s own. What was typed before them since is left
    /// out; with anything typed after them there is no telling where they ended (a word
    /// typed a letter at a time has such ids too), and the answer is `None`. So it is in a
    /// table, whose cells no split or join writes.
    fn written<T: ReadTxn>(
        &self,
        txn: &T,
        cdoc: &CollabDoc,
        target: &Node,
        start: usize,
    ) -> Option<(usize, Vec<char>)> {
        if cell_of(target, start).is_some() {
            return None;
        }
        let block = Stored::at(txn, cdoc, target, start)?;
        let BranchID::Nested(text) = AsRef::<Branch>::as_ref(&block.text).id() else {
            return None;
        };
        if text.clock < self.seen.get(&text.client) {
            return None;
        }
        let id = |units: u32| ID::new(text.client, text.clock + 1 + units);
        let first = block.place_of(txn, id(0))?;
        let written = &block.units[first..];
        let last = id(utf16(&written[..written.len() - 1]));
        (block.place_of(txn, last)? == block.units.len() - 1)
            .then(|| (start + first, written.to_vec()))
    }
}

/// An end as it was: what is held of it, its block's text and its offset there.
struct HeldAt<'a> {
    held: &'a HeldEnd,
    units: &'a [char],
    offset: usize,
}

/// A textblock of the model with the CRDT text behind it.
struct Stored {
    text: TextRef,
    /// Where its content starts in the document.
    start: usize,
    units: Vec<char>,
}

impl Stored {
    /// The textblock whose content starts at `start` of `doc`. `None` where the model reads
    /// its text as something else than is stored.
    fn at<T: ReadTxn>(txn: &T, cdoc: &CollabDoc, doc: &Node, start: usize) -> Option<Stored> {
        let at = doc.resolve(Pos(start)).ok()?;
        let units = flat_units(at.parent())?;
        let (text, _) = cdoc.stored_text(txn, &at, false)?;
        (text.len(txn) == utf16(&units)).then_some(Stored { text, start, units })
    }

    /// Which character of the text `id` is. `None` when it is deleted, or not of this text.
    fn place_of<T: ReadTxn>(&self, txn: &T, id: ID) -> Option<usize> {
        let found = StickyIndex::from_id(id, Assoc::After).get_offset(txn)?;
        let own: &Branch = self.text.as_ref();
        if found.branch.id() != own.id() {
            return None;
        }
        // A deleted character answers the place it was at.
        let there = self.text.sticky_index(txn, found.index, Assoc::After)?;
        if there.id() != Some(&id) {
            return None;
        }
        let mut before = 0;
        self.units.iter().position(|c| {
            let here = before == found.index;
            before += c.len_utf16() as u32;
            here
        })
    }
}

/// How long `units` are in the CRDT.
fn utf16(units: &[char]) -> u32 {
    units.iter().map(|c| c.len_utf16() as u32).sum()
}

/// Hold `pos`, without reading what is not on the way to it: `None` in a table, and in a
/// text the model reads as something else.
fn hold_at(cdoc: &CollabDoc, doc: &Node, pos: Pos) -> Option<HeldEnd> {
    let at = doc.resolve(pos).ok()?;
    if cell_of(doc, pos.0).is_some() {
        return None;
    }
    let units = flat_units(at.parent())?;
    let txn = cdoc.doc.transact();
    let (text, entries) = cdoc.stored_text(&txn, &at, true)?;
    if text.len(&txn) != utf16(&units) {
        return None;
    }
    let id = |index: usize| -> Option<ID> {
        let before = units.get(..index).filter(|_| index < units.len())?;
        text.sticky_index(&txn, utf16(before), Assoc::After)?
            .id()
            .copied()
    };
    let offset = at.parent_offset();
    Some(HeldEnd {
        block: anchor_bytes(&text.sticky_index(&txn, 0, Assoc::Before)?, &entries),
        beside: [offset.checked_sub(1).and_then(id), id(offset)],
        edges: [id(0), units.len().checked_sub(1).and_then(id)],
    })
}
