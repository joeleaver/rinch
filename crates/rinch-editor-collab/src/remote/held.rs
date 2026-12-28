//! The live selection, held to its characters while an update is applied.

use std::ops::Range;

use yrs::{Array, ArrayRef, Assoc, ID, IndexedSequence, Out, StateVector, Text, Transact};

use rinch_editor_core::{EditorState, Node, Pos, Selection};

use super::carry::flat_units;
use crate::projection::{CollabDoc, block_text, node_content, node_type};
use crate::sticky::anchor_bytes;

/// How much of the text on each side of an end is kept, to find it again by.
const CONTEXT: usize = 16;

/// How much text beside an end has to be found again for the place to count as the one it
/// moved to. Less counts only when it is the whole of what was inserted there.
const ENOUGH: usize = 4;

/// How many places that read like an end's are looked up in the CRDT.
const MOST_LOOKUPS: usize = 32;

/// The two ends of a text selection by the characters they are at, taken before a peer's
/// update is applied and found again after it, if they are needed.
///
/// A remote change reaches the model as one replace of every block it changed, and the
/// text alone says where the caret belongs only while each old block has the new one at
/// its index. An update that edits the caret's paragraph **and** adds, removes or splits
/// another block (a peer that typed and pressed Enter between two exchanges) breaks that,
/// and the caret went to the end of all that changed: what was typed next landed in the
/// peer's new paragraph. The CRDT knows which character is which, so it is asked instead.
///
/// It cannot be asked everything: the projection has no move, so the shorter half of a
/// split, a joined line and a block that changed kind are deleted and written again as new
/// characters (`gap_of_least_moved_text`, #1850), and an index on one of them answers the
/// place it was moved *from*. When an end's character is gone, its text is looked for among
/// what the update inserted ([`moved_to`]).
///
/// Holding is paid for by every update, so it reads the caret's own block and no other. In
/// a table, whose cells are only found by reading it, nothing is held.
pub(crate) struct HeldEnds {
    anchor: Option<HeldEnd>,
    /// `None` for a caret too: its head is its anchor.
    head: Option<HeldEnd>,
    is_caret: bool,
    /// What the CRDT held before the update: a character past it is one the update
    /// inserted.
    seen: StateVector,
}

/// Which end of the selection is asked about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum End {
    Anchor,
    Head,
}

/// Where [`HeldEnds::now`] finds an end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Found {
    /// Beside the character it was at.
    Character(usize),
    /// That character was deleted: where it was, or near where its block was.
    Near(usize),
}

struct HeldEnd {
    /// An anchor at the position that outlives its block ([`anchor_bytes`]).
    anchor: Vec<u8>,
    /// Whether the end keeps to the character before it (or to the one after it).
    after_its_char: bool,
    /// That character; `None` in an empty text.
    char: Option<ID>,
    /// The text on either side.
    before: Vec<char>,
    after: Vec<char>,
}

impl HeldEnds {
    /// Hold `state`'s selection. `None` unless it is a text selection with an end in
    /// text the CRDT holds. The caller answers for `state`'s document being the CRDT's read.
    pub(crate) fn hold(cdoc: &CollabDoc, state: &EditorState) -> Option<HeldEnds> {
        let Selection::Text(_) = &state.selection else {
            return None;
        };
        let (anchor, head) = (state.selection.anchor(), state.selection.head());
        // A caret stays behind the character just typed; a range keeps to the characters
        // inside it, so that what a peer types at its edges stays out.
        let hold = |end: Pos, other: Pos| hold_at(cdoc, &state.doc, end, end >= other);
        let is_caret = anchor == head;
        let held = HeldEnds {
            anchor: hold(anchor, head),
            head: (!is_caret).then(|| hold(head, anchor)).flatten(),
            is_caret,
            seen: cdoc.state_vector(),
        };
        (held.anchor.is_some() || held.head.is_some()).then_some(held)
    }

    /// Where `end` is in `target`, the document `cdoc` reads as now, whose top-level
    /// blocks `changed` are the ones the update changed. `None` when it was not held, or
    /// cannot be found: then the text decides (`carry::carried_position`).
    pub(crate) fn now(
        &self,
        end: End,
        cdoc: &CollabDoc,
        target: &Node,
        changed: Range<usize>,
    ) -> Option<Found> {
        let held = match end {
            End::Head if !self.is_caret => self.head.as_ref()?,
            _ => self.anchor.as_ref()?,
        };
        let at = cdoc.locate_sticky(target, &held.anchor)?;
        let pos = at.pos.0;
        let Some(char) = held.char else {
            return Some(match at.displaced {
                true => Found::Near(after_gone_block(target, pos)),
                false => Found::Character(pos),
            });
        };
        let beside = if held.after_its_char {
            pos.checked_sub(1)
        } else {
            Some(pos)
        };
        if !at.displaced && beside.and_then(|p| cdoc.char_id(target, Pos(p))) == Some(char) {
            return Some(Found::Character(pos));
        }
        if let Some(moved) = moved_to(held, &self.seen, cdoc, target, changed, pos) {
            return Some(Found::Character(moved));
        }
        Some(Found::Near(match at.displaced {
            true => after_gone_block(target, pos),
            false => pos,
        }))
    }
}

