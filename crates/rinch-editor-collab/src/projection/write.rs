//! Writing the CRDT: inserting a node, and reconciling a node and its text in place.

use std::collections::BTreeSet;

use yrs::{
    Any, Array, ArrayPrelim, ArrayRef, Map, MapPrelim, MapRef, Text, TextPrelim, TextRef,
    TransactionMut,
};

use rinch_editor_core::{Node, NodeType};

use crate::atoms::write_own_value;
use crate::attr_value::{reconcile_attrs, write_attrs};
use crate::error::{CollabError, Result};
use crate::steps::Hunk;
use crate::table::{is_table_map, reconcile_table, write_table};

use super::*;

// --- writes --------------------------------------------------------------------

/// Insert a new node (text-block or container) at `index` of `list`.
pub(crate) fn insert_node(
    txn: &mut TransactionMut,
    list: &ArrayRef,
    index: u32,
    nd: &NodeData,
) -> Result<()> {
    check_index(txn, list, index, true)?;
    let node = list.insert(txn, index, MapPrelim::default());
    write_node(txn, &node, nd)
}

/// Write a node's contents into its (already-inserted) map object. Recurses into a
/// container's children.
fn write_node(txn: &mut TransactionMut, node: &MapRef, nd: &NodeData) -> Result<()> {
    node.insert(txn, TYPE, Any::String(nd.type_name().into()));
    let attrs_obj = node.insert(txn, ATTRS, MapPrelim::default());
    write_attrs(txn, &attrs_obj, nd.attrs());
    match nd {
        NodeData::Block(b) => {
            // A leaf block atom takes this same branch with an empty string, so it gets
            // an empty `Text` object: one wire shape for every block, and a peer at this
            // wire version reads it back without knowing atoms exist.
            let text = node.insert(txn, TEXT, TextPrelim::new(b.text.as_str()));
            for m in &b.marks {
                // An atom per char, named for its own char (#1851): equal atoms side
                // by side never share formatting markers.
                if m.name == ATOM_MARK {
                    for i in m.start..m.end {
                        let (at, _) = u16_span(&b.text, i, i + 1);
                        write_own_value(txn, &text, at, &m.attrs);
                    }
                } else {
                    apply_mark(txn, &text, &b.text, m);
                }
            }
        }
        NodeData::Container { children, .. } => {
            let content = node.insert(txn, CONTENT, ArrayPrelim::default());
            for (i, child) in children.iter().enumerate() {
                insert_node(txn, &content, i as u32, child)?;
            }
        }
        NodeData::Table(t) => write_table(txn, node, t)?,
    }
    Ok(())
}

