//! [`CollabSession`] — the imperative adapter that ties one editor's model to its CRDT.
//!
//! A session owns the [`CollabDoc`] for one editor and exposes the collab lifecycle:
//!
//! * **`new` / `from_bytes`** — start a session from a fresh model, or join a peer's
//!   saved CRDT.
//! * **`record_local(schema, before, after)`** — after the editor applies a local
//!   transaction, project the `before → after` change onto the CRDT (immediate
//!   projection keeps the `model ≡ project(model)` invariant and means there is never an
//!   unconfirmed backlog to rebase). A change the staged scope cannot express is refused
//!   loud, and the next projectable edit re-bases on the CRDT and catches up — see
//!   *Outbound stalls* below.
//! * **`save_incremental` / `state_vector` / `sync_diff`** — produce something to send:
//!   the next broadcast delta (the updates of the local transactions since the last
//!   call), this replica's state vector, or the diff a peer at a given state vector is
//!   missing.
//! * **`integrate_incremental`** — apply a peer's bytes, whatever transport produced
//!   them: merge into the CRDT, rebuild the model from the *converged* CRDT, and return
//!   the next [`EditorState`] (the change applied as a remote, non-undoable transaction).
//!
//! Because both peers rebuild from the same converged CRDT, their models converge. The
//! session never consults the host DOM — it is pure model ↔ CRDT.
//!
//! ## Reading back what an update changed (#1241)
//!
//! The rebuild reads back only what the update changed when the session knows the
//! model it is handed to be the CRDT's read from just before it
//! (`atom_cache::synced`: the document the last integrate brought the model to, a
//! local edit projected from that document since, or the model a session was started
//! on or a guest built from [`CollabSession::projected_doc`]). yrs reports what an
//! update changed as the path to each shared type it touched
//! (`sync::AppliedChanges`); each top-level block a path
//! leads into is read again, a table whose cells' blocks alone changed only in those
//! cells, and every other block is the model's own. Anything a path does not describe
//! — a top-level block inserted or deleted, an atom's entry, a void container, a
//! table too large to read, a block that fails to read — makes it the whole read, as
//! before. A local edit that touched an atom forgets the document, since an atom's
//! identity is what the last read noted for its node. In this crate's debug tests
//! every partial read is compared with a whole one
//! (`testing::set_incremental_read_check`).
//!
//! ## Outbound stalls (issue #220)
//!
//! A local edit outside the staged A22 scope — pasting a ragged table, toggling a task
//! list — is refused by `record_local` with the CRDT untouched. But the *model*
//! has already applied it, so from that moment the caller's `before` is a false
//! description of the CRDT.
//!
//! Diffing against it was what turned one refused edit into a wedge. Every later call
//! failed the block-count gate — **including the undo that was supposed to be the
//! cure** — until the counts happened to realign by coincidence. And when they did, the
//! diff skipped every block it believed unchanged, so an edit made during the wedge sat
//! in the model and never reached the CRDT: `record_local` returned `Ok` on a document
//! that no longer matched its own projection, with nothing reporting it. Silent
//! divergence.
//!
//! `record_local` therefore treats the caller's `before` as a *hint*. If diffing against
//! it fails, the change is re-projected against [`CollabDoc::to_doc`] — the CRDT's own
//! read-back, which by construction describes what is really there. That heals every
//! accumulated difference in one write, and it makes the failure honest: if the content
//! really is out of scope the error names it (`Unsupported: task_list`) instead of a
//! block-count symptom.
//!
//! Once stalled, the hint is skipped entirely rather than tried first. The fast diff
//! verifies only the block *count* and then skips every block the transaction did not
//! touch, so an out-of-scope block that keeps its index — a `task_list` toggled on
//! a paragraph in place — lets a later edit elsewhere pass, answer `Ok`, and clear the
//! stall while the model and the CRDT still differ. `before` is known to be false from
//! the moment of the first refusal; there is nothing left to trust in it.
//!
//! [`CollabSession::outbound_stall`] reports the state in between, so an app can say
//! "not syncing — remove the task list" rather than leaving the user to wonder. It is
//! **not** poison: local-outbound-only, the shared CRDT is healthy throughout, inbound
//! keeps working, and it clears itself on the next projectable edit.
//!
//! ## Updates that wait (issue #3964)
//!
//! An update can arrive before another it builds on. yrs then applies its deletions at once
//! and parks the rest, which can leave a document that does not read: a block's `type` was
//! deleted, and the one put in its place waits for an insertion this replica has not seen.
//! Merged into the session's CRDT, that put it ahead of the model, and the next local edit
//! was written at the model's offsets into another text, over what a peer wrote.
//!
//! So **every part of an update that lacks nothing goes into the session's CRDT at once,
//! and no other part does**: an insertion once its neighbours, its parent and all its writer
//! wrote before are there or come with it, a deletion once what it deletes is there. One
//! update can carry what several peers did (a server's answer, merged updates); what one of
//! them lacks holds back nothing of the others. The CRDT of a session that is not poisoned
//! therefore always reads as the document the editor was last given.
//!
//! The rest is kept beside it (`waiting`) and goes in with the update that brings what it
//! lacked, however much waits and in whatever pieces it came. A deletion waits too while
//! only the new value that replaces what it deletes is missing, if the document would not
//! read without one or would show something nobody wrote. [`CollabSession::waits_for_updates`]
//! says whether something waits. It is not in the state vector, so a peer is asked for it
//! again, and it is in [`CollabSession::snapshot`], beside the document. No more than 64 MiB
//! wait: past that all that waits of the writers with most is dropped, and asked for again.
//! Never a part of a writer's, which could end inside an edit and leave a document that does
//! not read. What was dropped is noted (`waiting/dropped.rs`), each deletion by itself, until
//! the document has it: the state vector does not tell that a deletion is missing.
//!
//! ## Poisoning (issue #196)
//!
//! yrs has no rollback: once inbound bytes are applied, they cannot be un-applied. If
//! an integrate leaves the shared document **unprojectable** — foreign bytes whose
//! `content` root was built as the wrong yrs type, or a peer delta that parked
//! out-of-scope content (an embed) inside a block — the rebuild keeps failing until
//! some future inbound bytes change the content, so the session cannot receive.
//! Detecting that costs nothing extra: the converged rebuild ([`CollabDoc::to_doc`])
//! already runs on every integrate, and its failure *after* bytes touched the CRDT
//! **is** the diagnosis (a partial read that fails to read a block it changed makes
//! the whole read, whose failure is the verdict; a block no update touched reads as it
//! did). An update that only lacks something it builds on is not such a case: see
//! *Updates that wait*.
//!
//! A poisoned session turns **sticky-loud in both directions**
//! ([`CollabError::SessionPoisoned`]): inbound
//! kept failing anyway, and outbound (`record_local`/`save_incremental`/`sync_diff`)
//! now refuses too — a replica that cannot converge must not keep broadcasting, and a
//! poisoned document's diff must not be handed to healthy peers. Inbound integration
//! is still *attempted*, though: an update that leaves the document rebuildable again
//! (say, the damaged lineage deleting its own offending content) **clears** the
//! poison; until then every attempt reports the sticky error. A heal re-syncs the
//! model to the converged shared document, discarding any local edits made during the
//! poison window — each was already refused loudly at commit time — the same
//! semantics as stopping and rejoining. A *decode* failure leaves the CRDT untouched
//! and stays transient. Recovery in practice is a fresh session from a healthy peer's
//! snapshot.

