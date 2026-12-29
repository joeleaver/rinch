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
//! There is deliberately no engine type in this module but in `held` and `touches`, which
//! ask where the live selection's characters are and where the update did anything. The
//! convergence-critical path only ever needs "give me the converged document as a `Node`",
//! which is why swapping the CRDT engine (#190) left it untouched.
//!
//! A surgical, cursor-preserving translation (a remote change described as
//! insert/delete/mark ops, so a caret could be re-anchored instead of re-derived) used
//! to sit alongside this and was **dropped with automerge**: it consumed
//! `automerge::Patch`, was documented as not convergence-critical, and never fed the
//! session. It can be rebuilt on yrs observer deltas (`TextRef::observe` → `TextEvent`)
//! if a future refinement wants it.

use rinch_editor_core::tables::is_cell;
use rinch_editor_core::{
    EditorState, Fragment, Node, Pos, Selection, SetNodeAttrStep, Slice, Transaction,
};

use crate::error::Result;

/// Transaction meta key marking a transaction as a remote (collab) application, so the
/// history plugin and any origin-sensitive logic can tell it apart from local typing.
pub const ORIGIN_REMOTE: &str = "collabOriginRemote";

mod atoms;
mod block_diff;
mod carry;
mod held;
mod middle;
mod range;
mod touches;

pub(crate) use atoms::{
    AtomIds, InlineIds, atom_nodes, block_atoms, holds_atoms, inline_atom_nodes, inline_atoms,
};
use block_diff::{block_diff_with, replace_changed_blocks};
pub use carry::RemoteCarry;
use carry::{carried_position, text_tells};
pub(crate) use held::HeldEnds;
use middle::{AtomMatch, AttrChange, Edit, changed_middle};
pub(crate) use range::Applied;
use range::Change;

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
/// `applied` is the CRDT the update was applied to and the selection held in it before, for
/// a caller that has one. Asking where a held caret is costs a search of the document, so
/// that is done only where the text alone cannot tell ([`text_tells`]).
///
/// Where the selection goes: a **caret** where the held one is now ([`HeldEnds::caret`]),
/// else where the text rule puts it ([`carried_position`]), else to the text nearest to
/// where the step mapping leaves it. A **range** stays one only while the CRDT proves that
/// the update did nothing in it ([`Change::range`]); otherwise it becomes the caret at
/// its head. That can be all there is to the transaction: a peer that deleted a word and
/// wrote it again changed nothing by value.
pub(crate) fn build_remote_transaction_with(
    state: &EditorState,
    target: &Node,
    ids: Option<&AtomIds>,
    applied: Option<Applied>,
) -> Result<Option<Transaction>> {
    let old = &state.doc;
    let ids = ids.filter(|ids| ids.fits(old, target));
    let change = Change {
        old,
        target,
        ids,
        applied,
    };
    let Some(diff) = block_diff_with(old, target, ids) else {
        return Ok(change.where_nothing_moves(&state.selection).map(|now| {
            let mut tr = state.tr();
            tr.set_selection(now);
            remote(tr)
        }));
    };
    let (prefix, suffix) = (diff.prefix, diff.suffix);
    let edits = ids.and_then(|ids| changed_middle(old, target, &diff, AtomMatch::Ids(ids)));

    // Only atoms' attributes changed: say so, attribute by attribute, and leave
    // the selection where it is (no position moves) unless it holds one.
    if let Some(edits) = &edits
        && edits.iter().all(|e| matches!(e, Edit::Attrs(_)))
    {
        let mut tr = state.tr();
        for edit in edits {
            if let Edit::Attrs(changes) = edit {
                set_attrs(&mut tr, changes)?;
            }
        }
        if let Some(now) = change.where_nothing_moves(&state.selection) {
            tr.set_selection(now);
        }
        return Ok(Some(remote(tr)));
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
        applied,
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
    let is_text = matches!(selection, Selection::Text(_));
    let range = (is_text && anchor != head)
        .then(|| {
            let mapping = tr.mapping();
            change.range(anchor, head, |pos| match carried.is_inside(pos) {
                true => carried.by_text(pos).filter(|_| carried.text_tells(pos)),
                false => Some(mapping.map(pos, 1)),
            })
        })
        .flatten();
    // A node or a cell selection has no characters to be found by.
    let caret = is_text.then(|| carried.caret(head)).flatten();
    let now = match (range, caret) {
        (Some((anchor, head)), _) => Selection::text(Pos(anchor), Pos(head)),
        (None, Some(at)) => change.near(Pos(at)),
        // Otherwise a safe spot from where the mapping left the head. A caret stays one
        // while there is text: a rule selected in its stead would be replaced by what is
        // typed next.
        (None, None) => change.near(tr.selection().head()),
    };
    tr.set_selection(now);
    Ok(Some(remote(tr)))
}

/// Mark `tr` as a remote change, which no undo takes back.
fn remote(mut tr: Transaction) -> Transaction {
    tr.set_add_to_history(false);
    tr.set_meta(ORIGIN_REMOTE, true);
    tr
}

/// Carries a position of `old` over to `target`.
struct Carried<'a> {
    old: &'a Node,
    target: &'a Node,
    diff: &'a block_diff::BlockDiff,
    /// One top-level block changed, into one.
    one_for_one: bool,
    applied: Option<Applied<'a>>,
}

impl Carried<'_> {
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
        let held = || {
            let applied = self.applied?;
            let docs = (self.old, self.target);
            applied.held?.caret(head, applied.cdoc, docs)
        };
        (!self.text_tells(head))
            .then(held)
            .flatten()
            .or_else(|| self.by_text(head))
    }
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
