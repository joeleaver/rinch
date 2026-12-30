//! `CollabDoc`'s construction, load and save, and the whole-document read back to the model.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use yrs::updates::decoder::Decode;
use yrs::{
    Any, Array, ClientID, Doc, IdSet, Map, OffsetKind, Options, Origin, Out, ReadTxn, StateVector,
    Transact, TransactionMut, Update,
};

use rinch_editor_core::{Fragment, Node, Schema};

use crate::atoms::{ATOMS, OverlayCache, invalidate, overlay_scope};
use crate::error::{CollabError, Result};
use crate::sync::{Missing, Spared};
use crate::table::{lock_oversized, placeholder_reads};

use super::*;

impl Drop for CollabDoc {
    fn drop(&mut self) {
        crate::table::forget_cell_index(self.uid);
    }
}

// The yrs `Doc` (with the observer closures it holds) is not usefully `Debug`, so the
// derive is replaced by a summary of what a reader actually wants to see.
//
// CAUTION: this takes a **read transaction** to report the block count, so formatting a
// `CollabDoc` while a transaction is live (a `dbg!` in the middle of a projection write,
// say) deadlocks on native and panics on wasm — yrs cannot nest transaction acquisitions.
impl std::fmt::Debug for CollabDoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CollabDoc")
            .field("client_id", &self.doc.client_id())
            .field("blocks", &self.content.len(&self.doc.transact()))
            .field("pending_updates", &lock_outbox(&self.outbox).len())
            .finish()
    }
}

impl CollabDoc {
    /// A fresh, empty CRDT document with its broadcast outbox wired up, and no root type
    /// resolved yet.
    ///
    /// **Never `Doc::new()`** — `Options::default()` is [`OffsetKind::Bytes`], which
    /// would make every text index a byte offset and quietly corrupt any block holding
    /// a non-ASCII character.
    ///
    /// The root is deliberately left unresolved: [`CollabDoc::load`] has to inspect what
    /// arrived *before* declaring a type for it, because declaring one reinterprets
    /// whatever is there (see the shape guard in `load`).
    /// `client_id` is `None` on every production path, which keeps yrs's own
    /// `ClientID::random()`. That randomness is load-bearing: the client id breaks ties
    /// between concurrent inserts at the same position, so two live replicas sharing one
    /// produce colliding block ids and corrupt the shared document. Only the test-only
    /// `crate::testing` seam passes `Some`, and only so a fuzz trial replays
    /// bit-for-bit (issue #214).
    pub(super) fn blank(client_id: Option<ClientID>) -> Blank {
        let mut options = Options {
            offset_kind: OffsetKind::Utf16,
            ..Default::default()
        };
        if let Some(id) = client_id {
            options.client_id = id;
        }
        let doc = Doc::with_options(options);
        let outbox: Outbox = Arc::new(Mutex::new(Vec::new()));
        let sink = outbox.clone();
        let remote = Origin::from(ENGINE_APPLY_ORIGIN);
        let epoch = Arc::new(AtomicU64::new(0));
        let count = epoch.clone();
        // yrs does not fire this for a transaction that changed nothing, so the outbox
        // never collects an empty update and "outbox is empty" really does mean "nothing
        // to send". It fires for every other one, local or remote, which is what makes
        // it the place to count them ([`CollabDoc::epoch`]).
        doc.observe_update_v1(OBSERVER_KEY, move |txn, e| {
            count.fetch_add(1, Ordering::Relaxed);
            if txn.origin() != Some(&remote) {
                lock_outbox(&sink).push(e.update.clone());
            }
        })
        .expect("a freshly built document has no live transaction to conflict with");
        // The `atoms` map's read is kept between operations and dropped by any change of
        // the map, local or remote. Resolving the root writes nothing to the document.
        let overlay: OverlayCache = Arc::new(Mutex::new(None));
        let stale = overlay.clone();
        yrs::Observable::observe(&doc.get_or_insert_map(ATOMS), OBSERVER_KEY, move |_, _| {
            invalidate(&stale)
        });
        (doc, outbox, overlay, epoch)
    }

    /// Build a fresh projection from a model document. Fails loud
    /// ([`CollabError::Unsupported`]) on any node outside the staged scope.
    pub fn from_doc(doc: &Node) -> Result<CollabDoc> {
        CollabDoc::from_doc_with_client_id(doc, None)
    }

