//! [`CollabError`] — the one error type for the collab adapter.
//!
//! The most important variant is [`CollabError::Unsupported`]: per design amendment
//! **A22**, the staged first-milestone scope is **flat text-blocks + marks**, the list
//! and quote containers, tables, **leaf block atoms** (a block-level node with no
//! content of its own, such as `horizontal_rule`) and the **inline atoms**
//! `image`/`hard_break`. When the adapter meets a model shape it cannot faithfully
//! project onto the CRDT (a nested block outside that scope, a ragged table, a
//! multi-block paste it cannot reduce), it
//! **fails loud** with `Unsupported` rather than
//! silently dropping the change. A silent drop would reintroduce the exact "the two
//! sides disagree" divergence class the editor rewrite set out to kill.

use thiserror::Error;

/// Why a collab projection / sync step failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CollabError {
    /// An underlying CRDT-engine operation failed (decoding an update or a state
    /// vector, integrating an update).
    #[error("crdt engine error: {0}")]
    Engine(String),

    /// The model shape is outside the staged first-milestone scope (nested blocks
    /// other than the list and quote containers and tables: task lists; a table whose
    /// cells do not tile its grid). **Fail-loud, never a
    /// silent drop** (design A22). Leaf block atoms such as `horizontal_rule` and the
    /// inline atoms `image`/`hard_break` are **in** scope and do not reach here.
    #[error("collab does not support this content yet: {0}")]
    Unsupported(String),

    /// A reconstructed model node failed schema validation, or a schema lookup the
    /// projection relied on was missing.
    #[error("schema/projection error: {0}")]
    Schema(String),

    /// The session integrated peer bytes that left the shared CRDT document
    /// **unprojectable, with nothing pending that could cure it** (issue #196). yrs
    /// has no rollback, so once such bytes are applied they cannot be un-applied, and
    /// the rebuild keeps failing until some future inbound bytes change the content.
    /// (A rebuild failure while updates are parked on *missing dependencies* is
    /// deliberately **not** this — the missing delta cures it, so it stays a
    /// transient `Engine`/`Schema`/`Unsupported` error.) The error is **sticky**:
    /// once a [`CollabSession`](crate::CollabSession) is poisoned, every
    /// convergence-relevant operation — `integrate_incremental` *and*
    /// `record_local`/`save_incremental`/`sync_diff`/`projected_doc` — fails with it,
    /// in **both** directions. A replica that cannot receive must not keep
    /// broadcasting as though it were converging: one-way silence is the divergence
    /// class this crate exists to kill. Inbound integration is still *attempted*, and
    /// an update that leaves the document rebuildable again clears the poison; the
    /// recovery in practice is a fresh session — detach (`stop_collaboration` at the
    /// handle level) and rejoin from a healthy peer's snapshot.
    #[error(
        "collab session poisoned — the shared CRDT is no longer projectable; stop and rejoin: {0}"
    )]
    SessionPoisoned(String),

    /// The shared document holds a table too large to read (one a peer grew past the
    /// read's budget, which the model shows as a one-cell placeholder). While it does,
    /// a session refuses **every** local change — outbound is frozen, inbound keeps
    /// integrating — because no diff against a placeholder can be trusted not to delete
    /// real content. An editor refuses the edits themselves, as a read-only one does
    /// (typing and commands answer `false`; the selection, the caret and copying still
    /// work), so nothing is kept to ship later and nothing is lost. It ends when the
    /// table is deleted through `CollabSession::delete_oversized_table` (by its id,
    /// listed by `CollabSession::oversized_tables`), or a peer deletes or shrinks it.
    /// The message names the table ids. A new variant of an exhaustive enum: a
    /// downstream `match` needs an arm for it.
    #[error(
        "collab outbound is frozen: the shared document holds a table too large to read ({0}); delete it to resume"
    )]
    OversizedTable(String),

    /// [`Parked::resume`](crate::Parked::resume) was handed bytes it cannot continue: the
    /// parked client's clock in them is behind the one it was parked at (they lack its
    /// last insertions, and writing on would reuse their ids; a delete does not advance
    /// the clock, so bytes lacking only a delete are not refused) or ahead of it (another
    /// replica wrote as it), or they hold updates waiting on edits they lack, which the
    /// clock cannot speak for (deletes waiting on items they lack count too). The
    /// message says which. A new variant of an
    /// exhaustive enum: a downstream `match` needs an arm for it.
    #[error("a parked collab session cannot resume from these bytes: {0}")]
    NotResumable(String),
}

impl CollabError {
    /// Construct an [`CollabError::Unsupported`] from a message.
    pub fn unsupported(msg: impl Into<String>) -> CollabError {
        CollabError::Unsupported(msg.into())
    }

    /// Construct a [`CollabError::Schema`] from a message.
    pub fn schema(msg: impl Into<String>) -> CollabError {
        CollabError::Schema(msg.into())
    }
}

impl From<yrs::encoding::read::Error> for CollabError {
    fn from(e: yrs::encoding::read::Error) -> CollabError {
        CollabError::Engine(format!("decode failed: {e}"))
    }
}

impl From<yrs::error::UpdateError> for CollabError {
    fn from(e: yrs::error::UpdateError) -> CollabError {
        CollabError::Engine(format!("update failed: {e}"))
    }
}

impl From<rinch_editor_core::EditorError> for CollabError {
    fn from(e: rinch_editor_core::EditorError) -> CollabError {
        CollabError::Schema(e.to_string())
    }
}

impl From<rinch_editor_core::StepError> for CollabError {
    fn from(e: rinch_editor_core::StepError) -> CollabError {
        CollabError::Schema(e.to_string())
    }
}

/// The crate's result alias.
pub type Result<T> = std::result::Result<T, CollabError>;
