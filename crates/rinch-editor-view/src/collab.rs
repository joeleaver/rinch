//! Real-time collaboration wiring for the desktop editor (the `collaboration`
//! feature, M9).
//!
//! The pure model↔CRDT adapter lives in
//! [`rinch-editor-collab`](rinch_editor_collab); this module is the thin seam that
//! drives it from an [`EditorHandle`](super::EditorHandle):
//!
//! * **outbound** — every *local* edit funnels through `EditorCore::commit`
//!   (`handle/editor_core.rs`), which projects the `before → after` change onto the CRDT
//!   ([`CollabSession::record_local`](rinch_editor_collab::CollabSession::record_local))
//!   and puts the resulting delta in this bridge's [`Outbox`]. The editor's borrow
//!   guard hands it to the app's `outbound` sink once the borrow is released.
//! * **inbound** — a peer's delta arrives via
//!   [`EditorHandle::collab_receive`](super::EditorHandle::collab_receive), which
//!   merges it into the CRDT, rebuilds the model from the *converged* CRDT, and
//!   re-projects the host. A remote integration is applied as a non-undoable,
//!   remote-origin transaction and is **not** re-broadcast (it is already shared).
//!
//! The transport itself is left to the caller (design §2: "transport is the app's
//! concern"). The seam is a pair of closures/calls: `outbound` carries bytes out,
//! and each platform runtime's `post_remote_delta` carries bytes back in from any
//! thread. The in-process loopback in `examples/collab-editor-demo` wires two
//! handles to each other directly; a network transport forwards the same bytes over
//! a socket / data channel.
//!
//! This driver uses **immediate projection + converged rebuild**, so it deliberately
//! does *not* add [`CollabPlugin`](rinch_editor_collab::CollabPlugin) to the editor's
//! plugins — the version/unconfirmed-steps bookkeeping that plugin folds is only
//! meaningful for a future throttled / rebase-based driver.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use rinch_core::attempt::attempt;
use rinch_core::reactive::untracked_handler;
use rinch_editor_collab::{CollabError, CollabSession};

/// The collaboration state attached to one editor: its CRDT session plus the sink
/// that carries outbound deltas to peers.
pub(super) struct CollabBridge {
    /// This editor's model↔CRDT projection and sync lifecycle.
    pub(super) session: CollabSession,
    /// The deltas of *local* edits on their way to the app's `outbound` sink.
    /// Shared, so that a sink that ends the collaboration still gets what was
    /// recorded before it did.
    pub(super) outbox: Rc<Outbox>,
    /// The last projection error. Per design A22 the staged scope is flat
    /// text-blocks + marks; an edit outside it fails loud rather than silently
    /// diverging. Surfaced (and cleared) via
    /// [`EditorHandle::collab_take_error`](super::EditorHandle::collab_take_error).
    pub(super) last_error: Option<CollabError>,
}

impl CollabBridge {
    /// Attach `session` with the given outbound delta sink.
    pub(super) fn new(session: CollabSession, outbound: Box<dyn Fn(Vec<u8>)>) -> CollabBridge {
        CollabBridge {
            session,
            outbox: Rc::new(Outbox {
                sink: outbound,
                waiting: RefCell::default(),
                sending: Cell::new(false),
            }),
            last_error: None,
        }
    }
}

/// Local deltas waiting for the app's `outbound` sink, and the sink.
///
/// The sink is app code: it may hand the delta straight to another editor of the
/// page, whose repaint and callbacks read this one, or edit this one itself (issue
/// #3999). So a delta is only queued while the editor is borrowed, and sent by the
/// guard's drop. A delta recorded while the sink runs waits for it to return: each
/// goes out once, in the order the edits were made.
///
/// A sink that **panics** has had its delta: it is not handed over again (the sink
/// may have passed it on before it failed, and one that always fails would stop the
/// editor for good). What was queued behind it goes out at the end of the next
/// mutable borrow.
pub(super) struct Outbox {
    sink: Box<dyn Fn(Vec<u8>)>,
    waiting: RefCell<VecDeque<Vec<u8>>>,
    /// Whether the sink is on the stack. Cleared after [`attempt`], which comes back
    /// however the sink ends: a `Drop` would not run after a panic on `wasm32`.
    sending: Cell<bool>,
}

impl Outbox {
    /// Queue `delta`.
    pub(super) fn push(&self, delta: Vec<u8>) {
        self.waiting.borrow_mut().push_back(delta);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.waiting.borrow().is_empty()
    }

    /// Whether the sink is running: what is queued now is sent when it returns.
    pub(super) fn is_sending(&self) -> bool {
        self.sending.get()
    }

    /// Hand the sink every waiting delta, and those queued meanwhile. Called with no
    /// borrow of the editor held; does nothing inside the sink. The sink runs
    /// untracked (#948): it is inside whatever effect made the edit.
    pub(super) fn send(&self) {
        if self.sending.replace(true) {
            return;
        }
        while let Some(delta) = self.next() {
            let sent = untracked_handler(|| attempt(|| (self.sink)(delta)));
            if let Err(cut) = sent {
                self.sending.set(false);
                cut.resume();
            }
        }
        self.sending.set(false);
    }

    /// The next delta, taken out with the queue released again.
    fn next(&self) -> Option<Vec<u8>> {
        self.waiting.borrow_mut().pop_front()
    }
}