    /// [`CollabDoc::from_doc`] with the yrs client id optionally pinned — see
    /// [`CollabDoc::blank`]. `None` is the production path.
    pub(crate) fn from_doc_with_client_id(
        doc: &Node,
        client_id: Option<ClientID>,
    ) -> Result<CollabDoc> {
        // Validate the whole document before opening the write transaction, so an
        // out-of-scope node leaves no half-built CRDT behind (design A22).
        let mut nodes = Vec::with_capacity(doc.child_count());
        for i in 0..doc.child_count() {
            nodes.push(read_node(doc.child(i))?);
        }

        let (ydoc, outbox, overlay, epoch) = CollabDoc::blank(client_id);
        // Both roots are resolved before the write transaction opens: resolving one takes
        // exclusive store access and panics if a transaction is already live.
        let content = ydoc.get_or_insert_array(CONTENT);
        let meta = ydoc.get_or_insert_map(META);
        // A plain local transaction, so the initial projection lands in the outbox and is
        // broadcast like any other local change. A peer that joined from a snapshot
        // already has it and applies it as a no-op (updates are idempotent).
        //
        // The format marker rides in the **same** transaction as the content, so a
        // fresh projection is still exactly one broadcast.
        {
            let mut txn = ydoc.transact_mut();
            meta.insert(&mut txn, FORMAT, Any::String(FORMAT_TAG.into()));
            for (i, node) in nodes.iter().enumerate() {
                insert_node(&mut txn, &content, i as u32, node)?;
            }
        }
        // A projection of a model holds no void container: the model cannot. Nor a table
        // too large to read: the model's own tables are bounded the same way on write.
        let blank = (ydoc, outbox, overlay, epoch);
        Ok(CollabDoc::with(blank, content, (false, Vec::new())))
    }

    /// The document of `blank`, whose root is `content`, with whether that holds a void
    /// container and which tables too large to read.
    fn with(
        (doc, outbox, overlay, epoch): Blank,
        content: ArrayRef,
        (top_void, oversized): (bool, Vec<crate::table::OversizedTable>),
    ) -> CollabDoc {
        CollabDoc {
            doc,
            content,
            outbox,
            top_void,
            oversized: Mutex::new(oversized),
            overlay,
            epoch,
            uid: crate::atom_cache::next_uid(),
            last_apply: None,
            touched_atoms: true,
            clocks_seen: StateVector::default(),
        }
    }

    /// Another document with all this one has, what [waits](Self::waits) in it included, to
    /// try an update on. Nothing may be written to it: it has a client id of its own, which
    /// is no peer's.
    pub(crate) fn fork(&self) -> Result<CollabDoc> {
        let blank = CollabDoc::blank(None);
        let content = blank.0.get_or_insert_array(CONTENT);
        let mut fork = CollabDoc::with(blank, content, (false, Vec::new()));
        fork.apply_update(&self.save())?;
        fork.clocks_seen.merge(self.clocks_seen.clone());
        Ok(fork)
    }

    /// Load a projection from a peer's saved CRDT bytes (see [`CollabDoc::save`]).
    ///
    /// Fails loud on bytes that decode as a yrs update but are not one of *our*
    /// projections, rather than silently adopting an empty document and collaborating on
    /// content no peer shares.
    ///
    /// Two gates, in this order:
    ///
    /// 1. **The format marker** (`FORMAT_TAG` under the `meta` root) must be present
    ///    and exact. This is the discriminator for "are these our bytes at all", and it
    ///    cannot be replaced by a check on the root's *type*, because a root type carries
    ///    no type tag on the wire: a root arriving from a peer reads as
    ///    `Out::UndefinedRef` whatever it really is, and asking for it as an array
    ///    *reinterprets* whatever is there (a foreign `Map` root named `content` then
    ///    reads as a zero-length array, a `Text` root as an array of single characters).
    ///    A marker is an ordinary map entry, so it survives that hazard — it is *content*,
    ///    and content is what the wire carries.
    /// 2. **Every content entry** must read back as a projected node, so a `content`
    ///    array full of junk is refused even if it somehow carried the marker.
    ///
    /// A **zero-block** document passes: that is a legitimate converged state (issue
    /// #192 — two peers deleting different blocks concurrently leaves the content array
    /// empty), and refusing it locked a late joiner out of such a session. Emptiness used
    /// to stand in for gate 1; the marker replaces it, which is what makes admitting zero
    /// blocks safe. [`CollabDoc::to_doc`] then hands the editor the starter paragraph its
    /// schema requires, and the first local edit projects that paragraph into the CRDT
    /// (see [`CollabDoc::project_change`]).
    pub fn load(bytes: &[u8]) -> Result<CollabDoc> {
        CollabDoc::load_with_client_id(bytes, None)
    }