/// Hold `pos`, without reading what is not on the way to it: `None` where that would take
/// more (a table, a container with children the model does not show, a text the model reads
/// as something else).
fn hold_at(cdoc: &CollabDoc, doc: &Node, pos: Pos, after_its_char: bool) -> Option<HeldEnd> {
    let at = doc.resolve(pos).ok()?;
    let block = at.parent();
    if !block.is_textblock() {
        return None;
    }
    let units = flat_units(block)?;
    let offset = at.parent_offset();
    let txn = cdoc.doc.transact();
    let mut children: ArrayRef = cdoc.content.clone();
    let mut entries = Vec::with_capacity(at.depth());
    for depth in 0..at.depth() {
        if children.len(&txn) as usize != at.node(depth).child_count() {
            return None;
        }
        let index = at.index(depth) as u32;
        let Out::YMap(map) = children.get(&txn, index)? else {
            return None;
        };
        if node_type(&txn, &map)? != at.node(depth + 1).type_name() {
            return None;
        }
        entries.push(children.sticky_index(&txn, index, Assoc::After)?);
        if depth + 1 < at.depth() {
            children = node_content(&txn, &map)?;
            continue;
        }
        let text = block_text(&txn, &map)?;
        let utf16 = |chars: &[char]| chars.iter().map(|c| c.len_utf16() as u32).sum::<u32>();
        if text.len(&txn) != utf16(&units) {
            return None;
        }
        // At either end of a text there may be no character on the side asked for: the
        // one on the other side is the end's then.
        let after_its_char = match offset {
            0 => false,
            _ => after_its_char || offset == units.len(),
        };
        let first = offset - usize::from(after_its_char);
        let char = (first < units.len())
            .then(|| text.sticky_index(&txn, utf16(&units[..first]), Assoc::After))
            .flatten()
            .and_then(|sticky| sticky.id().copied());
        // The start of a text is held as such, not by its first character: what a peer
        // types there goes after a caret there, as the text rule has it.
        let assoc = match after_its_char || offset == 0 {
            true => Assoc::Before,
            false => Assoc::After,
        };
        let sticky = text.sticky_index(&txn, utf16(&units[..offset]), assoc)?;
        return Some(HeldEnd {
            anchor: anchor_bytes(&sticky, &entries),
            after_its_char,
            char,
            before: units[offset.saturating_sub(CONTEXT)..offset].to_vec(),
            after: units[offset..units.len().min(offset + CONTEXT)].to_vec(),
        });
    }
    None
}

/// Somewhere in the new document that reads like the place an end was at.
struct Place {
    pos: usize,
    /// How much of the text before and after it is the text that was there.
    before: usize,
    after: usize,
    /// The content range of its textblock.
    block: Range<usize>,
}

/// Where the text around `held` was moved to, the character it was at being deleted: the
/// place in the `changed` top-level blocks of `target` with the most of that text on both
/// sides, the nearest to `near` among equals, whose text the update inserted. `None` when
/// there is none: the text was deleted, not moved.
fn moved_to(
    held: &HeldEnd,
    seen: &StateVector,
    cdoc: &CollabDoc,
    target: &Node,
    changed: Range<usize>,
    near: usize,
) -> Option<usize> {
    let mut places = Vec::new();
    let mut start = 0;
    for index in 0..changed.end.min(target.child_count()) {
        let block = target.child(index);
        if index >= changed.start {
            places_in(held, block, start, &mut places);
        }
        start += block.node_size();
    }
    places.sort_by_key(|p| (std::cmp::Reverse(p.before + p.after), p.pos.abs_diff(near)));
    let inserted = |pos: usize| {
        cdoc.char_id(target, Pos(pos))
            .is_some_and(|id| id.clock >= seen.get(&id.client))
    };
    places
        .into_iter()
        .take(MOST_LOOKUPS)
        .find(|p| {
            // The character it was at, if it is there.
            let beside = match held.after_its_char {
                true if p.before > 0 => p.pos - 1,
                false if p.after == 0 => p.pos - 1,
                _ => p.pos,
            };
            let (from, to) = (p.pos - p.before, p.pos + p.after);
            inserted(beside)
                && (p.before + p.after >= ENOUGH
                    || (from == p.block.start || !inserted(from - 1))
                        && (to == p.block.end || !inserted(to)))
        })
        .map(|p| p.pos)
}

/// How many of `pairs` are equal before the first that is not.
fn shared<'a>(pairs: impl Iterator<Item = (&'a char, &'a char)>) -> usize {
    pairs.take_while(|(x, y)| x == y).count()
}

/// The places in `node`, which starts at `start`, worth a look by [`moved_to`]. A short
/// match is one only at an end of its block, where a split or a join puts text.
fn places_in(held: &HeldEnd, node: &Node, start: usize, out: &mut Vec<Place>) {
    if !node.is_textblock() {
        let mut at = start + 1;
        for i in 0..node.child_count() {
            places_in(held, node.child(i), at, out);
            at += node.child(i).node_size();
        }
        return;
    }
    let Some(units) = flat_units(node) else {
        return;
    };
    for at in 0..=units.len() {
        let (left, right) = units.split_at(at);
        let before = shared(held.before.iter().rev().zip(left.iter().rev()));
        let after = shared(held.after.iter().zip(right));
        let at_an_edge = before == left.len() || after == right.len();
        if before + after >= ENOUGH || (before + after > 0 && at_an_edge) {
            out.push(Place {
                pos: start + 1 + at,
                before,
                after,
                block: start + 1..start + 1 + units.len(),
            });
        }
    }
}

/// Where a caret goes whose block a peer deleted, `pos` being the end of the textblock
/// before it (or the start of the first one there is): the start of the one after it, as
/// the step mapping has it.
fn after_gone_block(target: &Node, pos: usize) -> usize {
    let at_end = target
        .resolve(Pos(pos))
        .is_ok_and(|at| at.parent_offset() == at.parent().content_size());
    if !at_end {
        return pos;
    }
    Selection::near(target, Pos(pos + 1), 1).head().0
}