use yrs::ClientID;

use rinch_editor_core::{EditorState, Node, Pos, Schema};

use crate::atom_cache;
use crate::error::{CollabError, Result};
use crate::projection::CollabDoc;
use crate::remote::{block_atoms, build_remote_transaction, inline_atoms};
use crate::sticky::{StickyAssoc, StickyLocation};
use crate::table::OversizedTable;

mod integrate;
mod record;
mod waiting;

#[cfg_attr(not(feature = "test-util"), allow(unused_imports))]
pub(crate) use integrate::{integrate_reads, set_incremental_read, set_incremental_read_check};

/// One editor's collaboration session: its CRDT projection plus the lifecycle to drive
/// it.
#[derive(Debug)]
pub struct CollabSession {
    cdoc: CollabDoc,
    /// The sticky poison error, set the moment an integrate leaves the CRDT
    /// unprojectable (see the module docs). `None` for a healthy session.
    poisoned: Option<CollabError>,
    /// Why outbound is currently refusing, if it is — see
    /// [`CollabSession::outbound_stall`] (issue #220). Cleared by the next successful
    /// [`CollabSession::record_local`]; unrelated to `poisoned`.
    stalled: Option<CollabError>,
    /// Whether the model holds local edits the CRDT does not: a [`Self::record_local`]
    /// was refused since the model last matched the CRDT. A freeze alone (a table too
    /// large to read arrived) leaves the model the CRDT's read, so sticky indexes keep
    /// working through it; an edit refused during it does not.
    model_ahead: bool,
    /// Updates that build on something `cdoc` lacks ([`waiting`]): none in an ordinary
    /// session.
    waiting: waiting::Waiting,
    /// What a [`Self::merge`] brought that no editor has been given yet.
    merged: Option<waiting::Merged>,
    /// This session's key in [`atom_cache`].
    uid: u64,
    /// Bumped by every call that can change the CRDT, so an [`atom_cache`] entry is
    /// used only for the CRDT it was read from.
    generation: u64,
}

