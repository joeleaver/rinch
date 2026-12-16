//! The ambient context root and document: what code running right now
//! belongs to, and the guards and frames that set it.

use super::AMBIENT;
use crate::reactive::restore::{RestoreCell, Slot, restore_slot};

/// The context root currently in effect on this thread (`0` = the
/// thread-global fallback root).
pub fn current_context_root() -> u64 {
    AMBIENT.with(|a| a.root.get())
}

/// RAII guard returned by [`push_context_root`]; restores the previous root
/// when dropped.
pub struct ContextRootGuard {
    _restore: RestoreCell<AmbientRoot>,
}

restore_slot!(AmbientRoot: u64 = AMBIENT.root);

/// Make `root` the current context root until the returned guard drops.
///
/// Used by the framework around a mounted root's build (`RinchContext` mount),
/// effect re-runs, and event-handler dispatch so `create_context`/`use_context`
/// resolve that root's namespace. Closures that run with no root pushed
/// resolve the thread-global root `0`.
pub fn push_context_root(root: u64) -> ContextRootGuard {
    ContextRootGuard {
        _restore: RestoreCell::replace(root),
    }
}

/// The document whose events are being dispatched on this thread right now, or
/// `None` outside any dispatch (issue #139).
///
/// "Dispatched" is wider than the name (issue #295): the marker names the
/// document whose code is running, and a document's code also runs at its
/// **mount** (`RinchApp::mount_component` pushes it) and in every **effect or
/// memo** it owns. Those record the marker current at their creation and
/// re-enter it around each run, because the effect queue is thread-global — an
/// effect of document B woken by a write in document A's handler is flushed
/// inside A's dispatch, and must still answer B here.
///
/// Input state that lives in a process-lifetime thread-local — the pointer-capture
/// drag, and anything else a future arbiter parks there — reads this to answer
/// *whose event stream is this?*. Two live documents on one thread (two desktop
/// windows: the app and its DevTools panel; two embedded `RinchContext`s) each
/// pump their own events through the same thread-locals, so without a marker
/// document B's `MouseMove` drives — and its `MouseUp` commits — document A's
/// drag.
///
/// This is **not** [`current_context_root`]. That is a store namespace, and
/// desktop shells deliberately leave it at the thread-global root `0` for every
/// window, so it cannot tell two windows apart.
///
/// `None` means "no document is dispatching" and must be read as *permissive*:
/// state armed or queried outside any dispatch (a timer armed from `main`, a
/// menu callback, rinch-web's pointer stream after a press, which may cross
/// roots) belongs to nobody in particular and stays drivable by anybody.
/// Only two **`Some`** keys that differ mean "not yours".
///
/// A **timer, a parked continuation (an http completion), a closure queued
/// with `run_on_main_thread` and a `rinch-ws` callback** are their creator's
/// code too (issue #963): each records the marker current where it was armed,
/// queued or registered, and runs under it — so one armed inside a document's
/// dispatch, mount or effect answers that document here, however it is later
/// delivered, and one armed outside any document (or queued from a worker
/// thread) answers `None`.
pub fn current_dispatching_doc() -> Option<u64> {
    doc_identity(AMBIENT.with(|a| a.doc.get()))
}

/// The raw key of the document current right now (`0` for none): what a
/// signal write is counted against (#2798).
#[inline]
pub(crate) fn current_doc_raw() -> u64 {
    AMBIENT.try_with(|a| a.doc.get()).unwrap_or(0)
}

/// Read a raw `doc_key` as a document *identity*, or `None` when there is no
/// document yet (issue #139).
///
/// `0` is the "no document yet" sentinel — `RinchApp::doc_key` answers `0` before
/// its document is assigned, while
/// [`next_doc_key`](crate::dom::next_doc_key) starts at `1` — so it must never
/// become `Some(0)`: two pre-mount runtimes would then look like *one shared*
/// document, which is the mistake that made #134's first caret pass a silent
/// no-op.
///
/// The single home for that rule. Everything that scopes shared input state by
/// document ([`push_dispatching_doc`], and each runtime's own "what is my key"
/// helper) reads it through here, so the sentinel cannot be re-derived in one
/// place and drift in another.
#[must_use]
pub fn doc_identity(doc_key: u64) -> Option<u64> {
    (doc_key != 0).then_some(doc_key)
}

