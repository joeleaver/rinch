//! What crosses the wire: the outbound delta, state vectors and diffs, and
//! integrating a peer's bytes, reading back only what they changed (see the
//! [module docs](super)).

use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{StateVector, Update};

use rinch_editor_core::{EditorState, Schema};

use crate::atom_cache;
use crate::error::{CollabError, Result};
use crate::projection::CollabDoc;
use crate::remote::{
    Applied, AtomIds, HeldEnds, InlineIds, block_atoms, build_remote_transaction_with,
};

use super::CollabSession;
use super::waiting::Admitted;
use crate::sync::{Parts, held_bytes};

/// An update that carries nothing, in the lib0 v1 encoding: zero blocks followed by a
/// zero-length delete set. A peer can legitimately send one (a reconciliation diff for a
/// peer that is already up to date), so the inbound path recognises it instead of
/// decoding it into a no-op transaction.
const EMPTY_UPDATE: &[u8] = &[0, 0];

impl CollabSession {
    /// The next broadcast delta: the updates of every locally-projected transaction since
    /// the previous call, as one update. **Empty** when nothing has been projected since,
    /// so a caller can skip the transmission.
    ///
    /// This drains an outbox fed by an update observer rather than diffing against the
    /// state vector of the last broadcast. The difference is not cosmetic:
    /// `encode_diff_v1` writes the *complete* delete set whatever state vector it is
    /// given, so a diff-based delta re-carries the document's entire deletion history on
    /// every keystroke — growing without bound — and a "nothing new" diff never becomes
    /// empty once anything has been deleted. A transaction's own update is constant-size
    /// and genuinely empty when there was no transaction.
    ///
    /// The **first** delta of a session started with [`Self::new`] also carries the
    /// initial projection of the document, by design: the outbox is armed before that
    /// projection is written, so no content can ever escape the broadcast stream. A peer
    /// that joined from [`Self::snapshot`] already has it and applies that part as a
    /// no-op, since updates are idempotent. Draining the outbox in `snapshot` instead
    /// would trade this one redundant delta for the risk of an *earlier* joiner missing a
    /// real one.
    ///
    /// Fails only if a parked update cannot be re-decoded to be merged with its
    /// neighbours, which would mean this replica produced a malformed update; the parked
    /// updates are left in place, so the error is not a silent loss — or, sticky, on a
    /// [poisoned](Self::is_poisoned) session, so no delta leaves a replica that
    /// cannot converge (issue #196).
    pub fn save_incremental(&mut self) -> Result<Vec<u8>> {
        self.guard()?;
        self.cdoc.take_outbox()
    }

    /// This replica's state vector, encoded for the wire — the insertions it has seen.
    /// Send it to a peer, which answers with [`Self::sync_diff`].
    ///
    /// **Not a convergence test.** Equal state vectors mean two replicas have seen the
    /// same insertions, not that they hold the same document: deletions (and mark
    /// removals, which yrs implements by deleting format markers) are absent from a
    /// state vector. That is exactly why the reply to it — a diff — always carries the
    /// complete delete set, and why reconciliation must apply that reply rather than
    /// short-circuit on state-vector equality.
    pub fn state_vector(&self) -> Vec<u8> {
        self.shared().state_vector().encode_v1()
    }

    /// The update a peer whose state vector is `remote_state_vector` is missing. Feed
    /// the result to that peer's [`Self::integrate_incremental`]; one exchange in each
    /// direction reconciles two replicas that have drifted apart.
    ///
    /// Sticky-refused on a [poisoned](Self::is_poisoned) session: this diff carries
    /// document content, and a poisoned document's content must not be handed to a
    /// healthy peer (issue #196).
    pub fn sync_diff(&self, remote_state_vector: &[u8]) -> Result<Vec<u8>> {
        self.guard()?;
        let sv = StateVector::decode_v1(remote_state_vector)?;
        Ok(self.shared().diff_since(&sv))
    }