    /// [`CollabDoc::load`] with the yrs client id optionally pinned — see
    /// [`CollabDoc::blank`]. `None` is the production path.
    pub(crate) fn load_with_client_id(
        bytes: &[u8],
        client_id: Option<ClientID>,
    ) -> Result<CollabDoc> {
        CollabDoc::load_choosing(bytes, client_id, |_, _| ())
    }

    /// [`CollabDoc::load_with_client_id`] of bytes that can have something parked: without
    /// the deletions that wait for it ([`Spared`]), which come with the answer.
    pub(crate) fn load_sparing(
        bytes: &[u8],
        client_id: Option<ClientID>,
    ) -> Result<(CollabDoc, Spared)> {
        // What is parked is not known here, so any of it could be.
        let missing = Missing {
            replaces: |_, _| false,
            atom_marks: true,
        };
        let mut spared = Spared::default();
        let cdoc = CollabDoc::load_choosing(bytes, client_id, |txn, deletes| {
            spared = Spared::take_from(txn, deletes, &missing);
        })?;
        Ok((cdoc, spared))
    }

    fn load_choosing(
        bytes: &[u8],
        client_id: Option<ClientID>,
        choose: impl FnOnce(&TransactionMut, &mut IdSet),
    ) -> Result<CollabDoc> {
        let update = Update::decode_v1(bytes)?;
        let clocks_seen = crate::sync::clocks_inserted(&update);
        let (ydoc, outbox, overlay, epoch) = CollabDoc::blank(client_id);
        {
            let mut txn = ydoc.transact_mut_with(Origin::from(ENGINE_APPLY_ORIGIN));
            txn.apply_update_with(update, choose)?;
        }
        // Root handles first (each takes exclusive store access), then one read
        // transaction for both gates.
        let content = ydoc.get_or_insert_array(CONTENT);
        let meta = ydoc.get_or_insert_map(META);
        let (top_void, oversized) = {
            let txn = ydoc.transact();
            match meta.get(&txn, FORMAT) {
                Some(Out::Any(Any::String(tag))) if &*tag == FORMAT_TAG => {}
                other => {
                    return Err(CollabError::schema(format!(
                        "these CRDT bytes are not a rinch editor projection: expected \
                         `{META}.{FORMAT}` = `{FORMAT_TAG}`, found {other:?}"
                    )));
                }
            }
            // The model's read: a table too large to read joins as its placeholder,
            // as `to_doc` builds it, so a guest can join and delete it.
            let placeholders = placeholder_reads();
            for child in content.iter(&txn) {
                read_out_data(&txn, child)?;
            }
            (holds_void(&txn, &content), placeholders.finish())
        };
        let blank = (ydoc, outbox, overlay, epoch);
        let mut cdoc = CollabDoc::with(blank, content, (top_void, oversized));
        cdoc.clocks_seen = clocks_seen;
        Ok(cdoc)
    }

    /// Whether the content can be read, as [`CollabDoc::load`] judges it.
    pub(crate) fn reads(&self) -> bool {
        let txn = self.doc.transact();
        let _placeholders = placeholder_reads();
        (self.content.iter(&txn)).all(|child| read_out_data(&txn, child).is_ok())
    }

