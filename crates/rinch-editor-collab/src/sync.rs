//! The yrs bytes transport, re-homed onto [`CollabDoc`].
//!
//! Everything a peer exchanges is one opaque `Vec<u8>` in the lib0 v1 encoding, and
//! there is only **one** way to apply an inbound blob — [`CollabDoc::apply_update`].
//! That is what collapses automerge's two separate transports (an incremental
//! broadcast and a stateful sync protocol) into a single path:
//!
//! * **Broadcast** — a locally-projected transaction's own update is parked in the
//!   outbox by the observer set up in [`CollabDoc`], and
//!   [`CollabSession::save_incremental`](crate::CollabSession::save_incremental) drains
//!   it. Constant-size per edit, and empty when there is nothing to send.
//! * **Reconciliation** (a reconnect, an HTTP poll, a peer that was offline) — a peer
//!   sends its [`state vector`](CollabDoc::state_vector), the other side answers with
//!   [`diff_since`](CollabDoc::diff_since) that vector, and the answer is applied through
//!   the *same* entry point. No per-peer protocol state is kept: the state vector is
//!   recomputed from the document, which is exactly what a stateless server wants.
//!
//! A state vector summarises *insertions* only, so it can say what a peer is missing but
//! never that two peers agree — deletions are invisible to it. That asymmetry is safe
//! because the *reply* to a state vector carries the whole delete set, so requesting a
//! diff and applying it converges regardless; short-circuiting on state-vector equality
//! does not.
//!
//! Updates are **idempotent** and order-insensitive, so re-sending an overlapping range
//! is harmless — losing one is not.
//!
//! Both leave the [`CollabDoc`] converged; turning the converged CRDT back into model
//! [`Step`](rinch_editor_core::Step)s is [`crate::remote`]'s job.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use yrs::types::{Path, PathSegment};
use yrs::updates::decoder::Decode;
use yrs::{
    ArrayRef, ClientID, DeepObservable, ID, IdSet, MapRef, Observable, Origin, ReadTxn,
    StateVector, Transact, TransactionMut, Update, merge_updates_v1,
};

use crate::error::Result;
use crate::projection::{CollabDoc, ENGINE_APPLY_ORIGIN, lock_outbox};

mod edits;
pub(crate) mod held_bytes;
mod parts;
mod spared;
pub(crate) use edits::{Edited, Replaced, TypeEdit, UpdateEdits};
pub(crate) use parts::{Block, Links, Parts, all_known, write_update};
pub(crate) use spared::{Missing, Spared};

/// What the last update [`CollabDoc::apply_decoded`] applied changed: what an
/// integrate needs to read back only that (#1241).
#[derive(Debug, Clone)]
pub(crate) struct AppliedChanges {
    /// The document's [`CollabDoc::epoch`] before the update was applied.
    pub epoch: u64,
    /// The path from the `content` root to every shared type the update changed
    /// (its children or its keys), as yrs reports it: `Index` segments count the
    /// array's live items, `Key` segments name a map's key. Empty for the root
    /// itself (a top-level block inserted or deleted). Types the update created are
    /// not here; their parent is.
    pub paths: Vec<Path>,
    /// Whether the update changed something no path describes (an `atoms` entry),
    /// failed to apply, was applied while a client's clocks had a gap or updates were
    /// parked on missing dependencies (yrs then reports no change inside a type created
    /// after the gap: see [`CollabDoc::apply_decoded`]), or changed more than
    /// [`Self::MAX_PATHS`] types: then only a whole read knows what the document is.
    pub spoiled: bool,
    /// What it did, by identity, and where: a selection it reached into is none any more
    /// (`crate::remote`). Right in a spoiled record too, unless it says it is not.
    pub edits: UpdateEdits,
}

impl AppliedChanges {
    /// Past this many changed types an integrate reads the whole document anyway.
    pub(crate) const MAX_PATHS: usize = 4096;

