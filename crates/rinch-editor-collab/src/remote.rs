//! Remote → model: turn a converged CRDT change back into editor steps.
//!
//! When a peer's change arrives, yrs merges it (convergence is *its* job). This module
//! closes the loop back to the model: [`build_remote_transaction`] rebuilds the model
//! from the converged CRDT ([`CollabDoc::to_doc`](crate::CollabDoc::to_doc), or, in a
//! session, a read of only what the update changed: `CollabDoc::read_changed`, #1241)
//! and emits a minimal **block-level** `ReplaceStep` (common-prefix/suffix on blocks,
//! so untouched blocks keep their identity). Because the model is rebuilt from the *same* CRDT both
//! peers converge to, `model ≡ project(model)` is restored exactly — no position-math
//! risk. Every remote change is therefore a block replace and never a text splice, which
//! is what makes a block changing *kind* — a paragraph becoming a `horizontal_rule`, or
//! back — nothing special here; only the caret carry below has to notice.
//!
//! There is deliberately no engine type in this module but in `held`, which looks the live
//! selection's characters up. The convergence-critical path only
//! ever needs "give me the converged document as a `Node`", which is why swapping the
//! CRDT engine (#190) left it untouched.
//!
//! A surgical, cursor-preserving translation (a remote change described as
//! insert/delete/mark ops, so a caret could be re-anchored instead of re-derived) used
//! to sit alongside this and was **dropped with automerge**: it consumed
//! `automerge::Patch`, was documented as not convergence-critical, and never fed the
//! session. It can be rebuilt on yrs observer deltas (`TextRef::observe` → `TextEvent`)
//! if a future refinement wants it.

use std::ops::Range;

use rinch_editor_core::tables::is_cell;
use rinch_editor_core::{
    EditorState, Fragment, Mapping, Node, Pos, Selection, SetNodeAttrStep, Slice, Transaction,
};

use crate::error::Result;
use crate::projection::CollabDoc;

/// Transaction meta key marking a transaction as a remote (collab) application, so the
/// history plugin and any origin-sensitive logic can tell it apart from local typing.
pub const ORIGIN_REMOTE: &str = "collabOriginRemote";

mod atoms;
mod block_diff;
mod carry;
mod held;
mod middle;

pub(crate) use atoms::{
    AtomIds, InlineIds, atom_nodes, block_atoms, holds_atoms, inline_atom_nodes, inline_atoms,
};
use block_diff::{block_diff_with, replace_changed_blocks};
pub use carry::RemoteCarry;
use carry::{carried_position, text_tells};
pub(crate) use held::HeldEnds;
use held::{End, Found, Side};
use middle::{AtomMatch, AttrChange, Edit, changed_middle};

#[cfg(test)]
mod tests;

/// Build the transaction that brings `state`'s model up to the converged CRDT
/// document `target`, as a minimal block-level replace. Returns `None` if nothing
/// changed. The transaction is tagged remote + non-undoable.
pub fn build_remote_transaction(state: &EditorState, target: &Node) -> Result<Option<Transaction>> {
    build_remote_transaction_with(state, target, None, None)
}

