//! Projecting local edits onto the CRDT: the `record_local` family, outbound
//! stalls and the atom identities a local edit carries over (see the
//! [module docs](super)).

use rinch_editor_core::{Mapping, Node, Schema};

use crate::atom_cache;
use crate::error::{CollabError, Result};
use crate::projection::BlockId;
use crate::remote::{atom_nodes, block_atoms};

use super::CollabSession;

impl CollabSession {
    /// Project a just-applied local change (`before` = old `state.doc`, `after` = new
    /// `state.doc`) onto the CRDT. Fails loud on out-of-scope content.
    ///
    /// The CRDT is untouched by a failure (the projection is all-or-nothing, issue
    /// #194), and a failure is **not** sticky: edit the offending local content away and
    /// the very next call resumes — carrying everything that accumulated meanwhile. On a
    /// [poisoned](Self::is_poisoned) session, though, this refuses with the sticky error
    /// before reading anything: a replica that cannot receive must not keep
    /// projecting-and-broadcasting as though it were converging (issue #196).
    ///
    /// # Recovering from a refused edit (issue #220)
    ///
    /// `before` is the caller's claim about what the CRDT holds, and after a refusal it
    /// is a **false** claim: the model applied the edit, the CRDT did not. Diffing
    /// against it was what wedged the session — every later call failed the block-count
    /// gate, *including the undo that was supposed to be the cure*, until the counts
    /// happened to realign. And when they did, the diff skipped every block it believed
    /// unchanged, so an edit made during the wedge stayed in the model and never reached
    /// the CRDT: `record_local` returned `Ok` on a document that no longer matched its
    /// projection, with nothing reporting it. Silent divergence, which is the one thing
    /// this crate exists to prevent.
    ///
    /// So the fast diff against `before` is only the *first* attempt. If it fails, the
    /// change is re-projected against the CRDT's own read-back — the authoritative base,
    /// which by construction describes what is really there — and that heals every
    /// accumulated difference at once, not just the blocks this edit touched. If *that*
    /// also fails the change really is out of scope, and the error names the actual
    /// offending content (`Unsupported: task_list`) rather than the block-count symptom
    /// the old path reported.
    ///
    /// `schema` is a parameter rather than session state because
    /// [`CollabSession`](Self) must stay `Send` and `Rc<Schema>` is not.
    ///
    /// The re-base reads the whole document, so a session left stalled by content the
    /// caller never removes pays that on every edit. That is the intended trade: the
    /// cheap path is unchanged for every session that is actually converging, and a
    /// stalled one is a state the app is being told about via
    /// [`Self::outbound_stall`].
    pub fn record_local(&mut self, schema: &Schema, before: &Node, after: &Node) -> Result<()> {
        self.record_local_inner(schema, before, after)
    }

    /// [`Self::record_local`] for an editor that knows which atoms the change kept:
    /// `kept` holds every leaf block atom and inline atom (a picture) of `after` that
    /// is the same atom as the node at its place in `before` with other attributes
    /// (the editor proves it with the `SetNodeAttrStep`s of the transaction). Any
    /// **other** inline atom the change put where a different node stood is written as
    /// a new CRDT char — even one with the old one's `src` (a picture pasted over
    /// another; decision (f)) — and any other leaf block atom as a new CRDT block,
    /// rather than by rewriting the old one's attributes, so a peer can
    /// tell an embed whose attributes changed (one block, the same on both sides —
    /// [`Self::integrate_incremental_transaction`] makes that `SetNodeAttrStep`s)
    /// from an embed that came to stand where another stood (a move, an undo of a
    /// delete), which a node view keyed to the old one must not be handed.
    ///
    /// `kept` names the new nodes only, so each matches whatever node stood at its
    /// place: an editor's transaction should use [`Self::record_local_edit`], which
    /// also names the old ones. This form is for a load (`kept` empty) and for a
    /// caller that cannot name them.
    ///
    /// [`Self::record_local`] is the positional rule: a leaf atom put in another's
    /// place takes over its block, attributes and all, and a picture put in the place
    /// of one with the same `src` takes over its char.
    pub fn record_local_keeping(
        &mut self,
        schema: &Schema,
        before: &Node,
        after: &Node,
        kept: &[Node],
    ) -> Result<()> {
        let _kept = crate::projection::kept_atoms_scope(Some(kept));
        self.record_local_inner(schema, before, after)
    }