    /// Integrate a peer's update bytes (a broadcast delta or a reconciliation diff —
    /// same encoding, same path): merge into the CRDT, rebuild the model from the
    /// converged CRDT, and return the next state (or `None` if the document did not
    /// change).
    ///
    /// Whether anything changed is decided by rebuilding and *comparing documents*
    /// ([`build_remote_transaction`](crate::remote::build_remote_transaction) returns `None` for an identical rebuild), not by
    /// comparing state vectors before and after: a delta that only deletes content — or
    /// only removes a mark — leaves the state vector untouched while changing the
    /// document, so a state-vector guard here would apply the change to the CRDT and
    /// then never tell the model about it, breaking `model ≡ project(model)` in a way
    /// that only shows up rounds later as divergence.
    ///
    /// Both spellings of "nothing arrived" are a no-op: the two-byte empty update, which is what a
    /// reconciliation diff for an up-to-date peer encodes as, and an empty slice, which is
    /// what [`Self::save_incremental`] returns when it has nothing to send. Neither is
    /// decodable as an update, so recognising them here is what keeps a caller that
    /// forwards its own empty delta from parking a spurious decode error.
    ///
    /// # Failure semantics (issue #196)
    ///
    /// * Bytes that don't **decode** never touch the CRDT — a transient
    ///   [`Engine`](CollabError::Engine) error; the next valid delta integrates fine.
    /// * Bytes that were **applied** but leave the document failing its converged
    ///   rebuild ([`CollabDoc::to_doc`]) cannot be un-applied (yrs has no rollback).
    ///   So whatever in them lacks something it builds on is not applied: it is kept
    ///   until that arrives, and comes in with it (see [`crate::session`], "Updates that
    ///   wait"); [`Self::waits_for_updates`] says so. If nothing else is in them this
    ///   answers `Ok(None)`, or a transient error when they take out a part of a node
    ///   and what replaces it is missing.
    /// * What lacks nothing is applied, and if the document then does not read,
    ///   the session **poisons itself**: this call — and every subsequent convergence-relevant call,
    ///   outbound included — fails with the sticky
    ///   [`SessionPoisoned`](CollabError::SessionPoisoned). The read that decides
    ///   this is the rebuild every integrate already performs, so a healthy delta
    ///   pays nothing extra.
    /// * On a poisoned session, integration is still **attempted**: an update that
    ///   leaves the document rebuildable again clears the poison and applies
    ///   normally; any other inbound failure re-reports the sticky error.
    pub fn integrate_incremental(
        &mut self,
        state: &EditorState,
        changes: &[u8],
    ) -> Result<Option<EditorState>> {
        Ok(self
            .integrate_incremental_transaction(state, changes)?
            .map(|tr| state.apply(tr)))
    }