    /// The top-level blocks the update changed, by index, sorted and distinct;
    /// `None` when it inserted or deleted one (or is [spoiled](Self::spoiled)).
    pub(crate) fn top_level_blocks(&self) -> Option<Vec<u32>> {
        if self.spoiled {
            return None;
        }
        let mut out = Vec::new();
        for path in &self.paths {
            match path.front() {
                Some(PathSegment::Index(i)) => out.push(*i),
                _ => return None,
            }
        }
        out.sort_unstable();
        out.dedup();
        Some(out)
    }
}

/// The upper bound of every client's clocks among the blocks `update` carries, gaps
/// and all (`Update::state_vector` stops at a client's first gap).
pub(crate) fn clocks_inserted(update: &Update) -> StateVector {
    let mut sv = StateVector::default();
    for (client, ranges) in update.insertions(true).iter() {
        if let Some(end) = ranges.iter().map(|r| r.end).max() {
            sv.set_max(*client, end);
        }
    }
    sv
}

fn lock_changes(changes: &Mutex<AppliedChanges>) -> std::sync::MutexGuard<'_, AppliedChanges> {
    changes
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl CollabDoc {
    /// The CRDT's current state vector — the insertions this replica has seen. What to
    /// send a peer so it can answer with [`Self::diff_since`]; **not** a convergence test
    /// (see the module docs).
    pub fn state_vector(&self) -> StateVector {
        self.doc.transact().state_vector()
    }

    /// Everything this replica has that a peer at `sv` does not — the reconciliation
    /// answer. Carries the complete delete set, so it repairs a missed deletion even
    /// though `sv` could not describe one.
    pub fn diff_since(&self, sv: &StateVector) -> Vec<u8> {
        self.doc.transact().encode_diff_v1(sv)
    }

    /// Apply a peer's update bytes, merging them into this CRDT. The single inbound entry
    /// point: a broadcast delta, a reconciliation diff and a whole-document snapshot are
    /// all the same encoding.
    ///
    /// The transaction is tagged `ENGINE_APPLY_ORIGIN` so the update observer leaves it out of
    /// the broadcast outbox — these bytes are already shared, and re-broadcasting them
    /// would echo. Forwarding them to *other* peers is the transport's job.
    pub fn apply_update(&mut self, bytes: &[u8]) -> Result<()> {
        self.apply_decoded(Update::decode_v1(bytes)?, |_, _| ())
    }

    /// Apply an update, but for the deletions of a value of a map's key that is still to be
    /// replaced ([`Spared::take_from`]), which are the answer.
    pub(crate) fn apply_sparing<R: Fn(ClientID, u32) -> bool>(
        &mut self,
        update: Update,
        missing: &Missing<R>,
    ) -> Result<Spared> {
        let mut spared = Spared::default();
        self.apply_decoded(update, |txn, deletes| {
            spared = Spared::take_from(txn, deletes, missing);
        })?;
        Ok(spared)
    }

    /// What [`Self::apply_sparing`] would not make of `deletes` now, taken out of it.
    pub(crate) fn spare<R: Fn(ClientID, u32) -> bool>(
        &self,
        deletes: &mut IdSet,
        missing: &Missing<R>,
    ) -> Spared {
        Spared::take_from(&self.doc.transact(), deletes, missing)
    }

    /// Whether the item `id` is, or was, the value of a key of a map.
    pub(crate) fn is_entry(&self, id: &ID) -> bool {
        self.doc.transact().map_value(id).is_some()
    }

    /// All that is deleted here.
    pub(crate) fn deleted(&self) -> IdSet {
        self.doc.transact().snapshot().delete_set
    }

    /// Whether the value `id` of a map's key is deleted, no other took its place, and the map
    /// is there. With `needed`, only of a key a node does not read without.
    pub(crate) fn lacks_value(&self, id: &ID, needed: bool) -> bool {
        self.doc.transact().map_value(id).is_some_and(|value| {
            let is_needed = || spared::is_needed(value.map_key.as_deref(), &value.key);
            value.is_last && value.is_deleted && !value.in_deleted && (!needed || is_needed())
        })
    }

    /// Whether the character `id` is formatted as an atom: `None` if it is not, and else
    /// whether that was written for it.
    pub(crate) fn own_atom(&self, id: &ID) -> Option<bool> {
        spared::own_atom(&self.doc.transact(), id)
    }

    /// Apply an already-decoded update, whose deletions `choose` can take some out of once
    /// its insertions are in. Split from [`Self::apply_update`] for the
    /// session's integrate path, which must tell a *decode* failure (the CRDT is
    /// untouched — transient) from an *apply* failure (the update may be partially
    /// integrated — yrs commits on drop and has no rollback), because only the latter
    /// can leave the document unprojectable (issue #196).
    ///
    /// Merging foreign bytes is the only thing that can leave a void container at the
    /// top level (or fill one), so it is where `top_void` is recomputed. A top-level
    /// block's shape depends on its own subtree alone, so when the top level held no
    /// void container and the update inserted or deleted no top-level block, only the
    /// blocks it changed are checked; otherwise every top-level shape is, in one pass.
    /// It is recomputed on a failed apply too — yrs may have integrated part of it.
    ///
    /// What the update changed is noted for the integrate that follows
    /// ([`AppliedChanges`], #1241): the path from the top level to every shared type yrs
    /// reports changed (`Event::path`), from a deep observer on the `content` root that
    /// lives for this one transaction, so a local edit pays nothing for it. So is what it
    /// did there ([`UpdateEdits`]).
    fn apply_decoded(
        &mut self,
        update: Update,
        choose: impl FnOnce(&TransactionMut, &mut IdSet),
    ) -> Result<()> {
        let before = self.epoch.load(Ordering::Relaxed);
        let changes = Arc::new(Mutex::new(AppliedChanges {
            epoch: before,
            paths: Vec::new(),
            spoiled: false,
            edits: UpdateEdits::default(),
        }));
        // Review of #1926. yrs reports a change only inside a type that existed before
        // the transaction. yrs 0.27 judged that by the creator's clock against the
        // transaction's `before_state`, and a client's state stops at the first gap in
        // its clocks (a `Skip`: an update that arrived ahead of one it follows, or a
        // merged update with a hole), so while a gap was open every type its client
        // created after it counted as new, and a change inside one fired no event and
        // left no path. yrs 0.28 judges by what this transaction itself inserted, which
        // a gap no longer fools; types integrated in this transaction (updates parked on
        // missing dependencies, applied now) still report nothing. Rather than lean on
        // which of those the paths cover, while any client holds clocks past its state
        // (`CollabDoc::clocks_seen`, the upper bound of every update applied) or updates
        // are parked, the record is spoiled: the whole document is read, and no table's
        // cell index is carried (a map it holds may be gone).
        if self.waits() {
            lock_changes(&changes).spoiled = true;
        }
        self.clocks_seen.merge(clocks_inserted(&update));
        let applied = {
            // Both observers are removed after the transaction, which fires them as it
            // commits: locals drop in reverse order, `txn` before `_observing`.
            let atoms = self.doc.get_or_insert_map(crate::atoms::ATOMS);
            let _observing = ApplyObservers {
                content: self.content.clone(),
                atoms: atoms.clone(),
            };
            let sink = changes.clone();
            self.content
                .observe_deep(APPLY_OBSERVER_KEY, move |txn, events| {
                    let mut c = lock_changes(&sink);
                    for e in events.iter() {
                        if c.paths.len() >= AppliedChanges::MAX_PATHS {
                            c.spoiled = true;
                            c.edits.unknown = true;
                            break;
                        }
                        let path = e.path();
                        c.edits.note(txn, e, &path);
                        c.paths.push(path);
                    }
                });
            // A changed `atoms` entry changes the read of whichever block holds the
            // atom it is for, which no path names.
            let sink = changes.clone();
            atoms.observe(APPLY_OBSERVER_KEY, move |txn, event| {
                let mut c = lock_changes(&sink);
                c.spoiled = true;
                for key in event.keys(txn).keys() {
                    c.edits.note_atom(key);
                }
            });
            let mut txn = self
                .doc
                .transact_mut_with(Origin::from(ENGINE_APPLY_ORIGIN));
            txn.apply_update_with(update, choose)
        };
        let mut changes = std::mem::replace(
            &mut *lock_changes(&changes),
            AppliedChanges {
                epoch: before,
                paths: Vec::new(),
                spoiled: true,
                edits: UpdateEdits::default(),
            },
        );
        // An apply that failed may have integrated part of the update: nothing it
        // noted is trusted.
        changes.spoiled |= applied.is_err();
        changes.edits.unknown |= applied.is_err();
        self.top_void = {
            let txn = self.doc.transact();
            match changes.top_level_blocks() {
                Some(touched) if !self.top_void => touched.into_iter().any(|i| {
                    crate::projection::child_map(&txn, &self.content, i)
                        .is_some_and(|m| crate::projection::map_is_void(&txn, &m))
                }),
                _ => crate::projection::holds_void(&txn, &self.content),
            }
        };
        self.last_apply = Some(changes);
        applied?;
        Ok(())
    }

    /// Whether something here waits for updates not seen yet: a block or a deletion yrs
    /// parked, or blocks past a hole in their writer's clocks (which yrs takes in, and its
    /// state vector leaves out).
    pub(crate) fn waits(&self) -> bool {
        let txn = self.doc.transact();
        self.waits_at(&txn, &txn.state_vector())
    }

    /// [`Self::waits`], where `state` is the state vector `txn` sees.
    fn waits_at(&self, txn: &impl ReadTxn, state: &StateVector) -> bool {
        let mut seen = self.clocks_seen.iter();
        txn.has_missing_updates() || seen.any(|(client, &clock)| clock > state.get(client))
    }

    /// What is here: the state vector, and the ids of what is here though that does not say
    /// so. Loaded bytes can have blocks past a hole in their writer's clocks. There are no
    /// such ids in any other document.
    pub(crate) fn holds(&self) -> Result<(StateVector, IdSet)> {
        let (state, waits) = {
            let txn = self.doc.transact();
            let state = txn.state_vector();
            let waits = self.waits_at(&txn, &state);
            (state, waits)
        };
        let mut past_a_hole = IdSet::new();
        if waits {
            past_a_hole = Parts::of(&self.diff_since(&StateVector::default()))?.insertions();
        }
        Ok((state, past_a_hole))
    }

    /// Take everything the outbox has collected since the last drain, as one update.
    ///
    /// Empty when no locally-projected transaction has run since — unlike a
    /// state-vector diff, which stays non-empty forever once anything has been deleted.
    /// Several parked updates are combined with [`merge_updates_v1`] rather than
    /// concatenated: concatenated updates are not a valid single update.
    pub(crate) fn take_outbox(&mut self) -> Result<Vec<u8>> {
        let mut parked = lock_outbox(&self.outbox);
        match parked.len() {
            0 => Ok(Vec::new()),
            1 => Ok(parked.drain(..).next().unwrap_or_default()),
            _ => {
                let merged = merge_updates_v1(parked.iter())?;
                parked.clear();
                Ok(merged)
            }
        }
    }

    /// Merge another peer's whole document into this one.
    pub fn merge_from(&mut self, other: &CollabDoc) -> Result<()> {
        let missing = other.diff_since(&self.state_vector());
        self.apply_update(&missing)
    }
}

/// The key the observers that note what one apply changed are registered under, for as
/// long as [`ApplyObservers`] lives.
const APPLY_OBSERVER_KEY: &str = "rinch-editor-collab/apply";

/// Removes the observers an apply registered, when it drops: after the apply's
/// transaction has committed and fired them, and on every way out of the apply.
struct ApplyObservers {
    content: ArrayRef,
    atoms: MapRef,
}

impl Drop for ApplyObservers {
    fn drop(&mut self) {
        self.content.unobserve_deep(APPLY_OBSERVER_KEY);
        self.atoms.unobserve(APPLY_OBSERVER_KEY);
    }
}