    /// [`Self::record_local_keeping`] for an editor's **transaction**: `kept` pairs each
    /// atom the transaction only set attributes of with the node it was before
    /// (`(old, new)`), and `before` and `after` are one document edited, never a load.
    ///
    /// The old half is what makes the proof sound: proved by its new node alone, an
    /// atom kept right after one the same transaction deleted (delete one picture or
    /// embed, renumber its neighbour, in one `update`) was paired with the deleted one's
    /// char or block, and a peer's concurrent change of the deleted one showed on it
    /// (review 2 of #1595, G1). And with it a proved pair keeps its char even where the
    /// model holds one of its `Rc`s twice (an in-editor copy, G2) — while the edit took
    /// no other copy away: a pair whose old `Rc` the change left with more than one copy
    /// missing names no one place and is dropped (`one_place_pairs`; the editor also
    /// checks every other copy stayed in place, which needs the transaction's mapping).
    /// A load, or a caller that cannot name the old nodes, uses
    /// [`Self::record_local_keeping`].
    pub fn record_local_edit(
        &mut self,
        schema: &Schema,
        before: &Node,
        after: &Node,
        kept: &[(Node, Node)],
    ) -> Result<()> {
        let kept = one_place_pairs(before, after, kept);
        let _kept = crate::projection::kept_pairs_scope(&kept);
        self.record_local_inner(schema, before, after)
    }

    /// [`Self::record_local`] for a transaction, with its position [`Mapping`]: the
    /// steps say which places of a textblock changed, so a transaction that changed
    /// one block at two or more places writes each place alone and leaves the text
    /// between them as it is (#1885). Without the mapping the change is diffed by one
    /// common prefix and suffix, which rewrites everything between the first and the
    /// last change: a peer's concurrent delete there came back, and a peer's insert
    /// there was kept beside a copy of the text around it.
    pub fn record_local_mapped(
        &mut self,
        schema: &Schema,
        before: &Node,
        after: &Node,
        mapping: &Mapping,
    ) -> Result<()> {
        let _steps = crate::steps::steps_scope(before, after, mapping);
        self.record_local_inner(schema, before, after)
    }

    /// [`Self::record_local_edit`] with the transaction's [`Mapping`] (see
    /// [`Self::record_local_mapped`]). The editor's own path.
    pub fn record_local_edit_mapped(
        &mut self,
        schema: &Schema,
        before: &Node,
        after: &Node,
        kept: &[(Node, Node)],
        mapping: &Mapping,
    ) -> Result<()> {
        let kept = one_place_pairs(before, after, kept);
        let _kept = crate::projection::kept_pairs_scope(&kept);
        let _steps = crate::steps::steps_scope(before, after, mapping);
        self.record_local_inner(schema, before, after)
    }

    fn record_local_inner(&mut self, schema: &Schema, before: &Node, after: &Node) -> Result<()> {
        self.guard()?;
        self.adopt_merged(schema, before)?;
        self.project_local(schema, before, after)?;
        self.wrote()
    }