    /// How many transactions have changed the CRDT so far ([`CollabDoc::epoch`]).
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Relaxed)
    }

    /// Save the whole projection (for forking a peer): the complete document state as
    /// a v1 update, which [`CollabDoc::load`] reads back.
    pub fn save(&self) -> Vec<u8> {
        self.doc
            .transact()
            .encode_state_as_update_v1(&StateVector::default())
    }

    /// [`Self::to_doc`], with the identity of every **leaf block atom** of the
    /// document it reads (an `embed`, a `horizontal_rule`) — its CRDT block, in
    /// document order. `None` when one could not be told. What [`crate::remote`]
    /// compares to tell an atom whose attributes changed from a different atom that
    /// came to stand where it stood, and two equal atoms a peer swapped from the same
    /// two left alone.
    pub(crate) fn to_doc_with_atom_ids(
        &self,
        schema: &Schema,
    ) -> Result<(Node, Option<Vec<BlockId>>)> {
        self.to_doc_with_ids(schema, false)
            .map(|(doc, ids, _)| (doc, ids))
    }

    /// [`Self::to_doc_with_atom_ids`], with the identity of every **inline atom**
    /// too (an `image`, a `hard_break`: `crate::atoms`), in document order — `None`
    /// in the list for one whose char yrs cannot locate, and `None` for the list
    /// when the read's atoms could not be counted. What tells a picture whose
    /// attributes a peer changed from another picture at its place (node views C).
    pub(crate) fn to_doc_with_all_atom_ids(&self, schema: &Schema) -> Result<AllAtomIds> {
        self.to_doc_with_ids(schema, true)
    }

    fn to_doc_with_ids(&self, schema: &Schema, inline: bool) -> Result<AllAtomIds> {
        struct InlineRecording;
        impl Drop for InlineRecording {
            fn drop(&mut self) {
                INLINE_IDS.with(|ids| *ids.borrow_mut() = None);
            }
        }
        let inline_recording = inline.then(|| {
            INLINE_IDS.with(|ids| *ids.borrow_mut() = Some(Vec::new()));
            InlineRecording
        });
        let (doc, ids) = self.to_doc_with_block_ids(schema)?;
        let inline_ids = INLINE_IDS
            .with(|ids| ids.borrow_mut().take())
            .filter(|list| list.len() == crate::remote::inline_atoms(&doc));
        drop(inline_recording);
        Ok((doc, ids, inline_ids))
    }

    fn to_doc_with_block_ids(&self, schema: &Schema) -> Result<(Node, Option<Vec<BlockId>>)> {
        struct Recording;
        impl Drop for Recording {
            fn drop(&mut self) {
                ATOM_IDS.with(|ids| *ids.borrow_mut() = None);
            }
        }
        ATOM_IDS.with(|ids| *ids.borrow_mut() = Some(Ok(Vec::new())));
        let recording = Recording;
        let doc = self.to_doc(schema)?;
        let ids = ATOM_IDS
            .with(|ids| ids.borrow_mut().take())
            .and_then(|r| r.ok());
        drop(recording);
        Ok((doc, ids))
    }

    /// Rebuild the whole model document from the projection (the canonical, total
    /// read-back; both peers reconstruct identically, so equal CRDTs give equal docs).
    ///
    /// # The one exception to `model ≡ project(model)`
    ///
    /// A CRDT holding **zero** content blocks is a legitimate converged state (issue
    /// #192), but the editor schema requires at least one block, so there is no model that
    /// mirrors it. This returns the starter paragraph instead — an **unprojected** block:
    /// the document equality still holds (both sides are `doc(paragraph())`), but that
    /// paragraph has no CRDT content behind it. The exception is scoped to exactly that
    /// state and is cured by the next local edit, which
    /// [`CollabDoc::project_change`] projects wholesale rather than diffing against a
    /// CRDT that does not hold it.
    pub fn to_doc(&self, schema: &Schema) -> Result<Node> {
        let mut blocks = {
            // The model's read: a table past the read's budget is a placeholder here
            // (and in the join gate, nowhere else), and the tables read so are what
            // [`CollabDoc::oversized_tables`] answers from now on.
            let placeholders = placeholder_reads();
            let _overlay = overlay_scope(&self.overlay);
            let txn = self.doc.transact();
            let mut blocks = Vec::new();
            for (_, nd) in read_children(&txn, &self.content)? {
                blocks.push(build_node(schema, &nd)?);
            }
            *lock_oversized(&self.oversized) = placeholders.finish();
            blocks
        };
        if blocks.is_empty() {
            // An editor doc is never empty; mirror the starter empty paragraph. See the
            // exception documented on this method — this block is not in the CRDT, and
            // `project_change` knows it.
            let para = schema
                .branch("paragraph", Fragment::empty())
                .map_err(CollabError::from)?;
            blocks.push(para);
        }
        schema
            .branch(&schema.top_node, Fragment::from_children(blocks))
            .map_err(CollabError::from)
    }
}