/// Reconcile the node at `index` of `list` to `target`: update type/attrs if they
/// changed, then reconcile its body — a text-block's text + marks, or a container's
/// child list — recursively. Unchanged descendants keep their CRDT identity, so a
/// concurrent edit to a *different* text-block (even in a different list item) merges.
///
/// Two kinds of change are **replaced** wholesale instead: a node changing kind
/// (text-block ↔ container), and a node retyped into a shape that holds no text (a
/// paragraph becoming a `horizontal_rule`) — see the comments on each below.
///
/// `model` is this node in the model before and after the edit, when the caller has
/// them: the nested diffs below match children by **identity** through it (see
/// [`Model`]).
///
/// `node` is the node map at `index` of `list` ([`child_maps`]).
pub(crate) fn reconcile_node(
    txn: &mut TransactionMut,
    list: &ArrayRef,
    index: u32,
    node: MapRef,
    target: &NodeData,
    model: Model<'_>,
    per_char: &BTreeSet<String>,
) -> Result<()> {
    // A node changing *kind* (text-block, container, table — e.g. a paragraph wrapped
    // into a list) can't be reconciled in place; replace it wholesale. Rare, so the
    // coarse-grained replace is fine.
    let crdt_is_block = block_text(txn, &node).is_some();
    let crdt_kind = if crdt_is_block {
        0
    } else if is_table_map(txn, &node) {
        2
    } else {
        1
    };
    let target_kind = match target {
        NodeData::Block(_) => 0,
        NodeData::Container { .. } => 1,
        NodeData::Table(_) => 2,
    };
    // A container retyped into one that accepts different children (a list made a
    // quote) is replaced too; see `retype_keeps_identity`.
    let container_retyped = match target {
        NodeData::Container { type_name, .. } if !crdt_is_block => {
            node_type(txn, &node).is_some_and(|current| !retype_keeps_identity(&current, type_name))
        }
        _ => false,
    };
    // A node retyped into something that holds no text — a paragraph becoming a
    // `horizontal_rule`, the scene break — is replaced for the same reason, and it is
    // the guard that keeps a leaf block atom's text empty. Reconciled in place it would
    // keep its `Text` object while its `type` flipped to the atom, and a peer typing
    // into that very block concurrently would leave the converged document holding an
    // hr with text in it: a shape no model can express, which `build_block` can then
    // only refuse. Replacing instead makes the conflict structural — the peer's
    // insertion lands in a node that is gone, and its edit is the one thing lost rather
    // than the whole document's projectability.
    //
    // The type name is all the CRDT carries, so what a type holds is asked of the model: a
    // textblock that stays one is retyped in place however empty it is, or what a peer
    // types in it meanwhile would go with it (#3968). Where the model does not describe the
    // node, any empty target of another type counts as an atom.
    let stays_a_textblock = |current: Option<&str>| {
        model.is_some_and(|(before, after)| {
            before.is_textblock() && after.is_textblock() && current == Some(before.type_name())
        })
    };
    let retyped_to_empty = match target {
        NodeData::Block(b) if b.text.is_empty() => {
            let current = node_type(txn, &node);
            current.as_deref() != Some(b.type_name.as_str())
                && !stays_a_textblock(current.as_deref())
        }
        _ => false,
    };
    if crdt_kind != target_kind
        || retyped_to_empty
        || container_retyped
        || changed_atom_identity(model)
    {
        check_index(txn, list, index, false)?;
        list.remove(txn, index);
        return insert_node(txn, list, index, target);
    }

    // type — only write when it changed
    if node_type(txn, &node).as_deref() != Some(target.type_name()) {
        node.insert(txn, TYPE, Any::String(target.type_name().into()));
    }
    // attrs — diff per key when they changed. Replacing the whole attrs object would
    // clobber a concurrent remote edit to a *different* key of the same node (issue
    // #193): yrs merges map conflicts per key, but only within one map object — a
    // freshly-installed object is a conflict on the node's `attrs` entry itself, one
    // object wins wholesale, and the other peer's key is silently gone.
    let current_attrs = node_attrs(txn, &node);
    if current_attrs != *target.attrs() {
        reconcile_attrs(txn, &node, &current_attrs, target.attrs());
    }

    match target {
        NodeData::Block(b) => {
            let text = block_text(txn, &node)
                .ok_or_else(|| CollabError::schema("reconcile_node: missing text"))?;
            reconcile_text(txn, &text, b, per_char, model)
        }
        NodeData::Container { children, .. } => {
            let content = node_content(txn, &node)
                .ok_or_else(|| CollabError::schema("reconcile_node: missing content"))?;
            reconcile_child_list(txn, &content, children, model, per_char)
        }
        NodeData::Table(t) => reconcile_table(txn, &node, t, model, per_char),
    }
}

