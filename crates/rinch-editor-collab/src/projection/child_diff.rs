//! Reconciling a child list against its target, and the gap that moves the least text.

use std::collections::BTreeSet;

use yrs::{Array, ArrayRef, TransactionMut};

use rinch_editor_core::Node;

use crate::error::{CollabError, Result};

use super::*;

/// Reconcile a container's `content` array to `target`. Diffs the CRDT's current
/// children against `target` by a common leading and trailing run left untouched
/// (keeping the CRDT identity — and merge behaviour — of every node in it), reconciles
/// the overlapping middle in place, and inserts/deletes the count difference. This is
/// the same block-list diff as [`project_change`](CollabDoc::project_change), one level
/// down; recursion carries it to any depth.
///
/// The runs are taken by model identity when `model` is given and describes this list
/// (see [`Model`]); by *structural* equality otherwise.
pub(crate) fn reconcile_child_list(
    txn: &mut TransactionMut,
    content: &ArrayRef,
    target: &[NodeData],
    model: Model<'_>,
    per_char: &BTreeSet<String>,
) -> Result<()> {
    // The visible children, each with its raw index: a void container ([`is_void`]) is
    // not part of the model's list, so the diff runs over the others and every write
    // addresses the raw index of the child it means.
    let (raw, cur): (Vec<u32>, Vec<NodeData>) = read_children(txn, content)?.into_iter().unzip();
    let cn = cur.len();
    let tn = target.len();

    // The model describes this list only when its children line up with it (they
    // always do: the model is the projection).
    let model = model.filter(|(b, a)| b.child_count() == cn && a.child_count() == tn);
    // A before and after that share no child carry no identity at this level (a load,
    // a re-base, a lone item split at its start); their children may still. They are
    // matched by value, with an editor's atoms compared by `equal_under_proof`: a list
    // item whose only content was replaced by an equal copy is an edit, not "no
    // change" (G3), and Enter at the start of a lone item keeps a peer's typing with
    // its text (F1).
    let runs = model.and_then(|(b, a)| {
        let runs = identity_runs(b, a);
        let related = runs != (0, 0) || shares_a_child(b, a);
        related.then_some(runs)
    });
    let (prefix, suffix) = match runs {
        Some(runs) => runs,
        // By value, but under an editor's proof an atom it does not keep is equal
        // to nothing but itself (`equal_under_proof`).
        None => common_runs(cn, tn, |i, j| {
            cur[i] == target[j]
                && model.is_none_or(|(b, a)| equal_under_proof(b.child(i), a.child(j)))
        }),
    };

    let cur_mid = cn - prefix - suffix;
    let tgt_mid = tn - prefix - suffix;

    write_child_diff(
        txn,
        content,
        RawIndex::Mapped(&raw),
        prefix..prefix + cur_mid,
        &target[prefix..prefix + tgt_mid],
        model,
        per_char,
    )
}

/// Apply a child-list diff to `content`. The diff keeps the visible children before
/// `mid` (`prefix` of them) and replaces the `cur_mid` in it with `targets`: the overlapping
/// changed children are reconciled in place (keeping their identity), then the extra
/// targets are inserted or the extra current children deleted. At most one of the two
/// runs, since the overlap is the shorter of the two changed runs.
///
/// `raw` gives the raw CRDT index of visible child `i` (see [`read_children`]): the
/// diff is computed over what the model sees, and written where it lives. Extra
/// children are inserted right before the visible child that follows them (or at the
/// end of the array), so a void container between two visible children stays where it
/// was relative to the one after it.
///
/// `model`, when given, is the before and after of the node whose list this is, with
/// children lined up with `raw` and with `prefix + targets.len()` and beyond: each
/// reconciled pair is handed its own children's identity ([`Model`]).
pub(crate) fn write_child_diff(
    txn: &mut TransactionMut,
    content: &ArrayRef,
    raw: RawIndex<'_>,
    mid: std::ops::Range<usize>,
    targets: &[NodeData],
    model: Model<'_>,
    per_char: &BTreeSet<String>,
) -> Result<()> {
    let (prefix, cur_mid) = (mid.start, mid.len());
    let tgt_mid = targets.len();
    let common = cur_mid.min(tgt_mid);
    // Where the extra children go (or the gone ones were): after the first `gap`
    // changed children, the rest paired up behind them (`gap_of_least_moved_text`).
    let gap = gap_of_least_moved_text(model, prefix, cur_mid, tgt_mid);
    let (extra_cur, extra_tgt) = (cur_mid - common, tgt_mid - common);
    // Reconcile the paired changed children in place (keeps identity). A replace
    // inside `reconcile_node` removes and re-inserts at the same raw index, so no raw
    // index moves.
    let pair_of = |k: usize| {
        if k < gap {
            (k, k)
        } else {
            (k + extra_cur, k + extra_tgt)
        }
    };
    let at_of = |k: usize| {
        raw.get(prefix + pair_of(k).0)
            .ok_or_else(|| CollabError::schema("write_child_diff: missing child"))
    };
    // The paired children's node maps, found in one pass when that is cheaper. A
    // replace below removes and re-inserts one child at its own index, which leaves
    // every other child's map and index as they were.
    let mut nodes = None;
    if common > 1 && one_pass_cheaper(common, at_of(0)?, at_of(common - 1)?) {
        let ats = (0..common).map(at_of).collect::<Result<Vec<_>>>()?;
        nodes = Some(child_maps(txn, content, &ats).into_iter());
    }
    for k in 0..common {
        let (c, t) = pair_of(k);
        let at = at_of(k)?;
        let node = match nodes.as_mut() {
            Some(nodes) => nodes.next().flatten(),
            None => child_map(txn, content, at),
        }
        .ok_or_else(|| CollabError::schema("reconcile_node: missing node"))?;
        let pair = model_child(model, prefix + c, prefix + t);
        reconcile_node(txn, content, at, node, &targets[t], pair, per_char)?;
    }
    // Insert the extra targets, consecutively, before the visible child that comes
    // after them.
    if extra_tgt > 0 {
        let at = raw.get(prefix + gap).unwrap_or_else(|| content.len(txn));
        for (n, target) in targets[gap..gap + extra_tgt].iter().enumerate() {
            insert_node(txn, content, at + n as u32, target)?;
        }
    }
    // Delete the extra current children (from the end so earlier indices stay valid).
    for idx in (prefix + gap..prefix + gap + extra_cur).rev() {
        let at = raw
            .get(idx)
            .ok_or_else(|| CollabError::schema("write_child_diff: missing child"))?;
        check_index(txn, content, at, false)?;
        content.remove(txn, at);
    }
    Ok(())
}

