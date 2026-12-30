//! The block-level difference between the old document and the converged one,
//! and the replace that applies it.

use rinch_editor_core::{EditorState, Fragment, Node, Slice, Transaction};

use super::atoms::{AtomIds, block_atoms, inline_atoms};
use crate::error::Result;

/// The block-level difference between an old document and the converged one:
/// the top-level blocks the two share at their start and end, and the old
/// document's positions around the changed middle.
pub(super) struct BlockDiff {
    pub(super) prefix: usize,
    pub(super) suffix: usize,
    /// Position before the first changed block of the old document.
    pub(super) start: usize,
    /// Position after its last changed block.
    pub(super) end: usize,
}

/// `None` when `old` and `target` are the same document.
pub(super) fn block_diff(old: &Node, target: &Node) -> Option<BlockDiff> {
    block_diff_with(old, target, None)
}

/// [`block_diff`], where with `ids` a top-level block holding a leaf block atom that
/// is another CRDT block on the two sides is changed even when equal by value
/// ([`AtomIds`]): `None` only when the documents are equal **and** every atom is
/// the same block.
pub(super) fn block_diff_with(
    old: &Node,
    target: &Node,
    ids: Option<&AtomIds>,
) -> Option<BlockDiff> {
    let on = old.child_count();
    let nn = target.child_count();

    // Common leading/trailing blocks by structural equality (different trees, so no
    // Rc fast-path here).
    let mut prefix = 0;
    while prefix < on && prefix < nn && old.child(prefix) == target.child(prefix) {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < on - prefix
        && suffix < nn - prefix
        && old.child(on - 1 - suffix) == target.child(nn - 1 - suffix)
    {
        suffix += 1;
    }
    if let Some(ids) = ids
        && ids.old != ids.new
    {
        // The equal blocks at either end hold the same number of atoms on both
        // sides; stop each run at the first block whose atoms are other blocks.
        let mut k = 0;
        for i in 0..prefix {
            let c = block_atoms(old.child(i));
            if ids.old[k..k + c] != ids.new[k..k + c] {
                prefix = i;
                break;
            }
            k += c;
        }
        let (ol, nl) = (ids.old.len(), ids.new.len());
        let mut k = 0;
        for s in 0..suffix {
            let c = block_atoms(old.child(on - 1 - s));
            if ids.old[ol - k - c..ol - k] != ids.new[nl - k - c..nl - k] {
                suffix = s;
                break;
            }
            k += c;
        }
    }
    if let Some(inline) = ids.and_then(|ids| ids.inline_fitting(old, target))
        && inline.old != inline.new
    {
        // The same for inline atoms, where both sides are known to differ.
        let differ = |a: &Option<String>, b: &Option<String>| a.is_some() && b.is_some() && a != b;
        let mut k = 0;
        for i in 0..prefix {
            let c = inline_atoms(old.child(i));
            if (k..k + c).any(|j| differ(&inline.old[j], &inline.new[j])) {
                prefix = i;
                break;
            }
            k += c;
        }
        let (ol, nl) = (inline.old.len(), inline.new.len());
        let mut k = 0;
        for s in 0..suffix {
            let c = inline_atoms(old.child(on - 1 - s));
            if (0..c).any(|j| differ(&inline.old[ol - k - c + j], &inline.new[nl - k - c + j])) {
                suffix = s;
                break;
            }
            k += c;
        }
    }
    if prefix == on && nn == on {
        return None; // identical
    }

    // Model position before the first changed block, and after the last changed block.
    let start: usize = (0..prefix).map(|j| old.child(j).node_size()).sum();
    let end: usize = (0..on - suffix).map(|j| old.child(j).node_size()).sum();
    Some(BlockDiff {
        prefix,
        suffix,
        start,
        end,
    })
}

/// The transaction that replaces the changed middle of `state`'s document with
/// `target`'s, selection untouched (mapped).
pub(super) fn replace_changed_blocks(
    state: &EditorState,
    target: &Node,
    diff: &BlockDiff,
) -> Result<Transaction> {
    let nn = target.child_count();
    // The replacement blocks (the changed middle of the new doc).
    let mid: Vec<Node> = (diff.prefix..nn - diff.suffix)
        .map(|j| target.child(j).clone())
        .collect();
    let slice = Slice::new(Fragment::from_children(mid), 0, 0);
    let mut tr = state.tr();
    tr.replace_from_peer(diff.start, diff.end, slice)?;
    Ok(tr)
}