    /// [`Self::integrate_incremental`], answering the **transaction** that brings
    /// `state` to the converged document rather than the state it leads to —
    /// for a caller that has to know how the document changed, not only what it
    /// became (an editor view telling a node whose attributes a peer changed from
    /// a node a peer replaced).
    ///
    /// A peer's change that only sets attributes of leaf block atoms (an
    /// `embed`'s `data-*` keys) — and only of atoms that are **the same CRDT
    /// block** before and after, so two embeds a peer swapped are not one —
    /// is one `SetNodeAttrStep` per key, and moves no position; anything else is
    /// the block-level replace [`build_remote_transaction`](crate::remote::build_remote_transaction) describes. Telling the
    /// two apart needs the old document's block identities: the previous
    /// operation left them in `atom_cache`; on a miss they are read before the
    /// update is applied, a second full read of the CRDT, paid only while
    /// `state`'s document holds a leaf block atom. While outbound is stalled
    /// (#220) the model is not the CRDT's read and nothing is read: the blocks a
    /// refused local edit carried are used, and an atom nothing proves is
    /// replaced, so a view drawn for it is remounted.
    pub fn integrate_incremental_transaction(
        &mut self,
        state: &EditorState,
        changes: &[u8],
    ) -> Result<Option<rinch_editor_core::Transaction>> {
        if changes.is_empty() || changes == EMPTY_UPDATE {
            // Nothing to apply — and therefore nothing that could heal a poisoned
            // session, so the sticky error still reports.
            self.guard()?;
            return Ok(None);
        }
        // Decode failure: the CRDT is untouched, so this can neither poison nor heal.
        let (changes, waiting, _) = held_bytes::split(changes);
        let decoded = || -> Result<_> {
            let parts = Parts::of(changes)?;
            let waiting: Vec<Parts> = (waiting.iter())
                .map(|bytes| Parts::of(bytes))
                .collect::<Result<_>>()?;
            Ok((parts, waiting, Update::decode_v1(changes)?))
        };
        let (parts, waiting, update) = decoded().map_err(|e| self.sticky_or(e))?;
        self.adopt_merged(state.schema(), &state.doc)?;
        // Only what lacks nothing goes on from here.
        let admitted = self.admit(&parts, update, &waiting);
        let Some(Admitted { update, atom_marks }) = admitted.map_err(|e| self.sticky_or(e))? else {
            self.guard()?;
            self.lacks_a_replacement(&parts.deletes)?;
            return Ok(None);
        };
        // The CRDT blocks of the old document's leaf block atoms (`remote::AtomIds`):
        // only while the model is the CRDT's read (so its atoms are the CRDT's, one
        // for one). The last operation left them in `atom_cache` for exactly this
        // document; otherwise — the first update after the session started, or after
        // a local edit that wrote an atom — they are read before the update moves
        // anything, which costs a whole read of the CRDT, and only while the model
        // holds an atom at all.
        let generation = self.touch();
        // Whether the model is what the CRDT reads as right now, as the last
        // operation left it (`atom_cache::synced`): then only what the update changes
        // is read back (#1241), and `Some(true)` says the document holds no atom.
        let epoch = self.cdoc.epoch();
        let synced =
            (self.model_matches_crdt() && self.frozen().is_none() && incremental_read_enabled())
                .then(|| atom_cache::synced(self.uid, &state.doc, epoch))
                .flatten();
        let old_ids = if synced == Some(true) {
            Some(Vec::new())
        } else if self.model_matches_crdt() {
            atom_cache::lookup(self.uid, generation, &state.doc).or_else(|| {
                if block_atoms(&state.doc) == 0 {
                    return Some(Vec::new());
                }
                self.cdoc
                    .to_doc_with_atom_ids(state.schema())
                    .ok()
                    .filter(|(read, _)| *read == state.doc)
                    .and_then(|(_, ids)| ids)
                    // A read that differs from the model (a previous integrate
                    // failed after yrs applied part of an out-of-order update)
                    // proves nothing: every atom is remounted rather than paired
                    // by value with an equal one (review 3 of #1575, F1).
                    .or_else(|| Some(atom_cache::unproven_ids(block_atoms(&state.doc))))
            })
        } else {
            // The model is not the CRDT's read (outbound stalled, a refused edit
            // during a freeze, poisoned), so its atoms are not the read's index for
            // index. What a refused local edit carried (`carry_unprojected`) says
            // which are still their blocks; nothing proves the rest, and they are
            // remounted rather than paired with whatever stands at their place
            // (review 2 of #1575, N1).
            Some(
                atom_cache::lookup(self.uid, generation, &state.doc)
                    .unwrap_or_else(|| atom_cache::unproven_ids(block_atoms(&state.doc))),
            )
        };
        // The selection by the characters it is at, noted before the update moves
        // them: only while the model is the CRDT's read, which is what tells a
        // position's character.
        let in_step = self.model_matches_crdt();
        let held = in_step.then(|| HeldEnds::hold(&self.cdoc, state)).flatten();
        let applied = (self.cdoc).apply_sparing(update, &self.waiting.missing(atom_marks));
        if let Err(apply_err) = applied.and_then(|spared| self.admitted(spared)) {
            // yrs commits on drop with no rollback, so a failed apply may have
            // partially integrated. Projectability decides how loud to be: if the
            // document still rebuilds, the session is still convergent (transient);
            // if not, classify (pending-aware) like any unprojectable state. The
            // model was not advanced, so a still-projectable outcome does not clear
            // an existing poison — only a full, successful integration does.
            return match self.cdoc.to_doc(state.schema()) {
                Ok(_) => Err(self.sticky_or(apply_err)),
                Err(_) => Err(self.classify_unprojectable(apply_err)),
            };
        }
        // Which char each inline atom of the model is, from what the last read
        // left (`atom_cache::inline_lookup`): a picture the model made since is
        // unknown, and a peer's attribute change of it is a replace.
        let old_inline = if synced == Some(true) {
            Vec::new()
        } else {
            atom_cache::inline_lookup(self.uid, &state.doc)
        };
        // The converged document: read back from what the update changed when the
        // model is the CRDT's read from before it and every atom of it is known
        // (#1241), else the whole converged rebuild, which is also the
        // projectability verdict for these bytes. Noting the atoms' blocks costs no
        // read of its own either way.
        let changed = synced.and_then(|no_atoms| {
            let changes = self.cdoc.last_apply.as_ref().filter(|c| c.epoch == epoch)?;
            let old_ids = old_ids.as_deref()?;
            if old_inline.iter().any(Option::is_none) {
                return None;
            }
            self.cdoc.read_changed(
                state.schema(),
                &state.doc,
                changes,
                old_ids,
                &old_inline,
                no_atoms,
            )
        });
        note_read(changed.is_some());
        let (target, new_ids, new_inline, touched) = match changed {
            Some(read) => {
                let written = self.cdoc.epoch();
                for t in &read.touched {
                    use crate::projection::TouchedRead;
                    match &t.read {
                        TouchedRead::Cells => {
                            crate::table::carry_grid(self.cdoc.uid, epoch, written, &t.map)
                        }
                        TouchedRead::Table(Some(cells)) => {
                            crate::table::note_grid(self.cdoc.uid, written, &t.map, cells)
                        }
                        _ => {}
                    }
                }
                if incremental_read_checked() {
                    check_against_whole_read(&self.cdoc, state.schema(), &read);
                }
                (
                    read.doc,
                    Some(read.block_ids),
                    Some(read.inline_ids),
                    Some(read.touched),
                )
            }
            None => match self.cdoc.to_doc_with_all_atom_ids(state.schema()) {
                Ok((doc, ids, inline)) => (doc, ids, inline, None),
                Err(cause) => return Err(self.classify_unprojectable(cause)),
            },
        };
        // The document is projectable: a previously-poisoned session is healed by
        // exactly this — a full inbound integration whose rebuild succeeds (the
        // returned state below is what brings the model back in step).
        self.poisoned = None;
        // The freeze follows the shared document: on while it holds a table too large
        // to read, off once a peer deleted or shrank the last one. The model is the
        // CRDT's read after this integration (the transaction below makes it so), so
        // a lifted freeze leaves nothing to re-base.
        match self.frozen() {
            Some(frozen) => self.stalled = Some(frozen),
            None if matches!(self.stalled, Some(CollabError::OversizedTable(_))) => {
                self.stalled = None
            }
            None => {}
        }
        if matches!(self.stalled, None | Some(CollabError::OversizedTable(_))) {
            self.model_ahead = false;
        }
        // Past this point a failure is not the unprojectable class: building/applying
        // the model transaction reads only the validated rebuild (and is unreachable
        // in practice for a doc `to_doc` admitted). Defense in depth, not a supported
        // failure path.
        let inline = new_inline.as_deref().map(|new| InlineIds {
            old: &old_inline,
            new,
        });
        // Neither document holds an atom: the model by what the session knows of it,
        // the converged one by its read.
        let next_no_atoms = new_ids.as_ref().is_some_and(Vec::is_empty)
            && new_inline.as_ref().is_some_and(Vec::is_empty);
        let no_atoms = synced == Some(true) && next_no_atoms;
        let ids = match (&old_ids, &new_ids) {
            (Some(old), Some(new)) => Some(AtomIds {
                old,
                new,
                inline,
                none: no_atoms,
            }),
            _ => None,
        };
        let tr = build_remote_transaction_with(
            state,
            &target,
            ids.as_ref(),
            Some(Applied {
                cdoc: &self.cdoc,
                in_step,
                held: held.as_ref(),
            }),
        )?;
        let next = tr
            .as_ref()
            .map_or_else(|| state.doc.clone(), |tr| tr.doc().clone());
        // The document the editor holds next is the read, atom for atom: note
        // which char each of its inline atoms is.
        match &new_inline {
            Some(_) if no_atoms => atom_cache::inline_store_none(self.uid),
            Some(new_inline) => atom_cache::inline_store(self.uid, &next, new_inline),
            None => atom_cache::inline_forget(self.uid),
        }
        // The document the editor holds next, and its atoms' blocks — for the next
        // operation (`atom_cache`). Only when this one knew which atom was which.
        if ids.is_some()
            && let Some(new_ids) = new_ids
        {
            atom_cache::store(self.uid, self.generation, next.clone(), new_ids);
        }
        // The tables' cell indexes (`table::locate_cell`) stay true through this
        // update where it left a table's grid alone (#1241): one it did not touch, and
        // one whose cells' blocks alone it changed, which is the table at the same
        // place in the next document. A table it read whole is indexed afresh. After a
        // whole read nothing is known, and every index goes stale.
        let written = self.cdoc.epoch();
        if let Some(touched) = touched {
            use crate::projection::TouchedRead;
            crate::table::carry_cell_indexes(self.cdoc.uid, epoch, written, |map, table| {
                match touched.iter().find(|t| crate::table::same_map(&t.map, map)) {
                    None => Some(table.clone()),
                    Some(t) if matches!(t.read, TouchedRead::Cells) => {
                        next.content().maybe_child(t.index).cloned()
                    }
                    Some(_) => None,
                }
            });
            for t in touched {
                if let (TouchedRead::Table(Some(cells)), Some(table)) =
                    (t.read, next.content().maybe_child(t.index))
                {
                    crate::table::install_cell_index(
                        self.cdoc.uid,
                        written,
                        table.clone(),
                        t.map,
                        cells,
                    );
                }
            }
        }
        // The model is the CRDT's read now: note it for the next operation.
        if self.model_matches_crdt() && self.frozen().is_none() {
            atom_cache::set_synced(self.uid, next, written, next_no_atoms);
        }
        if tr.is_none() {
            self.lacks_a_replacement(&parts.deletes)?;
        }
        Ok(tr)
    }
}