/// Reconcile a text-block's `text` object to `b`: a minimal common-prefix/suffix splice
/// (so the per-char CRDT identity of unchanged text survives) plus a mark resync only
/// when the marks actually changed.
///
/// A **leaf block atom** reaching here is already the same atom type in the CRDT (any
/// other way of becoming one is a replace — see [`reconcile_node`]), so `old` and
/// `b.text` are both empty, the splice and the resync are both skipped, and this is a
/// no-op. It is not a special case that needs guarding: `splice_min` on `"" -> ""`
/// computes a zero-length delete and an empty insert and issues neither, so even a
/// corrupt atom that *did* hold text is healed (spliced back to empty) rather than
/// erroring.
pub(super) fn reconcile_text(
    txn: &mut TransactionMut,
    text: &TextRef,
    b: &BlockData,
    per_char: &BTreeSet<String>,
    model: Model<'_>,
) -> Result<()> {
    let (old, old_marks) = read_text_data(txn, text)?;
    let mut target_marks = b.marks.clone();
    target_marks.sort_by(SpanMark::order);

    let o: Vec<char> = old.chars().collect();
    let n: Vec<char> = b.text.chars().collect();
    // A block whose stored text the model reads differently from how it is stored
    // (#1227) is diffed as it reads: see `reconcile_read_text`. Only an inline atom
    // can read as anything but itself, so a block with none the model reads
    // otherwise (every plain keystroke) skips the per-char pass below.
    if let Some((before, after)) = model.filter(|(before, after)| {
        old_marks.iter().any(|m| m.name == ATOM_MARK)
            && before.is_textblock()
            && after.is_textblock()
            && after.type_name() == b.type_name
            && reads_otherwise(before.node_type(), after.node_type(), &old_marks, &o)
    }) {
        let (old_typ, new_typ) = (before.node_type(), after.node_type());
        let new_kinds: Vec<CharKind> = (0..o.len())
            .map(|i| kind_in(new_typ, &old_marks, &o, i, o[i]))
            .collect();
        let old_kinds: Vec<CharKind> = if old_typ.name() == new_typ.name() {
            new_kinds.clone()
        } else {
            (0..o.len())
                .map(|i| kind_in(old_typ, &old_marks, &o, i, o[i]))
                .collect()
        };
        // The text as the model before this change read it, where that hid an atom;
        // as the new type reads it everywhere else.
        let diff_kinds: Vec<CharKind> = (0..o.len())
            .map(|i| {
                if old_kinds[i] == CharKind::Atom
                    || matches!(old_kinds[i], CharKind::Text(c) if c == o[i])
                {
                    new_kinds[i]
                } else {
                    old_kinds[i]
                }
            })
            .collect();
        let view = TextView::from_kinds(&o, &diff_kinds);
        if view.normalised {
            return reconcile_read_text(
                txn,
                text,
                (&o, &old_marks),
                (&view, &diff_kinds, &new_kinds),
                (&n, &target_marks),
                per_char,
                model,
                new_typ,
            );
        }
    }
    // The changed places: each place the transaction's steps changed, when they changed
    // this block at two or more (#1885, `crate::steps`); else the one middle between a
    // common prefix and suffix, at the place the steps name where it could as well be
    // further left (#3965).
    let by_steps = |at_least| {
        let (before, after) = model?;
        step_hunks_fitting(before, after, &o, &n, at_least)
    };
    let hunks = by_steps(2).unwrap_or_else(|| {
        let (prefix, suffix) = text_splice_bounds(&o, &old_marks, &n, &target_marks, model);
        let (o_end, n_end) = (o.len() - suffix, n.len() - suffix);
        if prefix == o_end && prefix == n_end {
            return Vec::new();
        }
        let slides = prefix > 0 && o[o_end - 1] == n[n_end - 1];
        slides.then(|| by_steps(1)).flatten().unwrap_or_else(|| {
            vec![Hunk {
                old: prefix..o_end,
                new: prefix..n_end,
            }]
        })
    });
    let spliced = !hunks.is_empty();
    // Last to first, so each hunk's old offsets are still the stored text's.
    for hunk in hunks.iter().rev() {
        if inserts_after_non_inclusive(&o, &old_marks, &target_marks, per_char, hunk) {
            splice_min_with_marks(txn, text, (&o, &old_marks), (&n, &target_marks), hunk);
        } else {
            splice_min(txn, text, &o, &n, hunk);
        }
    }
    // The chars the splices inserted, in the new text's offsets.
    let inserted: Vec<std::ops::Range<usize>> = hunks.iter().map(|h| h.new.clone()).collect();

    // Marks must be compared *after* the splice: yrs has already shifted existing
    // formatting ranges with the text, and text inserted **inside** a formatted run
    // inherits that run's attributes (which usually matches the editor's own stored-mark
    // behaviour, but not always). Re-reading is what keeps the two in step. Skipping the
    // resync when the marks already agree avoids clobbering a concurrent remote mark on
    // a pure text edit.
    let (current, current_marks) = if spliced {
        read_text_data(txn, text)?
    } else {
        (old, old_marks)
    };
    // An atom the splice inserted is written even when the marks already agree: it
    // may have inherited an equal neighbour's value (#1851, `resync_atoms`).
    if current_marks != target_marks || inserts_an_atom(&target_marks, &inserted) {
        resync_marks(
            txn,
            text,
            &current,
            &current_marks,
            &target_marks,
            per_char,
            &inserted,
        );
    }
    Ok(())
}

