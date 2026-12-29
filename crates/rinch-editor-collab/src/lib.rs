//! # rinch-editor-collab
//!
//! Optional, **opt-in** collaborative-editing adapter for the Rinch editor, and the
//! **only** first-party home of a CRDT engine — [`yrs`] (Yjs) — in the workspace
//! (design §2/§8, issue #190). Gated behind the facade's `collaboration` feature so
//! default builds — desktop *and* web — link zero CRDT code. The crate itself is pure
//! model↔CRDT logic with no platform deps and is **wasm-compatible with no shims**, so
//! a Rust web editor view can reuse this *same* adapter rather than bridging to a
//! separate JS CRDT.
//!
//! The CRDT is *not* the document model — `rinch-editor-core` is. This crate projects
//! that pure model onto a yrs CRDT so concurrent edits converge, and rebuilds remote
//! CRDT changes back into editor [`Step`](rinch_editor_core::Step)s. The whole design
//! rests on one invariant:
//!
//! > **`model ≡ project(model)`** — every local step is projected onto the CRDT
//! > ([`CollabDoc::project_change`]); every remote CRDT change is rebuilt into the model
//! > ([`CollabSession::integrate_incremental`]). Convergence then follows from yrs's own
//! > convergence.
//!
//! **The one exception**, scoped exactly: a CRDT holding **zero** content blocks
//! projects to the *starter-paragraph* model, because the editor schema admits no empty
//! document. The two documents are still equal — [`CollabDoc::to_doc`] supplies that
//! paragraph — but it is not backed by CRDT content, so it is the one block
//! [`CollabDoc::project_change`] must insert rather than reconcile. Zero blocks is a
//! reachable converged state (two peers concurrently deleting different blocks, issue
//! #192), and it is self-healing: the next local edit projects the model wholesale and a
//! fully-backed equality is restored.
//!
//! ## Staged scope (design A22)
//!
//! The first milestone covers **flat text-blocks + marks** (`paragraph`/`heading`/
//! `code_block` with text + bold/italic/link/… marks), the **containers**
//! (`bullet_list`/`ordered_list`/`list_item` and `blockquote`, nested to any depth),
//! **tables** (spans included, any of the above in a cell),
//! **leaf block atoms** — a block-level node holding no content at all, such as the
//! `horizontal_rule` an author inserts as a scene break, which projects as a block
//! whose text is empty — and the **inline atoms** `image`/`hard_break`, each one
//! U+FFFC char of its block's text carrying a reserved `@atom` attribute. Anything
//! outside that — a task list, a table whose cells do not tile its grid —
//! is [`CollabError::Unsupported`]: the adapter **fails loud** rather than silently
//! dropping a change, because a silent drop is exactly the divergence class the editor
//! rewrite set out to kill.
//!
//! ## Quick start
//!
//! ```
//! use std::rc::Rc;
//! use rinch_editor_core::{EditorState, Schema, Fragment, default_plugins};
//! use rinch_editor_collab::CollabSession;
//!
//! let schema = Rc::new(Schema::starter_kit());
//! let para = schema.branch("paragraph", Fragment::from_node(schema.text("hi").unwrap())).unwrap();
//! let doc = schema.branch("doc", Fragment::from_node(para)).unwrap();
//! let state = EditorState::create(schema.clone(), doc, default_plugins());
//!
//! // Peer A starts a session and shares a snapshot.
//! let a = CollabSession::new(&state).unwrap();
//! let b = CollabSession::from_bytes(&a.snapshot()).unwrap();
//! # let _ = (&a, &b, &state);
//! ```

mod atom_cache;
mod atoms;
mod attr_value;
mod depth;
pub mod error;
mod mark_key;
pub mod parked;
pub mod plugin;
pub mod projection;
pub mod rebase;
pub mod remote;
pub mod session;
pub mod sync;

/// Test-only determinism seam (issue #214) — pinned yrs client ids so a fuzz trial
/// replays bit-for-bit. Behind the **`test-util`** feature, which only this crate's own
/// dev-dependency enables, because two live peers sharing a client id corrupt the shared
/// document. See the module docs.
#[cfg(feature = "test-util")]
pub mod testing;

// The local projection (`CollabDoc::project_transaction` / `project_change`) is wired in
// here as an inherent-impl module.
mod project;
mod steps;

// Deep-link anchors (`CollabDoc::sticky_index` / `sticky_index_with` / `resolve_sticky` /
// `locate_sticky`), also an inherent-impl
// module.
mod sticky;

// Tables: rows and columns with identities, cells keyed by them, and the deterministic
// read that keeps a converged table rectangular.
mod table;

/// `CollabSession` and `CollabDoc` must stay **`Send`**: a server holds a session across
/// an `.await`, so losing the bound breaks downstream consumers at their next upgrade —
/// as a compile error in *their* tree, which is the worst place to find out.
///
/// It has been lost once already. Moving the broadcast delta to an observer-fed outbox
/// (#190) introduced both an `Rc<RefCell<_>>` queue and a yrs observer held by the
/// document, which is only `Send` with yrs's `sync` feature. Hence the queue is an `Arc<Mutex<_>>` and that
/// feature is on — and hence this assertion, which stops the crate compiling if either
/// ever regresses.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<CollabDoc>();
    assert_send::<CollabSession>();
    assert_send::<Parked>();
};

pub use error::{CollabError, Result};
pub use parked::{NotResumed, Parked};
pub use plugin::{COLLAB_KEY, CollabPlugin, CollabState};
pub use projection::CollabDoc;
pub use rebase::rebase_steps;
pub use remote::{ORIGIN_REMOTE, RemoteCarry, build_remote_transaction};
pub use session::CollabSession;
pub use sticky::{StickyAssoc, StickyLocation};
pub use table::OversizedTable;