    fn project_local(&mut self, schema: &Schema, before: &Node, after: &Node) -> Result<()> {
        let was_matching = self.model_matches_crdt();
        let cached = atom_cache::lookup(self.uid, self.touch(), before);
        // Whether `before` is what the CRDT reads as now (`atom_cache::synced`): then
        // `after` is once the change is projected, which is the projection's own
        // invariant, and the next integrate reads back only what it changes (#1241).
        // A change refused below leaves the CRDT as it was, so this stays true of
        // `before`; one that writes moves the epoch past it.
        let synced = atom_cache::synced(self.uid, before, self.cdoc.epoch());
        // Frozen while the shared document holds a table too large to read: the model
        // shows a placeholder for it, and a diff that touches a placeholder can delete
        // real content (a value-matched pairing, an export loaded back, …), so no diff
        // runs at all. An editor never gets here with a real edit: it refuses the edit
        // itself while frozen (`EditorCore::commit`). A caller driving the session
        // directly that applies a refused edit anyway has a model ahead of the CRDT,
        // which the next inbound change or the cure discards.
        if let Some(frozen) = self.frozen() {
            self.stalled = Some(frozen.clone());
            self.model_ahead = true;
            self.carry_unprojected(before, after, cached);
            return Err(frozen);
        }
        let fallback = match self.stalled.clone() {
            // Already stalled: `before` is a *known*-false description of the CRDT, so
            // the fast diff must not be tried at all. It verifies only the block count
            // (`project_change` gate 1) and then skips every block the transaction did
            // not touch — an `Rc`-identity prefix/suffix that is never compared against
            // the CRDT. A stalled session whose out-of-scope block keeps its index and
            // is left alone by the next edit therefore passes the fast path, answers
            // `Ok`, and clears this very flag while the model and the CRDT still differ:
            // `<paragraph>Zone<task_list>two` against `<paragraph>Zone<paragraph>two`,
            // silent, with `outbound_stall()` reporting healthy. Go straight to the
            // authoritative base instead — which is also what makes the "a stalled
            // session pays the read-back per edit" note below true.
            Some(prev) => prev,
            None => match self.cdoc.project_change(before, after) {
                Ok(()) => {
                    // Only while the change touched no atom: an atom's identity is
                    // what the last read noted for its node (`atom_cache`), which a
                    // change that rewrites its char may leave behind.
                    if let Some(no_atoms) = synced
                        && !self.cdoc.touched_atoms
                    {
                        atom_cache::set_synced(
                            self.uid,
                            after.clone(),
                            self.cdoc.epoch(),
                            no_atoms,
                        );
                    }
                    // A document with no leaf block atom gains nothing from the
                    // cache: the next integrate's miss costs one walk of the blocks
                    // beside a whole read of the CRDT, where keeping it costs every
                    // local keystroke a second walk (review 2 of #1575, N3).
                    if let Some(ids) = cached
                        .filter(|ids| !ids.is_empty())
                        .and_then(|ids| atoms_after(before, after, ids))
                    {
                        atom_cache::store(self.uid, self.generation, after.clone(), ids);
                    }
                    return Ok(());
                }
                Err(e) => e,
            },
        };
        // The caller's `before` did not describe the CRDT. Re-base on what does — a
        // write that pairs the model's inline atoms with chars by value, so which
        // char each is cannot be carried through it.
        atom_cache::inline_forget(self.uid);
        // The caller's `before` did not describe the CRDT. Re-base on what does.
        // `to_doc` failing means the shared document is unprojectable — report it, but
        // do not poison: poison is for *inbound* damage (issue #196), and this path has
        // written nothing.
        // The read notes the CRDT block of each leaf block atom at no extra cost.
        let (base, base_ids) = match self.cdoc.to_doc_with_atom_ids(schema) {
            Ok(read) => read,
            Err(_) => {
                self.stalled = Some(fallback.clone());
                self.carry_unprojected(before, after, cached);
                return Err(fallback);
            }
        };
        // Which CRDT block each leaf block atom of `before` is: what the last
        // operation left in the cache, or — when the model was the CRDT's read until
        // this very edit (the stall starts here) — the read's, since a model that
        // matches the CRDT is its read index for index. Nothing else proves it.
        let before_ids = if block_atoms(after) == 0 {
            None
        } else {
            cached.or_else(|| {
                if was_matching && base == *before {
                    base_ids.clone()
                } else {
                    None
                }
            })
        };
        // The read may have found a table too large to read (one a local edit pushed
        // past the budget): freeze rather than diff against its placeholder.
        if let Some(frozen) = self.frozen() {
            self.stalled = Some(frozen.clone());
            self.model_ahead = true;
            self.carry_unprojected(before, after, before_ids);
            return Err(frozen);
        }
        // The re-base's `before` is the CRDT's read, which holds none of the caller's
        // old nodes and is not the document the caller edited: keep the proof's new
        // nodes only (`review2_1575::s11` otherwise remounts a view the stall did not
        // move).
        let _rebase_kept = crate::projection::rebase_proof_scope();
        match self.cdoc.project_change(&base, after) {
            Ok(()) => {
                self.stalled = None;
                self.model_ahead = false;
                self.settle_rebased_atoms(schema, before, after, before_ids, base_ids)
            }
            Err(e) => {
                self.stalled = Some(e.clone());
                self.carry_unprojected(before, after, before_ids);
                Err(e)
            }
        }
    }