/// [`build_remote_transaction`], told the CRDT block of every leaf block atom on
/// both sides ([`AtomIds`]). Then:
///
/// * an atom that is **another CRDT block** than the one at its place is a change
///   even when the two are equal by value (two equal embeds a peer swapped), and is
///   replaced, so a node view drawn for the old one is remounted — never handed
///   the other node (decision (d) of the node views);
/// * an atom that is the **same block** with other attributes gets
///   `SetNodeAttrStep`s, so it keeps its identity in the model and a view stays
///   mounted — beside other changes in the same update too (a reconnect's batch);
/// * every other changed block is replaced on its own.
///
/// Without `ids` it is the one block-level replace of the changed middle.
///
/// `held` is the selection held in the CRDT before the update, for a caller that has one,
/// and the CRDT to ask. Asking costs a search of the document, so a caret asks only where
/// the text alone cannot tell ([`text_tells`]).
///
/// Where the selection goes: a **caret** where `held` says, else where the text rule does
/// ([`carried_position`]), else to the text nearest to where the step mapping leaves it. A
/// **range** stays one only while both its ends are known ([`Carried::range`]); otherwise
/// it becomes the caret at its head.
pub(crate) fn build_remote_transaction_with(
    state: &EditorState,
    target: &Node,
    ids: Option<&AtomIds>,
    held: Option<(&HeldEnds, &CollabDoc)>,
) -> Result<Option<Transaction>> {
    let old = &state.doc;
    let ids = ids.filter(|ids| ids.fits(old, target));
    let Some(diff) = block_diff_with(old, target, ids) else {
        return Ok(None);
    };
    let (prefix, suffix) = (diff.prefix, diff.suffix);
    let edits = ids.and_then(|ids| changed_middle(old, target, &diff, AtomMatch::Ids(ids)));

    // Only atoms' attributes changed: say so, attribute by attribute, and leave
    // the selection where it is — no position moves.
    if let Some(edits) = &edits
        && edits.iter().all(|e| matches!(e, Edit::Attrs(_)))
    {
        let mut tr = state.tr();
        for edit in edits {
            if let Edit::Attrs(changes) = edit {
                set_attrs(&mut tr, changes)?;
            }
        }
        tr.set_add_to_history(false);
        tr.set_meta(ORIGIN_REMOTE, true);
        return Ok(Some(tr));
    }

    // Where the selection's ends belong afterwards, worked out against the old
    // document before it is replaced (see `carried_position`). The result of the
    // edits below is the same document, position for position, as one replace of
    // the changed middle, so the same answer holds for either.
    let carried = Carried {
        one_for_one: old.child_count() - prefix - suffix == 1
            && target.child_count() - prefix - suffix == 1,
        old,
        target,
        diff: &diff,
        held,
    };
    let selection = &state.selection;
    let (anchor, head) = (selection.anchor().0, selection.head().0);

    let mut tr = match edits {
        Some(edits) => {
            // Back to front, so every edit's old position is still its position.
            let mut tr = state.tr();
            for edit in edits.iter().rev() {
                match edit {
                    Edit::Replace { from, to, node } => {
                        tr.replace(
                            *from,
                            *to,
                            Slice::new(Fragment::from_node(node.clone()), 0, 0),
                        )?;
                    }
                    Edit::Attrs(changes) => set_attrs(&mut tr, changes)?,
                }
            }
            tr
        }
        None => replace_changed_blocks(state, target, &diff)?,
    };
    let new_doc = tr.doc().clone();
    // Worked out for a caret at the head when a range is not one afterwards.
    let is_text = matches!(selection, Selection::Text(_));
    let range = match is_text {
        true if anchor != head => carried.range(anchor, head, tr.mapping()),
        // A node or a cell selection has no characters to be held by.
        false => carried.by_text(anchor).zip(carried.by_text(head)),
        true => None,
    };
    let caret = match is_text {
        true => carried.caret(head),
        false => None,
    };
    tr.set_selection(match (range, caret) {
        (Some((anchor, head)), _) if anchor != head => Selection::text(Pos(anchor), Pos(head)),
        (Some((_, at)), _) | (None, Some(at)) => Selection::near(&new_doc, Pos(at), 1),
        // Otherwise re-anchor to a safe spot from where the mapping left the head
        // (`near` guarantees a valid position even if the old block is gone). A caret
        // stays one while there is text: a rule selected in its stead would be replaced by
        // what is typed next.
        (None, None) => {
            let head = tr.selection().head();
            is_text
                .then(|| Selection::near_text(&new_doc, head, 1))
                .flatten()
                .unwrap_or_else(|| Selection::near(&new_doc, head, 1))
        }
    });
    tr.set_add_to_history(false);
    tr.set_meta(ORIGIN_REMOTE, true);
    Ok(Some(tr))
}

/// Carries the ends of a selection of `old` over to `target`.
struct Carried<'a> {
    old: &'a Node,
    target: &'a Node,
    diff: &'a block_diff::BlockDiff,
    /// One top-level block changed, into one.
    one_for_one: bool,
    held: Option<(&'a HeldEnds, &'a CollabDoc)>,
}