impl Drop for CollabSession {
    fn drop(&mut self) {
        atom_cache::forget(self.uid);
    }
}

impl CollabSession {
    /// Start a session from a fresh editor state, projecting its document onto a new
    /// CRDT. Fails loud on content outside the staged scope (design A22).
    pub fn new(state: &EditorState) -> Result<CollabSession> {
        Ok(CollabSession {
            cdoc: CollabDoc::from_doc(&state.doc)?,
            poisoned: None,
            stalled: None,
            model_ahead: false,
            waiting: waiting::Waiting::default(),
            merged: None,
            uid: atom_cache::next_uid(),
            generation: 0,
        }
        .with_atom_ids(state))
    }

    /// Note which CRDT block each leaf block atom of `state`'s document became
    /// ([`atom_cache`]), so the first peer's update needs no read of its own to
    /// tell them apart. One read of the new CRDT, paid only when the document holds
    /// such an atom.
    fn with_atom_ids(self, state: &EditorState) -> CollabSession {
        let (blocks, inline) = (block_atoms(&state.doc) > 0, inline_atoms(&state.doc) > 0);
        // The new CRDT is the projection of `state`'s document, so it reads as that
        // document: the first peer's update is read back from what it changes.
        atom_cache::set_synced(
            self.uid,
            state.doc.clone(),
            self.cdoc.epoch(),
            !(blocks || inline),
        );
        if (blocks || inline)
            && let Ok((read, ids, inline_ids)) = self.cdoc.to_doc_with_all_atom_ids(state.schema())
            && read == state.doc
        {
            if blocks && let Some(ids) = ids {
                atom_cache::store(self.uid, self.generation, state.doc.clone(), ids);
            }
            if let Some(inline_ids) = &inline_ids {
                atom_cache::inline_store(self.uid, &state.doc, inline_ids);
            }
        }
        self
    }

    /// A local change the session recorded only set the attributes of these inline
    /// atoms (`(before, after, pos)`: the nodes, as an editor's `SetNodeAttrStep`s
    /// prove, and where `before` stood in the change's first document `doc`): each
    /// `after` is still the CRDT char its `before` was, so a peer's change of its
    /// attributes arriving next is told from another picture at its place, and a
    /// node view drawn for it stays mounted. Without it such a node is unknown
    /// until the next update arrives, and a peer's change of it remounts its view.
    ///
    /// The position says which copy changed when `doc` holds one `Rc` in two places
    /// (an in-editor copy): the carry follows that copy, or carries nothing when not
    /// every copy is known.
    pub fn note_kept_inline_atoms(&self, doc: &Node, pairs: &[(Node, Node, usize)]) {
        atom_cache::inline_carry(self.uid, doc, pairs);
    }