    /// A local edit the CRDT refused (an outbound stall, #220; a freeze) moved the
    /// model from `before` to `after` and the CRDT not at all, so every leaf block
    /// atom of `after` that is one of `before`'s is still that atom's CRDT block.
    /// Note them for the next operation ([`carry_ids`]): a peer's change arriving
    /// during the stall then tells an atom whose attributes the peer changed from
    /// another that came to stand at its place, as it does when nothing is
    /// stalled. An atom nothing proves (one the refused edit wrote, or every one
    /// when `before`'s blocks are not known) is [unproven](atom_cache::unproven),
    /// so a view drawn for it is remounted, never re-pointed at a block it was not
    /// mounted for (review 2 of #1575, N1).
    pub(super) fn carry_unprojected(
        &self,
        before: &Node,
        after: &Node,
        before_ids: Option<Vec<BlockId>>,
    ) {
        let n = block_atoms(after);
        if n == 0 {
            return;
        }
        let ids = match before_ids {
            Some(ids) if ids.len() == block_atoms(before) => carry_ids(before, after, &ids),
            _ => atom_cache::unproven_ids(n),
        };
        atom_cache::store(self.uid, self.generation, after.clone(), ids);
    }

    /// A re-base that ended a stall wrote `after` against the CRDT's own read,
    /// pairing blocks **by value**, so an atom of the model may now stand on
    /// another atom's CRDT block: two equal embeds the model reordered while
    /// stalled, or a copy inserted before its original. A view drawn for it would
    /// then write to the block a peer's view keys another node's state to. Read
    /// which block each atom of `after` became; where that is not the block the
    /// model proved it to be ([`carry_ids`]) — or an atom nothing proved took a
    /// block that was there before — write that atom again as a new block, so no
    /// view on any peer is handed another node (the peers' views of the old block
    /// are remounted). Paid only by the edit that ends a stall, and only while
    /// `after` holds a leaf block atom.
    fn settle_rebased_atoms(
        &mut self,
        schema: &Schema,
        before: &Node,
        after: &Node,
        before_ids: Option<Vec<BlockId>>,
        base_ids: Option<Vec<BlockId>>,
    ) -> Result<()> {
        let n = block_atoms(after);
        if n == 0 {
            return Ok(());
        }
        let carried = match before_ids {
            Some(ids) if ids.len() == block_atoms(before) => carry_ids(before, after, &ids),
            _ => atom_cache::unproven_ids(n),
        };
        let Ok((read, Some(now))) = self.cdoc.to_doc_with_atom_ids(schema) else {
            return Ok(());
        };
        if read != *after || now.len() != n {
            return Ok(());
        }
        let existed = |id: &BlockId| base_ids.as_ref().is_none_or(|ids| ids.contains(id));
        let wrong: Vec<usize> = (0..n)
            .filter(|&i| {
                carried[i] != now[i] && !(atom_cache::is_unproven(carried[i]) && !existed(&now[i]))
            })
            .collect();
        if wrong.is_empty() {
            atom_cache::store(self.uid, self.generation, after.clone(), now);
            return Ok(());
        }
        // `after` with those atoms copied (a new `Rc` each, equal by value): the
        // projection pairs each copy with its original as two different atoms and,
        // told none is kept, writes the original as a new block
        // (`changed_atom_identity`). Everything else is shared, so untouched.
        let refreshed = refresh_atoms(after, &wrong, &mut 0);
        let written = {
            let _none_kept = crate::projection::kept_atoms_scope(Some(&[]));
            self.cdoc.project_change(&refreshed, after)
        };
        if let Err(e) = written {
            self.stalled = Some(e.clone());
            return Err(e);
        }
        if let Ok((read, Some(now))) = self.cdoc.to_doc_with_atom_ids(schema)
            && read == *after
        {
            atom_cache::store(self.uid, self.generation, after.clone(), now);
        }
        Ok(())
    }