/// Whether shared input state owned by the document `owner` may be driven, read
/// or ended by the document `caller` (issue #139).
///
/// Permissive by construction: `None` on either side means "no document in
/// particular" — state armed or queried outside any dispatch (a timer armed
/// from `main`, a menu callback, rinch-web's pointer stream after a press)
/// belongs to nobody and stays usable by anybody. **Only two `Some` keys that differ**
/// are refused; anything stricter would wedge the state in its *own* document.
///
/// The single home for that rule, shared by the pointer-capture drag
/// (`ActiveDrag::is_foreign`) and the editor's drag-select anchor
/// (`rinch_editor_view::registry`).
#[must_use]
pub fn doc_matches(owner: Option<u64>, caller: Option<u64>) -> bool {
    !matches!((owner, caller), (Some(a), Some(b)) if a != b)
}

/// RAII guard returned by [`push_dispatching_doc`]; restores the previous
/// dispatching document when dropped.
///
/// `#[must_use]`: dropping it immediately (`push_dispatching_doc(k);` with no
/// binding) would silently mark nothing at all, and the resulting
/// mis-attribution is invisible until two documents share a thread.
#[must_use = "the marker is only live while the guard is held — bind it, e.g. `let _d = …`"]
pub struct DispatchDocGuard {
    _restore: RestoreCell<AmbientDoc>,
}

restore_slot!(AmbientDoc: u64 = AMBIENT.doc);

/// Mark `doc_key` as the document being dispatched until the returned guard
/// drops (issue #139).
///
/// Push this once at the top of a runtime's event entry point. It **must** be a
/// guard, not a set/clear pair: dispatch runs arbitrary user code — handlers,
/// effect flushes, layout — any of which can panic or return early, and a
/// leaked marker would mis-attribute every later event on the thread.
///
/// A `doc_key` of `0` pushes `None`, not `Some(0)` — see [`doc_identity`].
pub fn push_dispatching_doc(doc_key: u64) -> DispatchDocGuard {
    // Stored raw: `0` reads back as `None` through `doc_identity`.
    DispatchDocGuard {
        _restore: RestoreCell::replace(doc_key),
    }
}

/// RAII guard returned by [`enter_reactive_frame`]; restores both the root and
/// the document it displaced.
pub(crate) struct ReactiveFrameGuard {
    _restore: RestoreCell<AmbientFrame>,
}

/// The root and the document together: one TLS access each way, on the path
/// every effect run and memo recompute takes.
struct AmbientFrame;

impl Slot for AmbientFrame {
    type Value = (u64, u64);
    #[inline]
    fn swap((root, doc): (u64, u64)) -> (u64, u64) {
        AMBIENT.with(|a| (a.root.replace(root), a.doc.replace(doc)))
    }
    #[inline]
    fn put_back((root, doc): (u64, u64)) {
        let _ = AMBIENT.try_with(|a| {
            a.root.set(root);
            a.doc.set(doc);
        });
    }
}

/// The context root and the document current right now, read together in one
/// TLS access — what an effect or memo records at creation and later hands to
/// [`enter_reactive_frame`]. The document is the raw `doc_key` (`0` = none).
pub(crate) fn current_reactive_frame() -> (u64, u64) {
    AMBIENT.with(|a| {
        let doc = a.doc.get();
        // A document being disposed is no document to come back to: what
        // its disposal makes for later records none (`push_disposing_doc`).
        let doc = if doc == a.disposing.get() { 0 } else { doc };
        (a.root.get(), doc)
    })
}

/// RAII guard returned by [`push_disposing_doc`]; restores the dispatching
/// and disposing documents it displaced.
#[must_use = "the marker is only live while the guard is held — bind it, e.g. `let _d = …`"]
pub struct DisposingDocGuard {
    _restore: RestoreCell<AmbientDisposing>,
}

/// The dispatching and disposing documents together, swapped in one TLS
/// access.
struct AmbientDisposing;

impl Slot for AmbientDisposing {
    type Value = (u64, u64);
    #[inline]
    fn swap((doc, disposing): (u64, u64)) -> (u64, u64) {
        AMBIENT.with(|a| (a.doc.replace(doc), a.disposing.replace(disposing)))
    }
    #[inline]
    fn put_back((doc, disposing): (u64, u64)) {
        let _ = AMBIENT.try_with(|a| {
            a.doc.set(doc);
            a.disposing.set(disposing);
        });
    }
}

