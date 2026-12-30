//! The live selection, held to its characters while an update is applied.

use yrs::branch::{Branch, BranchID};
use yrs::{Assoc, ID, IndexedSequence, ReadTxn, StateVector, StickyIndex, Text, TextRef, Transact};

use rinch_editor_core::{EditorState, Node, Pos, Selection};

use super::carry::{carried_into, flat_units};
use super::cell_of;
use crate::projection::{CollabDoc, child_map};
use crate::sticky::{anchor_bytes, textblock_ranges};
use crate::table::{have_cell_index, is_table_map};

/// The two ends of a text selection by the block and the characters they are at, taken
/// before a peer's update is applied and asked for after it ([`HeldEnds::caret`],
/// [`HeldEnds::range`]).
///
/// The text rule (`carry::carried_position`) pairs the changed blocks by index, which an
/// update that adds, removes, splits or joins a block breaks. The CRDT knows which block and
/// which character is which, so it is asked for those, and for nothing it cannot show.
///
/// Holding is paid for by every update, so it reads the block of each end and no other. A
/// table's cells are only found by reading it, so in one the ends of a range are held and a
/// caret is not.
#[derive(Debug)]
pub(crate) struct HeldEnds {
    anchor: Option<HeldEnd>,
    head: Option<HeldEnd>,
    /// What the CRDT held before the update: a block past it is one the update inserted.
    seen: StateVector,
}

/// Which character an end keeps to, while it has the choice.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The one before it: a caret, and the later end of a range.
    Before,
    /// The one after it: the earlier end of a range, so that text a peer types there
    /// stays out.
    After,
}

#[derive(Debug)]
struct HeldEnd {
    /// The block's text.
    text: BranchID,
    /// The start of the block's text, and the block's entry and those of the containers
    /// around it, outermost first: what [`Self::block`] is made of. Kept as they are,
    /// as few updates ask for it.
    anchors: (StickyIndex, Vec<StickyIndex>),
    /// The characters before and after the end.
    beside: [Option<ID>; 2],
    /// The first and the last character of the block.
    edges: [Option<ID>; 2],
}

impl HeldEnd {
    /// An anchor on the block's text as a whole that outlives the block
    /// ([`anchor_bytes`]).
    fn block(&self) -> Vec<u8> {
        anchor_bytes(&self.anchors.0, &self.anchors.1)
    }
}

impl HeldEnds {
    /// Hold `state`'s selection. `None` unless it is a text selection. The caller answers
    /// for `state`'s document being the CRDT's read.
    pub(crate) fn hold(cdoc: &CollabDoc, state: &EditorState) -> Option<HeldEnds> {
        let Selection::Text(_) = &state.selection else {
            return None;
        };
        let (anchor, head) = (state.selection.anchor(), state.selection.head());
        let is_caret = anchor == head;
        if is_caret && cell_of(&state.doc, head.0).is_some() {
            return None;
        }
        if !is_caret {
            index_tables(cdoc, &state.doc, [anchor, head]);
        }
        Some(HeldEnds {
            anchor: (!is_caret)
                .then(|| hold_at(cdoc, &state.doc, anchor))
                .flatten(),
            head: hold_at(cdoc, &state.doc, head),
            seen: cdoc.state_vector(),
        })
    }

    /// Where a caret at the head, which was at `pos` of `old`, is in `target`, the document
    /// `cdoc` reads as now:
    ///
    /// 1. Beside the character before it, if that is still there.
    /// 2. Where a split or a join, as this editor writes them, put that character
    ///    ([`Self::split_off`], [`Self::written_whole`]).
    /// 3. Beside the character after it.
    /// 4. In its own block, while the first or the last character of that is still there:
    ///    where the character before it stood, after what a peer wrote in its place, or by
    ///    the text rule if the CRDT no longer knows.
    ///
    /// `None` when it was not held, or its block is gone, or holds another text, and was not
    /// written again next to where it stood.
    ///
    /// `paired` is where the text puts it: if that is in its own block, by the id of the
    /// block's text, the document is not searched for the block.
    pub(crate) fn caret(
        &self,
        (pos, paired): (usize, Option<usize>),
        cdoc: &CollabDoc,
        (old, target): (&Node, &Node),
    ) -> Option<usize> {
        let held = self.head.as_ref()?;
        let was = old.resolve(Pos(pos)).ok()?;
        let units = flat_units(was.parent())?;
        let end = HeldAt {
            held,
            units: &units,
            offset: was.parent_offset(),
        };
        let own = paired.and_then(|at| {
            let at = target.resolve(Pos(at)).ok()?;
            let start = at.start(at.depth());
            Stored::at(&cdoc.doc.transact(), cdoc, target, start)
                .filter(|block| AsRef::<Branch>::as_ref(&block.text).id() == held.text)
        });
        let block = match own {
            Some(block) => block,
            None => {
                let (at, stood) = cdoc.locate_with_place(target, &held.block())?;
                if let Some(place) = stood {
                    let old_start = was.start(was.depth());
                    let start = self.written_whole(&end, old_start, place, cdoc, old, target);
                    return Some(start? + end.offset);
                }
                Stored::at(&cdoc.doc.transact(), cdoc, target, at.pos.0)?
            }
        };
        let start = block.start;
        let txn = cdoc.doc.transact();
        if units.is_empty() {
            return Some(start);
        }
        // The side it keeps to, or the other one at the start of the text.
        let after = end.offset == 0;
        end.beside(&txn, &block, Side::Before, after)
            .or_else(|| {
                let own = end.offset - usize::from(!after);
                self.split_off(&end, own, &txn, &block, cdoc, target)
            })
            .or_else(|| end.beside(&txn, &block, Side::Before, !after))
            .or_else(|| {
                // A text can be given another paragraph's content whole: with neither edge
                // left it is no longer this one.
                let mut edges = held.edges.iter().flatten();
                edges.find(|id| block.place_of(&txn, **id).is_some())?;
                if let Some(at) = held.beside[0].and_then(|id| block.stood_at(&txn, id)) {
                    return Some(start + at);
                }
                let (old_at, new_at) = (was.start(was.depth()) - 1, start - 1);
                let new = target.resolve(Pos(start)).ok()?;
                carried_into(was.parent(), new.parent(), old_at, new_at, pos)
            })
    }

