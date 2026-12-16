//! Carrying an atom's identity through a move.

use std::collections::HashSet;

use yrs::{ArrayRef, Map, Out, ReadTxn, TextRef, TransactionMut};

use rinch_editor_core::{Attrs, Node};

use super::overlay::{Overlay, TEXT_SCANS, merged, with_overlay};
use super::scan::scan_text;
use super::write::write_value;
use crate::projection::RESERVED_PREFIX;

#[cfg(doc)]
use super::{ATOM_FOR, ATOM_ID, write::write_own_value};
#[cfg(doc)]
use crate::projection::ATOM_TYPE;

/// One atom found under a node: where it is and what it reads as.
pub(crate) struct FoundAtom {
    text: TextRef,
    u16: u32,
    identity: String,
    /// Its value as written, without [`ATOM_ID`] and [`ATOM_FOR`].
    value: Attrs,
    /// Its merged value: what the model holds.
    pub merged: Attrs,
}

/// Every inline atom in the nodes at raw indices `range` of `list`, in document order,
/// descending through containers but **not into tables** (a table's cells are keyed by
/// row and column, so the CRDT's order is not the model's; an atom moved into or out of
/// a table is not carried, see [`carry_over`]).
///
/// Best effort, never an error: it runs on both sides of a local change's write (the
/// write's own pre-pass is what refuses a corrupt document). `None` for a text it
/// cannot read, which makes [`carry_over`] carry nothing.
pub(crate) fn find_atoms<T: ReadTxn>(
    txn: &T,
    list: &ArrayRef,
    range: std::ops::Range<u32>,
) -> Option<Vec<FoundAtom>> {
    use yrs::Array;
    with_overlay(txn, |overlay| {
        let mut out = Vec::new();
        // By index: iterating the list would visit every block of the document.
        for i in range {
            TEXT_SCANS.with(|c| c.set(c.get() + 1));
            walk(txn, list.get(txn, i)?, overlay, &mut out)?;
        }
        Some(out)
    })
}

fn walk<T: ReadTxn>(
    txn: &T,
    value: Out,
    overlay: &Overlay,
    out: &mut Vec<FoundAtom>,
) -> Option<()> {
    use yrs::Array;
    match value {
        Out::YText(text) => {
            let scanned = scan_text(txn, &text).ok()?;
            for a in scanned.atoms.iter().filter(|a| a.placeholder) {
                let identity = a.identity(txn, &text)?;
                let merged = merged(&a.value, overlay.get(&identity)).ok()?;
                out.push(FoundAtom {
                    text: text.clone(),
                    u16: a.u16,
                    identity,
                    value: a.value.clone(),
                    merged,
                });
            }
        }
        Out::YMap(map) => {
            if crate::table::is_table_map(txn, &map) {
                return Some(());
            }
            // A node map: its `text` or its `content` (the other keys hold no atom).
            for key in ["text", "content"] {
                if let Some(v) = map.get(txn, key) {
                    walk(txn, v, overlay, out)?;
                }
            }
        }
        Out::YArray(array) => {
            for v in array.iter(txn) {
                walk(txn, v, overlay, out)?;
            }
        }
        _ => {}
    }
    Some(())
}

/// One inline atom of the model: the node (for its identity, `Node::same_ref`) and
/// its projected value (its attrs and [`ATOM_TYPE`]).
pub(crate) struct ModelAtom {
    pub node: Node,
    pub value: Attrs,
}

/// After a local change: an atom the change **moved** keeps its identity. The model
/// says which: the editor keeps the `Rc` of every node an edit does not rebuild, so an
/// atom of `after` that is `same_ref` to one of `before` is that atom, wherever it
/// now is (Enter or Backspace before it, a drag). When the projection wrote it as a
/// new char (yrs has no move), the new char takes the old char's identity, so a peer's
/// concurrent change of its attrs reaches it where it now is.
///
/// `before` / `after` are the CRDT's atoms in the change's span (from [`find_atoms`]),
/// `model_before` / `model_after` the model's in the same blocks, in the same order.
/// The two are paired by position and must agree value for value; when they do not
/// (an atom in a table, a CRDT the model is not in step with), nothing is carried: an
/// identity left behind is a peer's concurrent change lost, an identity carried to the
/// wrong atom would be that change shown on another picture.
///
/// Only an atom that is `same_ref` to exactly one atom of `before`, whose char this
/// change removed, and that is the only one of `after` `same_ref` to it, is carried
/// (an atom copied within the editor and pasted keeps its `Rc` twice: the copy that is
/// new gets an identity of its own). An atom with no attrs of its own (a `hard_break`)
/// has nothing a peer could change, so it carries nothing: its value is its type and
/// [`ATOM_FOR`], its own new char ([`write_own_value`], #1851), with no [`ATOM_ID`].
///
/// The new char's value is the moved atom's value **as written** under its identity
/// (and [`ATOM_FOR`] the new char): the entries of that identity lay its changes over
/// it, and a copy of the value that leaks onto a char a peer inserts beside it at once
/// carries neither the changes nor, being written for another char, the identity.
pub(crate) fn carry_over(
    txn: &mut TransactionMut,
    before: &[FoundAtom],
    after: &[FoundAtom],
    model_before: &[ModelAtom],
    model_after: &[ModelAtom],
) {
    let agrees = |crdt: &[FoundAtom], model: &[ModelAtom]| {
        crdt.len() == model.len() && crdt.iter().zip(model).all(|(c, m)| c.merged == m.value)
    };
    if !agrees(before, model_before) || !agrees(after, model_after) {
        return;
    }
    let before_ids: HashSet<&str> = before.iter().map(|a| a.identity.as_str()).collect();
    let after_ids: HashSet<&str> = after.iter().map(|a| a.identity.as_str()).collect();
    let has_attrs = |a: &FoundAtom| {
        a.merged
            .iter()
            .any(|(k, _)| !k.starts_with(RESERVED_PREFIX))
    };
    let mut writes = Vec::new();
    for (a, m) in after.iter().zip(model_after) {
        if before_ids.contains(a.identity.as_str()) {
            continue; // a char the change kept
        }
        if model_after
            .iter()
            .filter(|o| o.node.same_ref(&m.node))
            .count()
            != 1
        {
            continue;
        }
        let mut sources = before
            .iter()
            .zip(model_before)
            .filter(|(_, o)| o.node.same_ref(&m.node));
        let (Some((gone, _)), None) = (sources.next(), sources.next()) else {
            continue;
        };
        if after_ids.contains(gone.identity.as_str()) || !has_attrs(gone) {
            continue;
        }
        writes.push((
            a.text.clone(),
            a.u16,
            gone.value.clone(),
            gone.identity.clone(),
        ));
    }
    for (text, u16, value, identity) in writes {
        write_value(txn, &text, u16, &value, Some(&identity));
    }
}