impl Carried<'_> {
    /// Where the CRDT has an end that was at `pos` ([`HeldEnds::now`]).
    fn held(&self, end: End, side: Side, pos: usize) -> Option<Found> {
        let (held, cdoc) = self.held?;
        held.now(end, side, pos, cdoc, (self.old, self.target))
    }

    fn is_inside(&self, pos: usize) -> bool {
        pos > self.diff.start && pos < self.diff.end
    }

    /// The text rule alone: the changed blocks paired by index.
    fn by_text(&self, pos: usize) -> Option<usize> {
        let d = self.diff;
        carried_position(self.old, self.target, d.prefix, d.suffix, d.start, pos)
    }

    /// Whether [`Self::by_text`] is no guess for `pos`.
    fn text_tells(&self, pos: usize) -> bool {
        let block = self.diff.prefix;
        self.one_for_one
            && text_tells(
                self.old.child(block),
                self.target.child(block),
                pos - self.diff.start - 1,
            )
    }

    /// Where a caret at `head` goes; `None` where the step mapping decides.
    fn caret(&self, head: usize) -> Option<usize> {
        if !self.is_inside(head) {
            return None;
        }
        if !self.text_tells(head)
            && let Some(Found::Beside(at) | Found::InBlock(at)) =
                self.held(End::Head, Side::Before, head)
        {
            return Some(at);
        }
        self.by_text(head)
    }

    /// Where a range goes, both ends together: each beside a character it was beside (or
    /// outside the change, where the step mapping is exact), in the same order, and in the
    /// same table cell or both in none, with nothing added between them ([`adds`]) unless
    /// one paragraph is all that changed. `None` otherwise: it is a caret then, for what is
    /// typed next would delete what was never selected.
    fn range(&self, anchor: usize, head: usize, mapping: &Mapping) -> Option<(usize, usize)> {
        let end = |end: End, pos: usize, other: usize| {
            if !self.is_inside(pos) {
                return Some(mapping.map(pos, 1));
            }
            let side = if pos > other {
                Side::Before
            } else {
                Side::After
            };
            match self.held(end, side, pos) {
                Some(Found::Beside(at)) => Some(at),
                Some(Found::InBlock(_)) => None,
                None => self.by_text(pos).filter(|_| self.text_tells(pos)),
            }
        };
        let now = (
            end(End::Anchor, anchor, head)?,
            end(End::Head, head, anchor)?,
        );
        let in_order = (now.0 < now.1) == (anchor < head) && now.0 != now.1;
        if !in_order || cell_of(self.target, now.0) != cell_of(self.target, now.1) {
            return None;
        }
        // In one paragraph, what a peer types between the ends is part of what they hold.
        let one_paragraph = self.one_for_one
            && self.old.child(self.diff.prefix).is_textblock()
            && self.target.child(self.diff.prefix).is_textblock();
        let was = anchor.min(head)..anchor.max(head);
        let is = now.0.min(now.1)..now.0.max(now.1);
        (one_paragraph || !adds(self.old, was, self.target, is)).then_some(now)
    }
}

/// Whether the range `is` of `target` holds more than the range `was` of `old`: a block or
/// text a peer typed or moved there. A split and a join add nothing, nor does a delete.
fn adds(old: &Node, was: Range<usize>, target: &Node, is: Range<usize>) -> bool {
    // The text of a range, an atom as one placeholder, and how many blocks without text.
    let content = |doc: &Node, range: Range<usize>| {
        let (mut text, mut leaves) = (Vec::new(), 0);
        doc.nodes_between(range.start, range.end, &mut |node, pos, _| {
            match node.text() {
                Some(held) => {
                    let from = range.start.saturating_sub(pos);
                    let len = range.end - pos - from;
                    text.extend(held.chars().skip(from).take(len));
                }
                None if node.is_leaf() && node.is_block() => leaves += 1,
                None if node.is_leaf() => text.push('\u{FFFC}'),
                None => {}
            }
            true
        });
        (text, leaves)
    };
    let ((had, leaves_before), (has, leaves)) = (content(old, was), content(target, is));
    // What is left of `had` is in it in the same order.
    let mut had = had.iter();
    leaves > leaves_before || !has.iter().all(|c| had.any(|held| held == c))
}

/// Where the innermost table cell around `pos` starts, if `pos` is in one.
fn cell_of(doc: &Node, pos: usize) -> Option<usize> {
    let at = doc.resolve(Pos(pos)).ok()?;
    (1..=at.depth())
        .rev()
        .find(|depth| is_cell(at.node(*depth)))
        .map(|depth| at.start(depth))
}

/// One `SetNodeAttrStep` per change.
fn set_attrs(tr: &mut Transaction, changes: &[AttrChange]) -> Result<()> {
    for (pos, attr, value) in changes {
        tr.step(Box::new(SetNodeAttrStep {
            pos: *pos,
            attr: attr.clone(),
            value: value.clone(),
        }))
        .map_err(|e| crate::error::CollabError::Schema(e.to_string()))?;
    }
    Ok(())
}