/// Whether some inline atom of a textblock's stored text (`o`, its spans `spans`) reads
/// as anything but an atom in [`reconcile_text`]'s read of it (#1227): as `old_typ`
/// where that hides it, else as `new_typ`. The cheap test that gates that read's
/// per-char pass: it visits only the chars an [`ATOM_MARK`] span covers, and
/// [`kind_in`] reads every other char as itself, so `false` here is exactly
/// [`TextView::normalised`] being `false` there.
fn reads_otherwise(old_typ: &NodeType, new_typ: &NodeType, spans: &[SpanMark], o: &[char]) -> bool {
    spans
        .iter()
        .filter(|m| m.name == ATOM_MARK)
        .flat_map(|m| m.start..m.end.min(o.len()))
        .any(|i| {
            let new_kind = kind_in(new_typ, spans, o, i, o[i]);
            let old_kind = if old_typ.name() == new_typ.name() {
                new_kind
            } else {
                kind_in(old_typ, spans, o, i, o[i])
            };
            let read = if old_kind == CharKind::Atom
                || matches!(old_kind, CharKind::Text(c) if c == o[i])
            {
                new_kind
            } else {
                old_kind
            };
            !matches!(read, CharKind::Atom) && read != CharKind::Text(o[i])
        })
}

/// Whether a char in `inserted` is an inline atom in `target`.
fn inserts_an_atom(target: &[SpanMark], inserted: &[std::ops::Range<usize>]) -> bool {
    inserted.iter().any(|r| {
        !r.is_empty()
            && target
                .iter()
                .any(|m| m.name == ATOM_MARK && m.start < r.end && r.start < m.end)
    })
}

/// [`crate::steps::step_hunks`] for a block whose stored text is `o` and model text
/// `n`, when the text it leaves between the hunks is the same on both sides, each hunk
/// trimmed to what it changes. A hunk's chars are compared as text only: an atom's
/// placeholder in one is never kept, since the step replaced the node it stood for.
fn step_hunks_fitting(
    before: &Node,
    after: &Node,
    o: &[char],
    n: &[char],
    at_least: usize,
) -> Option<Vec<Hunk>> {
    let hunks = crate::steps::step_hunks(before, after, o.len(), n.len(), at_least)?;
    let (mut po, mut pn) = (0, 0);
    let mut out = Vec::with_capacity(hunks.len());
    for h in hunks.iter().chain(std::iter::once(&Hunk {
        old: o.len()..o.len(),
        new: n.len()..n.len(),
    })) {
        if h.old.start - po != h.new.start - pn || o[po..h.old.start] != n[pn..h.new.start] {
            return None;
        }
        (po, pn) = (h.old.end, h.new.end);
        let (os, ns) = (&o[h.old.clone()], &n[h.new.clone()]);
        let (pre, suf) = common_runs(os.len(), ns.len(), |i, j| {
            os[i] == ns[j] && os[i] != ATOM_PLACEHOLDER
        });
        if pre + suf < os.len() || pre + suf < ns.len() {
            out.push(Hunk {
                old: h.old.start + pre..h.old.end - suf,
                new: h.new.start + pre..h.new.end - suf,
            });
        }
    }
    // A hunk that deletes or writes an inline atom takes the one-hunk path, which the
    // atom identity rules were built and measured on (#1851, #1890): writing an atom's
    // char alone, or deleting one alone, beside a peer's concurrent edit read back as a
    // literal U+FFFC in the randomized trial (`typed_once_1850.rs`, seed 402: an undo
    // deleting a picture and a char at two places of one line).
    if out.iter().any(|h| {
        o[h.old.clone()].contains(&ATOM_PLACEHOLDER) || n[h.new.clone()].contains(&ATOM_PLACEHOLDER)
    }) {
        return None;
    }
    Some(out)
}