    /// Join an existing collaboration from a peer's saved CRDT bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<CollabSession> {
        CollabSession::join(bytes, None)
    }

    /// [`CollabSession::from_bytes`] as `client_id` when one is given (a resumed
    /// [`crate::Parked`] session, or the `testing` seam behind `test-util`), a random id otherwise.
    pub(crate) fn join(bytes: &[u8], client_id: Option<ClientID>) -> Result<CollabSession> {
        let (cdoc, waiting) = CollabSession::load(bytes, client_id)?;
        Ok(CollabSession {
            cdoc,
            poisoned: None,
            stalled: None,
            model_ahead: false,
            waiting,
            merged: None,
            uid: atom_cache::next_uid(),
            generation: 0,
        }
        .with_freeze())
    }

    /// This replica's yrs client id, and how many clock ticks it has written: what
    /// [`CollabSession::park`] keeps.
    pub(crate) fn identity(&self) -> (ClientID, u32) {
        let id = self.cdoc.doc.client_id();
        (id, self.cdoc.state_vector().get(&id))
    }

    /// Whether something peers sent waits for an update this session has not got (see the
    /// [module docs](self)). It goes in by itself when that arrives, and an update that is
    /// only late is no reason to act. If this stays `true`, one was lost, or was dropped as too
    /// much waited: ask a peer with [`Self::state_vector`]. Once a peer that has everything
    /// answered it is `false`. Leave some time between two tries: an update of a broken peer
    /// can build on something nobody has, and then this stays `true`.
    pub fn waits_for_updates(&self) -> bool {
        !self.waiting.is_empty() || self.cdoc.waits()
    }

    /// Report the freeze as the outbound stall from the start, when the joined
    /// document holds a table too large to read.
    fn with_freeze(mut self) -> CollabSession {
        self.stalled = self.frozen();
        self
    }

    /// The CRDT may change: retire what [`atom_cache`] holds for the current
    /// generation. Answers that generation, to look the cache up by.
    fn touch(&mut self) -> u64 {
        let previous = self.generation;
        self.generation += 1;
        previous
    }

    /// [`CollabSession::new`] with this replica's yrs client id pinned — the
    /// [`crate::testing`] seam's implementation. Never a production path; see that
    /// module for why.
    #[cfg(feature = "test-util")]
    pub(crate) fn new_with_client_id(state: &EditorState, client_id: u64) -> Result<CollabSession> {
        Ok(CollabSession {
            cdoc: CollabDoc::from_doc_with_client_id(&state.doc, Some(ClientID::new(client_id)))?,
            poisoned: None,
            stalled: None,
            model_ahead: false,
            waiting: waiting::Waiting::default(),
            merged: None,
            uid: atom_cache::next_uid(),
            generation: 0,
        }
        .with_atom_ids(state))
    }

    /// [`CollabSession::from_bytes`] with this replica's yrs client id pinned — the
    /// [`crate::testing`] seam's implementation. Never a production path.
    #[cfg(feature = "test-util")]
    pub(crate) fn from_bytes_with_client_id(bytes: &[u8], client_id: u64) -> Result<CollabSession> {
        CollabSession::join(bytes, Some(ClientID::new(client_id)))
    }

    /// Whether this session is **poisoned** — an integrate left the shared CRDT
    /// unprojectable with nothing pending that could cure it, so every
    /// convergence-relevant operation now fails with the sticky
    /// [`CollabError::SessionPoisoned`] (see the module docs). Cleared by an inbound
    /// integration that leaves the document rebuildable again; recovery in practice
    /// is a fresh session from a healthy peer's snapshot.
    pub fn is_poisoned(&self) -> bool {
        self.poisoned.is_some()
    }

    /// The tables in the shared document too large to read, as the last model read
    /// found them: each is shown in the model as a one-cell placeholder, and while any
    /// exists [`Self::record_local`] refuses every local change with
    /// [`CollabError::OversizedTable`]. Delete one with
    /// [`Self::delete_oversized_table`].
    pub fn oversized_tables(&self) -> Vec<OversizedTable> {
        self.cdoc.oversized_tables()
    }

    /// Whether the editor's model is the CRDT's projection, which sticky indexes rely
    /// on: not while poisoned, stalled by a refused edit or holding edits refused
    /// during a freeze. A freeze on its own keeps it, and so does an update that waits:
    /// the CRDT does not have it yet.
    fn model_matches_crdt(&self) -> bool {
        self.poisoned.is_none()
            && !self.model_ahead
            && matches!(self.stalled, None | Some(CollabError::OversizedTable(_)))
    }

    /// The freeze error, while the shared document holds a table too large to read.
    fn frozen(&self) -> Option<CollabError> {
        let tables = self.cdoc.oversized_tables();
        (!tables.is_empty()).then(|| {
            CollabError::OversizedTable(
                tables
                    .iter()
                    .map(|t| format!("table {}: {}", t.id, t.detail))
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        })
    }

    /// Delete the table too large to read named `id` ([`OversizedTable::id`]) from the
    /// shared document — the cure for the freeze, since no local edit may touch it.
    /// The CRDT node is removed without being read, and the model is brought to the
    /// CRDT's read (as an inbound change is), which removes the placeholder — with the
    /// container it was alone in, if any; one [`Self::save_incremental`] carries the
    /// deletion to peers. Returns the new state, or `None` when `id` is not a table
    /// too large to read **now** ([`Self::oversized_tables`]): a peer deleted it, or
    /// shrank it back into a real table nobody asked to delete.
    ///
    /// No backlog is shipped: an editor refuses every edit while frozen
    /// (`EditorCore::commit`), so its model never runs ahead of the CRDT. A caller
    /// driving the session directly that applied edits [`Self::record_local`] refused
    /// loses them here, as it would on any inbound change. The model change is not
    /// undoable.
    pub fn delete_oversized_table(
        &mut self,
        state: &EditorState,
        id: &str,
    ) -> Result<Option<EditorState>> {
        self.guard()?;
        self.touch();
        if !self.cdoc.oversized_tables().iter().any(|t| t.id == id) || !self.cdoc.delete_table(id) {
            return Ok(None);
        }
        let base = self.cdoc.to_doc(state.schema())?;
        let next = match build_remote_transaction(state, &base)? {
            Some(tr) => state.apply(tr),
            None => state.clone(),
        };
        self.stalled = self.frozen();
        self.model_ahead = false;
        self.wrote()?;
        Ok(Some(next))
    }

    /// Whether outbound is frozen: the shared document holds a table too large to
    /// read ([`Self::oversized_tables`]). An editor refuses every local edit while it
    /// is (`EditorCore::commit`), as a read-only one does.
    pub fn is_frozen(&self) -> bool {
        !self.cdoc.oversized_tables().is_empty()
    }

    /// Fail with the sticky poison error if this session is poisoned.
    fn guard(&self) -> Result<()> {
        match &self.poisoned {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }

    /// The sticky poison error if this session is poisoned, otherwise `err`
    /// unchanged — inbound failures on a poisoned session keep reporting the poison
    /// rather than a shifting mix of underlying errors. The masked failure's own
    /// message is appended for diagnostics (an app logging the error still sees why
    /// *this* delta failed); the stored poison keeps the original cause, so repeated
    /// failures do not accrete.
    fn sticky_or(&self, err: CollabError) -> CollabError {
        match &self.poisoned {
            Some(CollabError::SessionPoisoned(cause)) => {
                CollabError::SessionPoisoned(format!("{cause}; latest inbound failure: {err}"))
            }
            Some(sticky) => sticky.clone(),
            None => err,
        }
    }

    /// Classify an inbound failure that left the shared document failing its
    /// converged rebuild, and return the error to surface.
    ///
    /// * Already poisoned → the sticky error, unchanged.
    /// * Something still missing → **transient** (`cause` as-is): the missing delta
    ///   can cure the read-back (#196 review, F1). What lacks something is held back before it
    ///   gets here ([`waiting`]); this is for one yrs failed to apply halfway.
    /// * Otherwise → poison: mark the session and return the sticky error every
    ///   affected operation will keep failing with until an inbound integration
    ///   heals it.
    fn classify_unprojectable(&mut self, cause: CollabError) -> CollabError {
        if let Some(sticky) = &self.poisoned {
            return sticky.clone();
        }
        if self.cdoc.waits() {
            return cause;
        }
        let err = CollabError::SessionPoisoned(cause.to_string());
        self.poisoned = Some(err.clone());
        err
    }

    /// Save the whole CRDT (hand to a peer so they can `from_bytes` and join).
    ///
    /// With updates that wait for others (see the [module docs](self)), those too: the
    /// bytes are then the document's v1 update with a second part after it, which
    /// [`Self::from_bytes`] and [`Self::integrate_incremental`] take and yrs and yjs leave
    /// unread. Store them as they are: decoded and encoded again by yrs they are the
    /// document alone, and peers are asked for the rest.
    ///
    /// Not poison-guarded (the signature is infallible), so a poisoned session still
    /// yields its bytes. Don't hand them to a joiner: [`CollabDoc::load`]'s content
    /// gate validates *shape*, not schema, so some poisoned states (e.g. a block
    /// `type` rewritten to a name the schema lacks) load fine and only fail loud one
    /// step later, at the joiner's first [`Self::projected_doc`].
    pub fn snapshot(&self) -> Vec<u8> {
        self.saved()
    }

    /// Merge another peer's CRDT wholesale into this one (test/utility convenience).
    /// What is shared from here has it at once ([`Self::snapshot`], [`Self::sync_diff`],
    /// [`Self::projected_doc`]). An editor does not: its edits are recorded where it made
    /// them until it is given the merged document, by the next update or by the caller.
    /// Refused — sticky — when either side is [poisoned](Self::is_poisoned), for the
    /// same reason as [`Self::sync_diff`]: poison must not spread.
    pub fn merge(&mut self, other: &CollabSession) -> Result<()> {
        self.guard()?;
        other.guard()?;
        self.merge_from(other)
    }

    /// The sticky index of model position `pos` of `doc` (this session's editor
    /// document), for a deep link that follows the text through every later edit, on
    /// this replica or any other. The bytes are a plain yrs `StickyIndex`, v1-encoded:
    /// see [`CollabDoc::sticky_index`] for the encoding, how to resolve it with yrs
    /// alone, and when it is `None`.
    ///
    /// Also `None` while the session is [poisoned](Self::is_poisoned) or outbound is
    /// [stalled](Self::outbound_stall): then the editor document holds content the CRDT
    /// does not, so its positions cannot be trusted to name the CRDT's blocks. And after
    /// a [`Self::merge`], until the editor has the merged document.
    pub fn sticky_index(&self, doc: &Node, pos: Pos) -> Option<Vec<u8>> {
        if !self.model_matches_crdt() || self.merged.is_some() {
            return None;
        }
        self.cdoc.sticky_index(doc, pos)
    }

    /// Where the sticky index `bytes` points now, as a position of `doc` (this
    /// session's editor document). See [`CollabDoc::resolve_sticky`] for when it is
    /// `None`; also `None` in the cases of [`Self::sticky_index`].
    pub fn resolve_sticky(&self, doc: &Node, bytes: &[u8]) -> Option<Pos> {
        if !self.model_matches_crdt() || self.merged.is_some() {
            return None;
        }
        self.cdoc.resolve_sticky(doc, bytes)
    }

    /// [`Self::sticky_index`] with the association `assoc`, in the form that survives
    /// the deletion of its block: see [`CollabDoc::sticky_index_with`]. `None` in the
    /// same cases as [`Self::sticky_index`].
    pub fn sticky_index_with(&self, doc: &Node, pos: Pos, assoc: StickyAssoc) -> Option<Vec<u8>> {
        if !self.model_matches_crdt() || self.merged.is_some() {
            return None;
        }
        self.cdoc.sticky_index_with(doc, pos, assoc)
    }

    /// Where the sticky index `bytes` points now in `doc` (this session's editor
    /// document), with its textblock's path and whether its block is gone: see
    /// [`CollabDoc::locate_sticky`]. Also `None` in the cases of [`Self::sticky_index`].
    pub fn locate_sticky(&self, doc: &Node, bytes: &[u8]) -> Option<StickyLocation> {
        if !self.model_matches_crdt() || self.merged.is_some() {
            return None;
        }
        self.cdoc.locate_sticky(doc, bytes)
    }

    /// [`Self::locate_sticky`] for every index of `anchors`, in order, in one walk of
    /// the CRDT ([`CollabDoc::locate_sticky_many`]). Every answer is `None` in the
    /// cases of [`Self::sticky_index`].
    pub fn locate_sticky_many(&self, doc: &Node, anchors: &[&[u8]]) -> Vec<Option<StickyLocation>> {
        if !self.model_matches_crdt() || self.merged.is_some() {
            return vec![None; anchors.len()];
        }
        self.cdoc.locate_sticky_many(doc, anchors)
    }

    /// The model document the CRDT currently projects to — the canonical converged
    /// read-back (both peers reconstruct identically). The rock-solid convergence
    /// assertion in tests. On a [poisoned](Self::is_poisoned) session this returns the
    /// sticky error rather than re-deriving the underlying read failure.
    pub fn projected_doc(&self, schema: &Schema) -> Result<Node> {
        self.guard()?;
        if self.merged.is_some() {
            return self.shared().to_doc(schema);
        }
        let (doc, ids, inline) = self.cdoc.to_doc_with_all_atom_ids(schema)?;
        // An editor built on this document (a guest joining) then knows its atoms'
        // blocks, and which char each of its inline atoms is, without another read;
        // and, unless the session already knows a document its CRDT reads as now
        // (an editor's own, which a test's look at the read must not displace), that
        // the CRDT reads as this one (#1241).
        let epoch = self.cdoc.epoch();
        if self.model_matches_crdt()
            && self.frozen().is_none()
            && !atom_cache::synced_at(self.uid, epoch)
        {
            let none = ids.as_ref().is_some_and(Vec::is_empty)
                && inline.as_ref().is_some_and(Vec::is_empty);
            atom_cache::set_synced(self.uid, doc.clone(), epoch, none);
        }
        if let Some(ids) = ids {
            atom_cache::store(self.uid, self.generation, doc.clone(), ids);
        }
        match &inline {
            Some(inline) => atom_cache::inline_store(self.uid, &doc, inline),
            None => atom_cache::inline_forget(self.uid),
        }
        Ok(doc)
    }
}
