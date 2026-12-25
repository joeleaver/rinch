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
//! There is deliberately no engine type in this module. The convergence-critical path only
//! ever needs "give me the converged document as a `Node`", which is why swapping the
//! CRDT engine (#190) left it untouched.
//!
//! A surgical, cursor-preserving translation (a remote change described as
//! insert/delete/mark ops, so a caret could be re-anchored instead of re-derived) used
//! to sit alongside this and was **dropped with automerge**: it consumed
//! `automerge::Patch`, was documented as not convergence-critical, and never fed the
//! session. It can be rebuilt on yrs observer deltas (`TextRef::observe` → `TextEvent`)
//! if a future refinement wants it.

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

pub(crate) use atoms::{
    AtomIds, InlineIds, atom_nodes, block_atoms, holds_atoms, inline_atom_nodes, inline_atoms,
};
use block_diff::{block_diff_with, replace_changed_blocks};
pub use carry::RemoteCarry;
use carry::carried_position;
pub(crate) use held::HeldEnds;
use middle::{AtomMatch, AttrChange, Edit, changed_middle};

#[cfg(test)]
mod tests;

/// Build the transaction that brings `state`'s model up to the converged CRDT
/// document `target`, as a minimal block-level replace. Returns `None` if nothing
/// changed. The transaction is tagged remote + non-undoable.
pub fn build_remote_transaction(state: &EditorState, target: &Node) -> Result<Option<Transaction>> {
    build_remote_transaction_with(state, target, None, &|| None)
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
/// `held` answers where the characters at the selection's two ends (anchor, head) are in
/// `target` ([`HeldEnds`]), for a caller that has the CRDT to ask. It costs a search of the
/// document, so it is asked only where the text alone cannot tell ([`carried_position`]):
/// more than one block changed, or one that is no longer the same shape.
pub(crate) fn build_remote_transaction_with(
    state: &EditorState,
    target: &Node,
    ids: Option<&AtomIds>,
    held: &dyn Fn() -> Option<(usize, usize)>,
) -> Result<Option<Transaction>> {
    let old = &state.doc;
    let ids = ids.filter(|ids| ids.fits(old, target));
    let Some(diff) = block_diff_with(old, target, ids) else {
        return Ok(None);
    };
    let (prefix, suffix, start) = (diff.prefix, diff.suffix, diff.start);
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
    let old_selection = &state.selection;
    let (anchor, head) = (old_selection.anchor().0, old_selection.head().0);
    let inside = |pos: usize| pos > start && pos < diff.end;
    let by_text = |pos| carried_position(old, target, prefix, suffix, start, pos);
    let one_for_one = [old, target].map(|doc| doc.child_count() - prefix - suffix) == [1, 1];
    let mut carried = (by_text(anchor), by_text(head));
    let told =
        |pos: usize, by_text: Option<usize>| !inside(pos) || (one_for_one && by_text.is_some());
    if (!told(anchor, carried.0) || !told(head, carried.1))
        && let Some((anchor, head)) = held()
    {
        carried = (Some(anchor), Some(head));
    }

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
    // An end outside the change is where the step mapping says, exactly.
    if matches!(old_selection, Selection::Text(_)) {
        let mapped = |pos: usize| (!inside(pos)).then(|| tr.mapping().map(pos, 1));
        carried = (
            carried.0.or_else(|| mapped(anchor)),
            carried.1.or_else(|| mapped(head)),
        );
    }
    match carried {
        // Both ends are in textblocks that are still there: put them back where they
        // were in the text.
        (Some(anchor), Some(head)) if anchor == head => {
            tr.set_selection(Selection::near(&new_doc, Pos(head), 1));
        }
        (Some(anchor), Some(head)) => {
            tr.set_selection(Selection::text(Pos(anchor), Pos(head)));
        }
        // Otherwise re-anchor to a safe spot from where the mapping left the head
        // (`near` guarantees a valid text position even if the old block is gone).
        _ => {
            let head = tr.selection().head();
            tr.set_selection(Selection::near(&new_doc, head, 1));
        }
    }
    tr.set_add_to_history(false);
    tr.set_meta(ORIGIN_REMOTE, true);
    Ok(Some(tr))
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