    /// Why this replica's **outbound** is currently refusing, if it is (issue #220).
    ///
    /// `Some` from the moment a local edit cannot be projected — content outside the
    /// staged A22 scope (a ragged table paste, a task list) — until a later
    /// [`Self::record_local`] succeeds. While it is `Some`, local edits are **not**
    /// reaching peers; inbound integration is unaffected and the shared document is
    /// healthy throughout.
    ///
    /// The cure is to remove the offending content, which the error names. This is
    /// deliberately *not* [poison](Self::is_poisoned): it is local-outbound-only, the
    /// shared CRDT is untouched, and it clears itself on the next projectable edit.
    ///
    /// An app can render this directly — "not syncing: {error}" — which is the whole
    /// point: before, the app saw a block-count mismatch that named neither the cause
    /// nor the cure.
    ///
    /// [`CollabError::OversizedTable`] here is the **freeze**: the shared document
    /// holds a table too large to read, and it is reported from the moment the table
    /// arrives (or a guest joins), before any local edit. It does not clear on an
    /// edit — every local edit is refused while it lasts — but on
    /// [`Self::delete_oversized_table`] or an inbound change that removes or shrinks
    /// the table.
    pub fn outbound_stall(&self) -> Option<&CollabError> {
        self.stalled.as_ref()
    }
}

/// The CRDT blocks of `after`'s leaf block atoms, given `before`'s (`ids`), after
/// [`CollabDoc::project_change`](crate::projection::CollabDoc::project_change) wrote `before → after` the fast way: the top-level
/// blocks the two share at either end (`Rc` identity, as the projection takes them)
/// were not written and keep their blocks, and the changed middle is written
/// afresh. `None` — read the CRDT next time — when the middle of `after` holds a
/// leaf block atom (its block is new, or was rewritten in place), or the two share
/// no block (the projection then matches by value).
fn atoms_after(
    before: &Node,
    after: &Node,
    ids: Vec<crate::projection::BlockId>,
) -> Option<Vec<crate::projection::BlockId>> {
    atom_cache::note_walk();
    let (prefix, suffix) = crate::projection::identity_runs(before, after);
    if (prefix, suffix) == (0, 0) {
        return None;
    }
    let (bn, an) = (before.child_count(), after.child_count());
    if (prefix..an - suffix).any(|i| block_atoms(after.child(i)) > 0) {
        return None;
    }
    let gone: usize = (prefix..bn - suffix)
        .map(|i| block_atoms(before.child(i)))
        .sum();
    if gone == 0 {
        return Some(ids);
    }
    let kept_before: usize = (0..prefix).map(|i| block_atoms(before.child(i))).sum();
    let mut ids = ids;
    ids.drain(kept_before..kept_before + gone);
    Some(ids)
}

