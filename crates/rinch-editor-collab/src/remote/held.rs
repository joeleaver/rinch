//! The live selection, held to its characters while an update is applied.

use std::ops::Range;

use yrs::{Array, ArrayRef, Assoc, ID, IndexedSequence, Out, StateVector, Text, Transact};

use rinch_editor_core::{EditorState, Node, Pos, Selection};

use super::carry::flat_units;
use super::moved::moved_to;
use crate::projection::{CollabDoc, block_text, node_content, node_type};
use crate::sticky::anchor_bytes;

/// How much of the text on each side of an end is kept, to find it again by.
pub(super) const CONTEXT: usize = 16;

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
/// place it was moved *from*. When an end's character is gone, the text deleted with it is
/// looked for among what the update inserted ([`moved_to`]).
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

pub(super) struct HeldEnd {
    /// An anchor at the position that outlives its block ([`anchor_bytes`]).
    anchor: Vec<u8>,
    /// Whether the end keeps to the character before it (or to the one after it).
    pub(super) after_its_char: bool,
    /// That character; `None` in an empty text.
    char: Option<ID>,
    /// The text on either side.
    pub(super) before: Vec<char>,
    pub(super) after: Vec<char>,
    /// Which way the selection's other end is: `-1` before it, `1` after it (or, for a
    /// caret, nowhere).
    towards: i32,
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
        let hold = |end: Pos, other: Pos| {
            let mut held = hold_at(cdoc, &state.doc, end, end >= other)?;
            held.towards = if end > other { -1 } else { 1 };
            Some(held)
        };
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
        let (at, stood) = cdoc.locate_with_place(target, &held.anchor)?;
        let pos = at.pos.0;
        // Where its block is gone from, the text beside that place.
        let near = match stood {
            Some(place) => Found::Near(text_near(target, place, held.towards)?),
            None => Found::Near(pos),
        };
        let Some(char) = held.char else {
            return Some(match stood {
                Some(_) => near,
                None => Found::Character(pos),
            });
        };
        let beside = if held.after_its_char {
            pos.checked_sub(1)
        } else {
            Some(pos)
        };
        if stood.is_none() && beside.and_then(|p| cdoc.char_id(target, Pos(p))) == Some(char) {
            return Some(Found::Character(pos));
        }
        let source = stood.is_none().then_some(pos);
        let moved = moved_to(held, &self.seen, cdoc, target, changed, source, pos);
        Some(moved.map_or(near, Found::Character))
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
            towards: 1,
        });
    }
    None
}

/// Where an end goes whose block a peer deleted: into the text right after the place
/// that block `stood` at, as the step mapping has it, or right before it. With neither (a
/// rule or an embed on both sides) the nearest text `towards` the selection's other end,
/// so that a range never takes in a block it did not hold. `None` in a document without
/// text.
fn text_near(target: &Node, stood: usize, towards: i32) -> Option<usize> {
    let mut blocks = Vec::new();
    innermost_blocks(target, 0, &mut blocks);
    let after = blocks.partition_point(|block| block.content.start < stood);
    if let Some(block) = blocks.get(after).filter(|block| block.is_text) {
        return Some(block.content.start);
    }
    if let Some(block) = blocks[..after].last().filter(|block| block.is_text) {
        return Some(block.content.end);
    }
    Some(Selection::near_text(target, Pos(stood), towards)?.head().0)
}

/// A block with no blocks in it: a textblock, or a leaf such as a rule.
struct Innermost {
    content: Range<usize>,
    is_text: bool,
}

/// The blocks of `node`, whose content begins at `start`, that have none in them.
fn innermost_blocks(node: &Node, start: usize, out: &mut Vec<Innermost>) {
    let mut at = start;
    for i in 0..node.child_count() {
        let child = node.child(i);
        let is_text = child.is_textblock();
        if is_text || child.child_count() == 0 {
            // A leaf has no content: its place stands for it.
            let content = match child.is_leaf() {
                true => at..at,
                false => at + 1..at + 1 + child.content_size(),
            };
            out.push(Innermost { content, is_text });
        } else {
            innermost_blocks(child, at + 1, out);
        }
        at += child.node_size();
    }
}
