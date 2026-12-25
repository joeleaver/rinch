//! The live selection, held to its characters while an update is applied.

use yrs::updates::encoder::Encode;
use yrs::{Array, Assoc, IndexedSequence, Out, Text, Transact};

use rinch_editor_core::{EditorState, Node, Pos, Selection};

use crate::projection::{CollabDoc, block_text, node_content, node_type};

/// The two ends of a text selection as sticky indexes, taken before a peer's update is
/// applied and resolved after it, if they are needed.
///
/// A remote change reaches the model as one replace of every block it changed, and the
/// text alone says where the caret belongs only while each old block has the new one at
/// its index. An update that edits the caret's paragraph **and** adds, removes or splits
/// another block (a peer that typed and pressed Enter between two exchanges) breaks that,
/// and the caret went to the end of all that changed: what was typed next landed in the
/// peer's new paragraph. The CRDT knows which character is which, so it is asked instead.
///
/// Holding is paid for by every update, so it reads the caret's own block and no other. In
/// a table, whose cells are only found by reading it, nothing is held.
pub(crate) struct HeldEnds {
    anchor: Vec<u8>,
    head: Vec<u8>,
}

impl HeldEnds {
    /// Hold `state`'s selection. `None` unless it is a text selection with both ends in
    /// text the CRDT holds. The caller answers for `state`'s document being the CRDT's read.
    pub(crate) fn hold(cdoc: &CollabDoc, state: &EditorState) -> Option<HeldEnds> {
        let Selection::Text(_) = &state.selection else {
            return None;
        };
        let (anchor, head) = (state.selection.anchor(), state.selection.head());
        // A caret stays behind the character just typed; a range keeps to the characters
        // inside it, so that what a peer types at its edges stays out.
        let of = |end: Pos, other: Pos| match end < other {
            true => Assoc::After,
            false => Assoc::Before,
        };
        Some(HeldEnds {
            anchor: hold_at(cdoc, &state.doc, anchor, of(anchor, head))?,
            head: hold_at(cdoc, &state.doc, head, of(head, anchor))?,
        })
    }

    /// Where the ends (anchor, head) are in `target`, the document `cdoc` reads as now.
    /// `None` when the block of either is gone: then the text decides
    /// (`carry::carried_position`).
    pub(crate) fn now(&self, cdoc: &CollabDoc, target: &Node) -> Option<(usize, usize)> {
        let anchor = cdoc.resolve_sticky(target, &self.anchor)?;
        let head = cdoc.resolve_sticky(target, &self.head)?;
        Some((anchor.0, head.0))
    }
}

/// [`CollabDoc::sticky_index_with`]'s index of `pos`, without reading what is not on the
/// way to it: `None` where that would take more (a table, a container with children the
/// model does not show, a text the model reads as something else).
fn hold_at(cdoc: &CollabDoc, doc: &Node, pos: Pos, assoc: Assoc) -> Option<Vec<u8>> {
    let at = doc.resolve(pos).ok()?;
    let block = at.parent();
    if !block.is_textblock() {
        return None;
    }
    let txn = cdoc.doc.transact();
    let mut children = cdoc.content.clone();
    for depth in 0..at.depth() {
        if children.len(&txn) as usize != at.node(depth).child_count() {
            return None;
        }
        let Out::YMap(map) = children.get(&txn, at.index(depth) as u32)? else {
            return None;
        };
        if node_type(&txn, &map)? != at.node(depth + 1).type_name() {
            return None;
        }
        if depth + 1 < at.depth() {
            children = node_content(&txn, &map)?;
            continue;
        }
        let text = block_text(&txn, &map)?;
        // The model's units up to the position, and in all: an inline atom is one of each.
        let (mut before, mut all, mut chars) = (0u32, 0u32, 0usize);
        let mut count = |units: u32| {
            if chars < at.parent_offset() {
                before += units;
            }
            all += units;
            chars += 1;
        };
        for i in 0..block.child_count() {
            match block.child(i).text() {
                Some(run) => run.chars().for_each(|c| count(c.len_utf16() as u32)),
                None => count(1),
            }
        }
        if text.len(&txn) != all {
            return None;
        }
        // At the end of a text there is no character after the position to hold.
        let assoc = if before == all { Assoc::Before } else { assoc };
        return Some(text.sticky_index(&txn, before, assoc)?.encode_v1());
    }
    None
}