/// The CRDT blocks of `after`'s leaf block atoms, given `before`'s (`ids`), for a
/// change the CRDT did **not** take ([`CollabSession::carry_unprojected`]): the
/// CRDT is as it was, so every atom of `after` that is one of `before`'s is still
/// that atom's block. That is an atom in a top-level block the two share at either
/// end ([`crate::projection::identity_runs`]), one of the changed middle that is
/// the same `Rc` as an atom of `before`'s middle (a local move; each of those
/// claimed once, so a copy pasted twice is one atom and one unknown), or one the
/// editor proved is the atom standing at its place before
/// ([`crate::projection::is_kept_atom`], an attribute change) when the middle
/// holds as many atoms on both sides. Every other atom is
/// [unproven](atom_cache::unproven).
fn carry_ids(
    before: &Node,
    after: &Node,
    ids: &[crate::projection::BlockId],
) -> Vec<crate::projection::BlockId> {
    atom_cache::note_walk();
    let (prefix, suffix) = crate::projection::identity_runs(before, after);
    let (bn, an) = (before.child_count(), after.child_count());
    let head: usize = (0..prefix).map(|i| block_atoms(before.child(i))).sum();
    let tail: usize = (bn - suffix..bn)
        .map(|i| block_atoms(before.child(i)))
        .sum();
    let mut old_mid = Vec::new();
    for i in prefix..bn - suffix {
        atom_nodes(before.child(i), &mut old_mid);
    }
    let mut new_mid = Vec::new();
    for i in prefix..an - suffix {
        atom_nodes(after.child(i), &mut new_mid);
    }
    let old_mid_ids = &ids[head..ids.len() - tail];
    let mut claimed = vec![false; old_mid.len()];
    let mut out = ids[..head].to_vec();
    for (j, atom) in new_mid.iter().enumerate() {
        let moved = (0..old_mid.len()).find(|&i| !claimed[i] && old_mid[i].same_ref(atom));
        let id = match moved {
            Some(i) => {
                claimed[i] = true;
                old_mid_ids[i]
            }
            None if old_mid.len() == new_mid.len()
                && !claimed[j]
                && crate::projection::is_kept_atom(atom) =>
            {
                claimed[j] = true;
                old_mid_ids[j]
            }
            None => atom_cache::unproven(),
        };
        out.push(id);
    }
    out.extend_from_slice(&ids[ids.len() - tail..]);
    out
}

/// `node` with its leaf block atoms at document-order indices `which` (sorted)
/// copied — a new `Rc` each, equal by value — and every ancestor of one rebuilt
/// around it; everything else is shared. `next` counts the atoms passed.
fn refresh_atoms(node: &Node, which: &[usize], next: &mut usize) -> Node {
    if crate::projection::is_leaf_block_atom(node.node_type()) {
        let i = *next;
        *next += 1;
        return if which.contains(&i) {
            node.copy_with_content(node.content().clone())
        } else {
            node.clone()
        };
    }
    if node.is_textblock() || node.is_leaf() {
        return node.clone();
    }
    let start = *next;
    let children: Vec<Node> = node
        .content()
        .children()
        .iter()
        .map(|c| refresh_atoms(c, which, next))
        .collect();
    if which.iter().any(|&i| (start..*next).contains(&i)) {
        node.copy_with_content(rinch_editor_core::Fragment::from_children(children))
    } else {
        node.clone()
    }
}

/// The pairs of `kept` (`(old, new)`, an editor's proof for `before` → `after`) that
/// name one place: `old` stands once in `before`, or one copy fewer of it is left in
/// `after` (the one that became `new`). After an in-editor copy one `Rc` stands in two
/// places, and when the edit also took another copy away, a pair naming only the `Rc`
/// could be matched with that copy's CRDT char or block, and a peer's concurrent change
/// of it would show on `new` (the round-3 review of #1595, F2). Such a pair proves
/// nothing: `new` is written as a new atom, its peer's change lost, never misattributed.
/// The editor checks more than the count — that every other copy is still in place
/// (`EditorHandle`'s own filter, which has the transaction's mapping) — so this is the
/// floor for a caller driving the session directly.
fn one_place_pairs(before: &Node, after: &Node, kept: &[(Node, Node)]) -> Vec<(Node, Node)> {
    let count = |doc: &Node, old: &Node| {
        let mut n = 0usize;
        doc.nodes_between(0, doc.content_size(), &mut |m: &Node, _, _| {
            n += usize::from(m.same_ref(old));
            true
        });
        n
    };
    kept.iter()
        .filter(|(old, _)| {
            let was = count(before, old);
            was <= 1 || count(after, old) + 1 == was
        })
        .cloned()
        .collect()
}