// ─── Reading back only what an update changed (#1241) ────────────────────────

thread_local! {
    /// Whether an integrate may read back only what an update changed
    /// ([`crate::testing::set_incremental_read`]).
    static INCREMENTAL_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Whether every such read is compared with a whole read
    /// ([`crate::testing::set_incremental_read_check`]): on in this crate's own debug
    /// test builds, off everywhere else.
    static INCREMENTAL_CHECK: std::cell::Cell<bool> =
        const { std::cell::Cell::new(cfg!(all(feature = "test-util", debug_assertions))) };
    /// Integrates that read back only what changed, and ones that read the whole
    /// document ([`crate::testing::integrate_reads`]).
    static READS: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

fn incremental_read_enabled() -> bool {
    INCREMENTAL_READ.with(|c| c.get())
}

fn incremental_read_checked() -> bool {
    INCREMENTAL_CHECK.with(|c| c.get())
}

fn note_read(changed_only: bool) {
    READS.with(|c| {
        let (a, b) = c.get();
        c.set(if changed_only { (a + 1, b) } else { (a, b + 1) });
    });
}

#[cfg_attr(not(feature = "test-util"), allow(dead_code))]
pub(crate) fn set_incremental_read(on: bool) {
    INCREMENTAL_READ.with(|c| c.set(on));
}

#[cfg_attr(not(feature = "test-util"), allow(dead_code))]
pub(crate) fn set_incremental_read_check(on: bool) {
    INCREMENTAL_CHECK.with(|c| c.set(on));
}

#[cfg_attr(not(feature = "test-util"), allow(dead_code))]
pub(crate) fn integrate_reads() -> (u64, u64) {
    READS.with(|c| c.get())
}

/// Panic unless `read` is what a whole read of the CRDT gives: the document and
/// its atoms' identities. Only while a test asks for it.
fn check_against_whole_read(
    cdoc: &CollabDoc,
    schema: &Schema,
    read: &crate::projection::ChangedRead,
) {
    let (doc, ids, inline) = crate::projection::uncounted(|| cdoc.to_doc_with_all_atom_ids(schema))
        .expect("a document read back in part reads back whole");
    assert_eq!(read.doc, doc, "the document read back in part");
    assert_eq!(Some(&read.block_ids), ids.as_ref(), "its leaf block atoms");
    assert_eq!(Some(&read.inline_ids), inline.as_ref(), "its inline atoms");
}