/// Mark `doc_key` as the document whose code runs **while it is disposed**,
/// until the guard drops (#2789, its review in #2794).
///
/// Code the disposal runs (an `on_cleanup`, a scope's last cleanup) is the
/// document's own code, so [`current_dispatching_doc`] answers it: a reader
/// of that document's window facts reads its own window's. But the document
/// is going, so nothing made then records it ([`CallbackFrame::current`]
/// answers none):
///
/// - An effect or a memo made inside the disposal records no document, and
///   its first run, which happens at once, already runs under none: a memo
///   over a window fact made in a cleanup and read there reads the thread's
///   facts (the main window's), not the closing window's.
/// - A timer or a parked callback made inside the disposal is owned by the
///   scope being disposed, so it is dropped with it and never runs. Only
///   work no scope owns, such as a [`queue_main_callback`] closure, runs
///   later, and it runs under no document, as it did before the disposal ran
///   as the document's code.
/// - So a registration made by code that runs later is nobody's. One the
///   cleanup makes directly, during the disposal (an app key, a dismiss
///   handler), is keyed to the dying document, as anything that reads
///   [`current_dispatching_doc`] there is; the document's sweep
///   ([`forget_doc`](crate::forget_doc)), which follows the disposal, takes
///   it out of a registry declared with [`doc_keyed!`](crate::doc_keyed!).
///
/// [`queue_main_callback`]: crate::reactive::queue_main_callback
pub fn push_disposing_doc(doc_key: u64) -> DisposingDocGuard {
    DisposingDocGuard {
        _restore: RestoreCell::replace((doc_key, doc_key)),
    }
}

/// Re-enter the context root and the document an effect or memo was created
/// under, until the guard drops — one TLS access each way.
///
/// The root is issue #136: `use_context`/`use_store` must resolve the same
/// namespace as at build time. The document is issue #295: the effect queue
/// is thread-global and drains under whichever document happens to be
/// dispatching, so an effect of document B woken by a write in document A's
/// handler must still answer B to [`current_dispatching_doc`]. `doc` is the
/// raw key [`current_reactive_frame`] captured at creation; `0` (no document)
/// is re-entered as `0` — "nobody's", never a borrowed document.
pub(crate) fn enter_reactive_frame(root: u64, doc: u64) -> ReactiveFrameGuard {
    ReactiveFrameGuard {
        _restore: RestoreCell::replace((root, doc)),
    }
}

/// The context root and the document a callback was registered under, to be
/// re-entered when it runs (issue #1032).
///
/// An effect or memo records both at creation and re-enters them around every
/// run. A callback the platform or the host fires later — a timer, a parked
/// continuation, a main-thread queue entry, a `rinch-ws` socket event, a menu,
/// tray or hotkey item, a notification, a registered focus target, an Android
/// sensor or activity result — is just as much its registrant's code, and is
/// fired from outside any dispatch, or from inside another document's (an
/// embedded `RinchContext`'s `update()` runs whatever is due). So such a
/// registry records `CallbackFrame::current()` beside the callback's owner and
/// runs the callback inside [`enter`](Self::enter):
///
/// - the **document** answers [`current_dispatching_doc`], so an interceptor
///   the callback registers or clears is that document's (#963's rule);
/// - the **root** is the store namespace [`use_store`](super::use_store)/
///   [`use_context`](super::use_context) resolve (#136), so a timer armed in
///   an embedded context reads that
///   context's stores.
///
/// Recorded outside any document and root it re-enters none — the
/// thread-global root and no document — wherever it is fired. It is two
/// integers, `Copy` and `Send`, so a closure queued from a worker thread can
/// carry one (that thread's, which is none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CallbackFrame {
    root: u64,
    /// Raw `doc_key`; `0` is no document (see [`doc_identity`]).
    doc: u64,
}

impl CallbackFrame {
    /// The context root and the document current on this thread right now.
    #[must_use]
    pub fn current() -> Self {
        let (root, doc) = current_reactive_frame();
        Self { root, doc }
    }

    /// This frame with its document replaced by `doc_key` — for a registry
    /// that knows the document its callback belongs to better than the
    /// ambient marker does (a focus target is registered on a node of a known
    /// document, possibly at a mount no dispatch marks).
    #[must_use]
    pub fn with_doc(self, doc_key: u64) -> Self {
        Self {
            doc: doc_key,
            ..self
        }
    }

    /// The recorded context root (`0` = the thread-global root).
    #[must_use]
    pub fn root(self) -> u64 {
        self.root
    }

    /// The recorded document, or `None` for none.
    #[must_use]
    pub fn doc(self) -> Option<u64> {
        doc_identity(self.doc)
    }

    /// Make this frame's root and document current until the guard drops.
    pub fn enter(self) -> CallbackFrameGuard {
        CallbackFrameGuard {
            _frame: enter_reactive_frame(self.root, self.doc),
        }
    }
}

/// RAII guard returned by [`CallbackFrame::enter`]; restores the root and the
/// document it displaced.
#[must_use = "the frame is only current while the guard is held — bind it, e.g. `let _f = …`"]
pub struct CallbackFrameGuard {
    _frame: ReactiveFrameGuard,
}