/// Where a child-list diff whose changed run grows or shrinks puts the children it
/// inserts or deletes (issue #1850): after the first `gap` changed children, the
/// others paired up behind them, so the pairs keep as much of their text as they can.
///
/// The projection has no move: a pair reconciled in place keeps its characters'
/// CRDT identity, and text that lands in a block on the other side of the gap is
/// deleted and written again. A peer editing that text concurrently edits the old
/// copy, so its edit is lost or the text arrives twice. Enter at the start of a line
/// used to pair the line with the new empty block before it and copy all of the
/// line's text into a new block — two peers doing it at once left the line twice.
/// Here the gap is the one whose pairs keep the most text in place: Enter at the start
/// of a line inserts the empty block before it and the line keeps its text, Backspace
/// at the start of a line after an empty one deletes the empty one, a split keeps the
/// longer half in place and writes the shorter one anew, and a join keeps the block
/// holding more of the joined text. Ties keep the old answer: the extra children at the
/// end of the run (a split's tail written anew, a join keeping the first block).
///
/// What moves is still moved: a peer's concurrent edit of the shorter half of a split
/// lands on the old copy. A peer typing at the start of a line split in its middle,
/// head shorter than tail, now follows the tail.
///
/// Without the model (a list matched by value with no model to describe it) the
/// answer is the old one.
fn gap_of_least_moved_text(
    model: Model<'_>,
    prefix: usize,
    cur_mid: usize,
    tgt_mid: usize,
) -> usize {
    let common = cur_mid.min(tgt_mid);
    let Some((before, after)) = model else {
        return common;
    };
    if cur_mid == tgt_mid || common == 0 {
        return common;
    }
    let (extra_cur, extra_tgt) = (cur_mid - common, tgt_mid - common);
    let cur: Vec<Vec<char>> = (0..cur_mid)
        .map(|i| flat_text(before.child(prefix + i)))
        .collect();
    let tgt: Vec<Vec<char>> = (0..tgt_mid)
        .map(|j| flat_text(after.child(prefix + j)))
        .collect();
    let score = |c: usize, t: usize| -> usize {
        GAP_SCORES.with(|n| n.set(n.get() + 1));
        let (b, a) = (before.child(prefix + c), after.child(prefix + t));
        let same_kind = (b.is_textblock() && a.is_textblock()) || b.type_name() == a.type_name();
        if !same_kind {
            return 0;
        }
        let (x, y) = (&cur[c], &tgt[t]);
        let head = x.iter().zip(y).take_while(|(p, q)| p == q).count();
        let room = x.len().min(y.len()) - head;
        let tail = x
            .iter()
            .rev()
            .zip(y.iter().rev())
            .take(room)
            .take_while(|(p, q)| p == q)
            .count();
        head + tail
    };
    // Each pair is scored once (#1859's review: scoring the whole run per gap made a
    // whole-document replace quadratic): `front[g]` keeps the first `g` pairs by index,
    // `back[g]` pairs the rest across the gap.
    let mut front = vec![0usize; common + 1];
    for k in 0..common {
        front[k + 1] = front[k] + score(k, k);
    }
    let mut back = vec![0usize; common + 1];
    for k in (0..common).rev() {
        back[k] = back[k + 1] + score(k + extra_cur, k + extra_tgt);
    }
    // The largest total; among equals, the largest gap (the old answer).
    (0..=common)
        .max_by_key(|&g| (front[g] + back[g], g))
        .unwrap_or(common)
}

thread_local! {
    /// How many pairs [`gap_of_least_moved_text`] has scored on this thread.
    static GAP_SCORES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many pairs [`gap_of_least_moved_text`] has scored on this thread so far
/// (`testing::gap_scores`).
#[cfg_attr(not(feature = "test-util"), allow(dead_code))]
pub(crate) fn gap_scores() -> u64 {
    GAP_SCORES.with(std::cell::Cell::get)
}

/// A node's text as one char run, an inline atom as U+FFFC, its blocks run together.
fn flat_text(node: &Node) -> Vec<char> {
    fn walk(n: &Node, out: &mut Vec<char>) {
        if let Some(t) = n.text() {
            out.extend(t.chars());
        } else if n.is_inline() {
            out.push('\u{FFFC}');
        } else {
            for i in 0..n.child_count() {
                walk(n.child(i), out);
            }
        }
    }
    let mut out = Vec::new();
    walk(node, &mut out);
    out
}