/// [`reconcile_text`] for a block whose stored text the model reads differently from
/// how it is stored ([`TextView`], #1227): a hard-break atom read as `'\n'` in a code
/// block, an atom read as nothing. The diff runs over the text **as read** (`view`, by
/// the type the model held before this change wherever that hid an atom), so a
/// converted break compares equal to the model's `'\n'` and a dropped atom is skipped,
/// and its bounds are taken back to stored indices. A hidden atom is left where it is,
/// `@atom` value and all: rewriting a converted break into a `'\n'` char on every peer
/// that edits the block would leave one line break per peer, and the stored text a
/// peer diffed against would no longer share a suffix with anyone's. Stray marks on
/// hidden chars are cleared like any other mark the model does not hold (idempotent).
///
/// Only a retype that makes a hidden atom readable again (a code block made a
/// paragraph: its stored hard break would read as one, where the model holds `'\n'`)
/// rewrites it, one char at a time, outside the diffed range: two peers doing that
/// concurrently leave two line breaks there.
///
/// The per-char non-inclusive insert ([`splice_min_with_marks`]) is not used here: a
/// plain splice, then the mark resync.
#[allow(clippy::too_many_arguments)]
fn reconcile_read_text(
    txn: &mut TransactionMut,
    text: &TextRef,
    (o, old_marks): (&[char], &[SpanMark]),
    (view, diff_kinds, new_kinds): (&TextView, &[CharKind], &[CharKind]),
    (n, target_marks): (&[char], &[SpanMark]),
    per_char: &BTreeSet<String>,
    model: Model<'_>,
    typ: &NodeType,
) -> Result<()> {
    let read_marks = view.spans_read(old_marks);
    let (prefix, suffix) = text_splice_bounds(&view.chars, &read_marks, n, target_marks, model);
    let spliced = prefix + suffix < view.chars.len() || prefix + suffix < n.len();
    // Stored range of the read middle `prefix .. len - suffix`, shrunk off any dropped
    // atoms at its edges so they stay where they are.
    let (mut from, mut to) = (o.len(), o.len());
    let mut ins = String::new();
    if spliced {
        from = if prefix == 0 {
            0
        } else {
            view.stored[prefix - 1] + 1
        };
        to = view.stored_at(view.chars.len() - suffix);
        while from < to && view.before[from] == view.before[from + 1] {
            from += 1;
        }
        while to > from && view.before[to - 1] == view.before[to] {
            to -= 1;
        }
        ins = n[prefix..n.len() - suffix].iter().collect();
    }
    let ins_len = ins.chars().count();
    // Hidden chars outside the splice that the new type reads otherwise than the model
    // does: (stored index after the splice, what it must become — `None` to go).
    let mut fixups: Vec<(usize, Option<char>)> = Vec::new();
    for i in (0..o.len()).filter(|i| !(from..to).contains(i)) {
        if diff_kinds[i] == new_kinds[i] {
            continue;
        }
        let at = if i < from {
            i
        } else {
            i - (to - from) + ins_len
        };
        match diff_kinds[i] {
            CharKind::Text(c) => fixups.push((at, Some(c))),
            CharKind::Gone => fixups.push((at, None)),
            CharKind::Atom => {}
        }
    }
    if spliced {
        let at: u32 = o[..from].iter().map(|c| c.len_utf16() as u32).sum();
        let del: u32 = o[from..to].iter().map(|c| c.len_utf16() as u32).sum();
        if del > 0 {
            text.remove_range(txn, at, del);
        }
        if !ins.is_empty() {
            text.insert(txn, at, &ins);
        }
    }
    let mut inserted = Vec::new();
    if spliced {
        inserted.push(from..from + ins_len);
    }
    if !fixups.is_empty() {
        let (stored, _) = read_text_data(txn, text)?;
        let stored: Vec<char> = stored.chars().collect();
        for (at, with) in fixups.into_iter().rev() {
            let pos: u32 = stored[..at].iter().map(|c| c.len_utf16() as u32).sum();
            text.remove_range(txn, pos, stored[at].len_utf16() as u32);
            if let Some(c) = with {
                text.insert(txn, pos, &c.to_string());
            }
        }
    }

    // The marks the model holds, taken to stored indices of the text as it now is; a
    // hidden atom keeps its `@atom` value.
    let (current, current_marks) = read_text_data(txn, text)?;
    let cur: Vec<char> = current.chars().collect();
    let now = TextView::of(typ, &cur, &current_marks);
    if now.chars.as_slice() != n {
        // Not reachable by the writes above; the marks are left as they are rather
        // than written at offsets that do not line up.
        return Ok(());
    }
    let mut target: Vec<SpanMark> = Vec::new();
    for m in target_marks {
        if m.start < m.end {
            let (start, end) = (now.stored[m.start], now.stored[m.end - 1] + 1);
            push_mark_span(&mut target, &m.name, m.attrs.clone(), start..end, m.keyed);
        }
    }
    for m in current_marks.iter().filter(|m| m.name == ATOM_MARK) {
        for i in m.start..m.end {
            if now.hidden_atom[i] {
                push_mark_span(&mut target, ATOM_MARK, m.attrs.clone(), i..i + 1, false);
            }
        }
    }
    target.sort_by(SpanMark::order);
    if current_marks != target || inserts_an_atom(&target, &inserted) {
        resync_marks(
            txn,
            text,
            &current,
            &current_marks,
            &target,
            per_char,
            &inserted,
        );
    }
    Ok(())
}