    /// Where the ends of a range, which were at `anchor` and `head` of `old`, are in
    /// `target`: each beside the character it has in the range (beside the other one at an end
    /// of a text, where the range has none), in its own block. `None` when that is gone:
    /// unlike a caret, a range in the wrong place deletes.
    pub(super) fn range(
        &self,
        (anchor, head): (usize, usize),
        cdoc: &CollabDoc,
        (old, target): (&Node, &Node),
    ) -> (Option<usize>, Option<usize>) {
        let side = |pos, other| match pos > other {
            true => Side::Before,
            false => Side::After,
        };
        let end = |held: &Option<HeldEnd>, pos, other| {
            end_of_range(held.as_ref()?, side(pos, other), pos, cdoc, (old, target))
        };
        (
            end(&self.anchor, anchor, head),
            end(&self.head, head, anchor),
        )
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
        let index = self.offset_of(txn, id)?;
        // A deleted character answers the place it was at.
        let there = self.text.sticky_index(txn, index, Assoc::After)?;
        if there.id() != Some(&id) {
            return None;
        }
        Some(self.units_before(index)).filter(|at| *at < self.units.len())
    }

    /// How many characters of the text stand before `id`, or before where it was deleted.
    fn stood_at<T: ReadTxn>(&self, txn: &T, id: ID) -> Option<usize> {
        self.offset_of(txn, id)
            .map(|index| self.units_before(index))
    }

    fn offset_of<T: ReadTxn>(&self, txn: &T, id: ID) -> Option<u32> {
        let found = StickyIndex::from_id(id, Assoc::After).get_offset(txn)?;
        let own: &Branch = self.text.as_ref();
        (found.branch.id() == own.id()).then_some(found.index)
    }

    fn units_before(&self, index: u32) -> usize {
        let mut before = 0;
        let is_before = |c: &&char| {
            let here = before < index;
            before += c.len_utf16() as u32;
            here
        };
        self.units.iter().take_while(is_before).count()
    }
}

impl HeldAt<'_> {
    /// Beside the character after it (`after`) or before it, if `block`, where it is, still
    /// has that one.
    fn beside<T: ReadTxn>(
        &self,
        txn: &T,
        block: &Stored,
        side: Side,
        after: bool,
    ) -> Option<usize> {
        let at = block.place_of(txn, self.held.beside[usize::from(after)]?)?;
        Some(match after {
            // The start of a text is held as such, not by its first character: what a peer
            // types there goes after a caret, and stays out of a range that ends there.
            true if self.offset == 0 && side == Side::Before => block.start,
            true => block.start + at,
            // The earlier end of a range at the end of a text is held as such too, so that
            // what a peer types on there stays out.
            false if self.offset == self.units.len() && side == Side::After => {
                block.start + block.units.len()
            }
            false => block.start + at + 1,
        })
    }
}

/// See [`HeldEnds::range`].
fn end_of_range(
    held: &HeldEnd,
    side: Side,
    pos: usize,
    cdoc: &CollabDoc,
    (old, target): (&Node, &Node),
) -> Option<usize> {
    let was = old.resolve(Pos(pos)).ok()?;
    let units = flat_units(was.parent())?;
    let (at, None) = cdoc.locate_with_place(target, &held.block())? else {
        return None;
    };
    let txn = cdoc.doc.transact();
    let block = Stored::at(&txn, cdoc, target, at.pos.0)?;
    if units.is_empty() {
        return Some(match side {
            Side::Before => block.start,
            Side::After => block.start + block.units.len(),
        });
    }
    let end = HeldAt {
        held,
        units: &units,
        offset: was.parent_offset(),
    };
    let after = match side {
        Side::Before => end.offset == 0,
        Side::After => end.offset < units.len(),
    };
    end.beside(&txn, &block, side, after)
}

/// How long `units` are in the CRDT.
fn utf16(units: &[char]) -> u32 {
    units.iter().map(|c| c.len_utf16() as u32).sum()
}

/// Have the top-level tables that `ends` are in read once, for this update and the ones after
/// it ([`have_cell_index`]).
fn index_tables(cdoc: &CollabDoc, doc: &Node, ends: [Pos; 2]) {
    if cdoc.top_void {
        // An index in the model is not one in the CRDT.
        return;
    }
    let txn = cdoc.doc.transact();
    for end in ends {
        let Ok(at) = doc.resolve(end) else { continue };
        if cell_of(doc, end.0).is_some()
            && let Some(map) = child_map(&txn, &cdoc.content, at.index(0) as u32)
            && is_table_map(&txn, &map)
        {
            have_cell_index(&txn, cdoc.uid, cdoc.epoch(), &map, at.node(1));
        }
    }
}

/// Hold `pos`. `None` in a text the model reads as something else.
fn hold_at(cdoc: &CollabDoc, doc: &Node, pos: Pos) -> Option<HeldEnd> {
    let at = doc.resolve(pos).ok()?;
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
        text: AsRef::<Branch>::as_ref(&text).id(),
        anchors: (text.sticky_index(&txn, 0, Assoc::Before)?, entries),
        beside: [offset.checked_sub(1).and_then(id), id(offset)],
        edges: [id(0), units.len().checked_sub(1).and_then(id)],
    })
}
