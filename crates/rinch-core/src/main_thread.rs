//! Main-thread callback parking + resumption.
//!
//! This is the one concurrency primitive every off-the-main-thread rinch API
//! needs: **park a `!Send` continuation on the main (UI) thread, do work
//! off-thread, then resume that continuation *by id* on the main thread with a
//! `Send` payload.** Only the id ([`MainCallbackId`], a `u64`) and the payload
//! cross the thread boundary; the callback itself — which typically captures
//! `!Send` UI state (`Rc`, [`Signal`](crate::Signal), an editor handle) — never
//! leaves the thread it was parked on and so needn't be `Send`.
//!
//! It is the shared substrate under [`set_timeout`](crate::set_timeout) (payload
//! `()`) and `rinch-http`'s asynchronous `fetch` (payload `Result<Response, _>`):
//! a background thread computes the `Send` result, hops back onto the main thread
//! via [`run_on_main_thread`](crate::run_on_main_thread), and calls
//! [`resume_main_callback`].
//!
//! ```ignore
//! // Park the (!Send) continuation on the main thread; keep the id.
//! let id = park_main_callback::<String>(move |body| label.set(body));
//! std::thread::spawn(move || {
//!     let body = fetch_blocking();               // off-thread work -> Send payload
//!     run_on_main_thread(move || resume_main_callback(id, body));
//! });
//! ```

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::reactive::is_main_thread;
use crate::worker_loop::Home;

/// A parked continuation, plus the scope that parked it.
struct Parked {
    /// The scope being rendered when this callback was parked, if any.
    ///
    /// `None` means it was parked outside any render — from `main`, a timer, a
    /// detached callback — and has app lifetime. `Some` that has since been
    /// disposed means the component is gone and the callback must not run.
    /// `Owner` is a `Weak`, so this keeps nothing alive.
    owner: Option<crate::reactive::Owner>,
    /// The document whose code parked this callback (issue #963) and the
    /// context root it was parked in (issue #1032), re-entered around the
    /// resume. A resume is driven
    /// from outside any event dispatch — a timer fire, an http completion
    /// drained between events, or another embedded context's `update()` — so
    /// without it the continuation ran under no document, or a borrowed one,
    /// and an interceptor it registered or cleared reached every document on
    /// the thread; and without the root it resolved the thread-global store
    /// namespace, not its embedded context's. Parked outside any document, it
    /// re-enters none.
    frame: crate::context::CallbackFrame,
    /// Type-erased `Box<dyn FnOnce(T)>` for the caller's own payload type `T`,
    /// downcast back on resume.
    callback: Box<dyn Any>,
}

thread_local! {
    /// Callbacks parked by [`park_main_callback`], keyed by id, on the thread that
    /// parked them (the main/UI thread). Keeping them thread-local (not global) is
    /// what lets the callback be `!Send`.
    static PARKED: RefCell<HashMap<u64, Parked>> = RefCell::new(HashMap::new());
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// An id for a callback parked with [`park_main_callback`].
///
/// `Copy`/`Send`, so it can travel to a worker thread that later resumes the
/// callback on the main thread. Pass it to [`resume_main_callback`] to run the
/// callback, or [`cancel_main_callback`] to drop it unrun.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct MainCallbackId(u64);

impl MainCallbackId {
    /// The raw id, for backends that must round-trip it through a plain integer —
    /// e.g. a `fn(u64, u32)` timer scheduler, or a JS `setTimeout` shim that can
    /// only carry a number.
    pub fn raw(self) -> u64 {
        self.0
    }

    /// Reconstruct an id from its raw value (see [`raw`](Self::raw)).
    pub fn from_raw(id: u64) -> Self {
        MainCallbackId(id)
    }
}

/// Park a callback on the current (main/UI) thread, returning its id.
///
/// The callback is stored on this thread and invoked here by
/// [`resume_main_callback`], so it need not be `Send` and may freely capture
/// `!Send` UI state. `T` is the payload type a later `resume_main_callback::<T>`
/// will deliver.
///
/// Must be called on the main thread: [`resume_main_callback`] looks the callback
/// up in *its* thread's registry, so a callback parked off-main could never be
/// resumed (debug-asserted). So on a native worker's thread, unless a
/// `RinchContext` made there drains it: a debug build panics, a release build logs
/// an error once.
///
/// # Cancelled when the component that parked it unmounts
///
/// A callback parked **during a render** is tied to the scope being built: if
/// that scope is disposed before the callback resumes, [`resume_main_callback`]
/// drops it unrun.
///
/// That is the flip side of the `!Send` capture this whole module exists for —
/// the continuation holds UI state, and disposing a scope frees the signals it
/// holds (issue #141), so resuming afterwards would panic on the first read.
/// Cancelling is also what the caller almost always means: there is no UI left
/// to update.
///
/// The check happens at resume rather than through a cleanup registered on the
/// scope, deliberately: a debounce parks a fresh callback on *every keystroke*,
/// and one cleanup per park would grow without bound for as long as the
/// component lives. Pruning at resume costs nothing and matches how the poll and
/// bounds registries already derive their lifetime from what they drive.
///
/// Park outside any render — or wrap in [`unowned`](crate::reactive::unowned) —
/// for a continuation that must survive its component, such as a save-on-close
/// flush:
///
/// ```ignore
/// rinch_core::reactive::unowned(|| set_timeout(500, move || flush_to_disk()));
/// ```
pub fn park_main_callback<T: 'static>(cb: impl FnOnce(T) + 'static) -> MainCallbackId {
    crate::task::report_unanswered_in_worker();
    debug_assert!(
        is_main_thread(),
        "park_main_callback must be called on the main thread; a callback parked \
         off-main can never be resumed (resume runs on the main thread)."
    );
    park_here(cb)
}

/// A callback parked by [`park_answer`], for the thread that does the work to
/// answer.
#[doc(hidden)]
pub struct Answer<T> {
    id: MainCallbackId,
    home: Home,
    _payload: std::marker::PhantomData<fn(T)>,
}

/// [`park_main_callback`] for one answer from another thread, which comes back to
/// this one: an interface thread, or a native `rinch::worker`'s, whose loop runs
/// the callback between messages (#3908). For `rinch-http`.
#[doc(hidden)]
pub fn park_answer<T: Send + 'static>(cb: impl FnOnce(T) + 'static) -> Answer<T> {
    let home = Home::current();
    let id = if home.is_worker() {
        park_here(cb)
    } else {
        park_main_callback(cb)
    };
    Answer {
        id,
        home,
        _payload: std::marker::PhantomData,
    }
}

impl<T: Send + 'static> Answer<T> {
    /// Resume the callback with `payload`, on the thread that parked it. Nothing
    /// happens when that thread or its worker has ended.
    pub fn send(self, payload: T) {
        let id = self.id;
        self.home.run(move || resume_main_callback(id, payload));
    }
}

/// [`park_main_callback`] on whatever thread this is: for what comes back to the
/// thread that parked it, a worker's included (a timer, a [`park_answer`]).
pub(crate) fn park_here<T: 'static>(cb: impl FnOnce(T) + 'static) -> MainCallbackId {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let boxed: Box<dyn FnOnce(T)> = Box::new(cb);
    let parked = Parked {
        owner: crate::reactive::current_owner(),
        frame: crate::context::CallbackFrame::current(),
        callback: Box::new(boxed),
    };
    PARKED.with(|p| p.borrow_mut().insert(id, parked));
    MainCallbackId(id)
}

/// The ids parked on this thread, oldest first.
pub(crate) fn parked() -> Vec<u64> {
    let mut ids: Vec<u64> = PARKED.with(|p| p.borrow().keys().copied().collect());
    ids.sort_unstable();
    ids
}

/// Resume the callback parked under `id`, passing it `payload`.
///
/// A no-op if the id was already resumed or [`cancelled`](cancel_main_callback),
/// so it is safe to resume at-most-once even if a platform wake races a cancel.
/// The callback is removed from the registry *before* it runs, so it may re-park a
/// fresh callback without re-entrancy trouble.
///
/// Also a no-op if the component that parked the callback has since been
/// unmounted — see [`park_main_callback`].
///
/// The callback runs under the **document** that parked it (issue #963), as an
/// effect runs under the document that created it (#295): see
/// [`current_dispatching_doc`](crate::current_dispatching_doc); and in the
/// **context root** it was parked in (issue #1032), as an effect does (#136),
/// so a timer armed in an embedded `RinchContext` resolves that context's
/// stores. A callback parked outside any document runs under none, at the
/// thread-global root, wherever it is resumed.
///
/// The callback runs with that component
/// as the ambient owner, so anything it allocates belongs to the component
/// rather than to whatever the event loop happened to be doing. A callback
/// parked outside any render runs under [`unowned`](crate::reactive::unowned)
/// for the same reason in reverse: it has app lifetime, so what it allocates
/// must not land on whatever owner this resume happens to be nested inside.
///
/// Call on the main thread. `T` must match the type used at [`park_main_callback`];
/// a mismatch is a programming error (debug-asserted, ignored in release).
pub fn resume_main_callback<T: 'static>(id: MainCallbackId, payload: T) {
    let entry = PARKED.with(|p| p.borrow_mut().remove(&id.0));
    let Some(entry) = entry else { return };

    if entry.owner.as_ref().is_some_and(|owner| !owner.is_alive()) {
        tracing::debug!(
            "dropping parked callback {}: the component that parked it was unmounted",
            id.0
        );
        // Dropped here, outside the registry borrow above.
        drop(entry);
        return;
    }

    let Ok(cb) = entry.callback.downcast::<Box<dyn FnOnce(T)>>() else {
        debug_assert!(
            false,
            "resume_main_callback: payload type does not match the parked callback"
        );
        return;
    };
    let _frame = entry.frame.enter();
    match entry.owner {
        Some(owner) => owner.run(move || (*cb)(payload)),
        // Not bare: the owner stack is not an ancestor chain, so a resume nested
        // inside another owner's `run` would hand this app-lifetime callback's
        // allocations to that unrelated scope (issue #374).
        None => crate::reactive::unowned(move || (*cb)(payload)),
    }
}

/// Drop the callback parked under `id` without running it.
///
/// Idempotent, and harmless after the callback has already run (or was never
/// parked).
pub fn cancel_main_callback(id: MainCallbackId) {
    // Taken out first: the callback closes over arbitrary user state whose
    // `Drop` may itself park or cancel a callback, and dropping it inside the
    // `borrow_mut` would make that a `BorrowMutError`.
    //
    // `try_with`: a cancel can come from a `Drop` at thread exit, after this
    // registry is gone — a `spawn_local` task still waiting on a `sleep` when the
    // thread ends (issue #1767). Nothing is parked then, and panicking in a TLS
    // destructor aborts the process.
    let entry = PARKED
        .try_with(|p| p.borrow_mut().remove(&id.0))
        .ok()
        .flatten();
    drop(entry);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn park_resume_delivers_payload_once() {
        let seen = Rc::new(Cell::new(0u32));
        // `Rc` capture — the whole point of parking main-thread-side; this would
        // not compile if the callback were required to be `Send`.
        let s = seen.clone();
        let id = park_main_callback::<u32>(move |n| s.set(s.get() + n));

        resume_main_callback(id, 5u32);
        assert_eq!(seen.get(), 5, "callback runs with its payload");

        // One-shot: a second resume finds nothing parked and no-ops.
        resume_main_callback(id, 100u32);
        assert_eq!(seen.get(), 5, "callback is at-most-once");
    }

    #[test]
    fn cancel_prevents_the_callback() {
        let ran = Rc::new(Cell::new(false));
        let r = ran.clone();
        let id = park_main_callback::<()>(move |()| r.set(true));

        cancel_main_callback(id);
        resume_main_callback(id, ());
        assert!(!ran.get(), "cancelled callback must not run");

        // Cancelling again (or after a run) is a harmless no-op.
        cancel_main_callback(id);
    }

    /// A continuation parked during a render is dropped unrun once the
    /// component that parked it is unmounted (issue #141).
    ///
    /// Without this, the idiomatic `set_timeout(500, move || label.set(fmt(count.get())))`
    /// panics on the read when the component unmounts before the deadline —
    /// disposal has freed `count` by then.
    #[test]
    fn a_callback_parked_during_a_render_is_dropped_when_its_scope_is_disposed() {
        use crate::reactive::{Scope, Signal};

        let ran = Rc::new(Cell::new(false));
        let scope = Scope::new();

        let r = ran.clone();
        let id = scope.run(|| {
            let owned = Signal::new(7);
            park_main_callback::<()>(move |()| {
                // Would panic on a freed signal if this were allowed to run.
                let _ = owned.get();
                r.set(true);
            })
        });

        scope.dispose();
        resume_main_callback(id, ());

        assert!(
            !ran.get(),
            "a parked continuation must not outlive the component that parked it"
        );
    }

    /// The escape hatch, and the non-breaking half: parked outside any render —
    /// or under `unowned` — the callback keeps app lifetime.
    #[test]
    fn a_callback_parked_outside_a_render_still_resumes() {
        use crate::reactive::{Scope, unowned};

        // No ambient owner at all.
        let ran = Rc::new(Cell::new(false));
        let r = ran.clone();
        let id = park_main_callback::<()>(move |()| r.set(true));
        resume_main_callback(id, ());
        assert!(ran.get(), "an ownerless callback resumes normally");

        // Explicitly opted out from inside a render.
        let escaped = Rc::new(Cell::new(false));
        let scope = Scope::new();
        let e = escaped.clone();
        let id = scope.run(|| unowned(|| park_main_callback::<()>(move |()| e.set(true))));

        scope.dispose();
        resume_main_callback(id, ());

        assert!(
            escaped.get(),
            "`unowned` must detach the callback from the render that parked it"
        );
    }

    /// An ownerless continuation resumed from *inside* a live one must not
    /// allocate under the live one's scope (issue #374, the #373 fix applied to
    /// this registry). The owner stack is not an ancestor chain: running the
    /// ownerless callback bare lets the `Signal` it creates land on whatever
    /// owner the dispatch happens to be nested inside — freed, and panicking on
    /// the next read, once that unrelated component unmounts.
    #[test]
    fn an_ownerless_callback_resumed_inside_a_live_one_does_not_allocate_under_it() {
        use crate::reactive::{Scope, Signal};

        // Parked from `main`: app lifetime. Creates a signal the app keeps.
        let kept: Rc<Cell<Option<Signal<u32>>>> = Rc::new(Cell::new(None));
        let k = kept.clone();
        let ownerless = park_main_callback::<()>(move |()| k.set(Some(Signal::new(41))));

        // Parked during a render: owned by `component`. Its body synchronously
        // drives the ownerless resume, so that resume is nested in `owner.run`.
        let component = Scope::new();
        let owned = component
            .run(|| park_main_callback::<()>(move |()| resume_main_callback(ownerless, ())));

        let before = component.owned_counts().signals;
        resume_main_callback(owned, ());
        assert_eq!(
            component.owned_counts().signals,
            before,
            "the ownerless callback's signal must not be attributed to the \
             component whose callback happened to resume it"
        );

        component.dispose();
        let signal = kept.get().expect("the ownerless callback ran");
        assert_eq!(
            signal.get(),
            41,
            "an app-lifetime signal must survive an unrelated component unmounting"
        );
    }

    /// A parked continuation runs under the document that parked it (issue
    /// #963), not under whichever document — or none — happens to be current
    /// when it resumes. Resumed here from inside document 2, off the fixed point
    /// where "inherit" and "record" agree: a callback parked in document 1 must
    /// answer 1, and one parked outside any document must answer none, not 2.
    #[test]
    fn a_parked_callback_resumes_under_the_document_that_parked_it() {
        use crate::context::{current_dispatching_doc, push_dispatching_doc};

        let seen: Rc<RefCell<Vec<Option<u64>>>> = Rc::new(RefCell::new(Vec::new()));
        let ids: Vec<MainCallbackId> = [1u64, 0]
            .into_iter()
            .map(|doc| {
                let _parker = push_dispatching_doc(doc);
                let s = seen.clone();
                park_main_callback::<()>(move |()| s.borrow_mut().push(current_dispatching_doc()))
            })
            .collect();
        {
            let _resumer = push_dispatching_doc(2);
            for id in ids {
                resume_main_callback(id, ());
            }
            assert_eq!(
                current_dispatching_doc(),
                Some(2),
                "the resumer's document is restored after each callback"
            );
        }
        assert_eq!(*seen.borrow(), [Some(1), None]);
    }

    /// A parked continuation re-enters the **context root** it was parked in
    /// as well as the document (issue #1032), as an effect does (#136): a timer
    /// or http completion armed inside an embedded `RinchContext` must resolve
    /// that context's stores, whichever context's `update()` resumes it.
    /// Resumed from inside root 4 / document 2, off the fixed point where
    /// "inherit" and "record" agree; one parked at the thread-global root
    /// resumes there, not in root 4.
    #[test]
    fn a_parked_callback_resumes_in_the_context_root_that_parked_it() {
        type Seen = Rc<RefCell<Vec<(u64, Option<u64>)>>>;
        use crate::context::{
            current_context_root, current_dispatching_doc, push_context_root, push_dispatching_doc,
        };

        let seen: Seen = Rc::new(RefCell::new(Vec::new()));
        let ids: Vec<MainCallbackId> = [(9u64, 1u64), (0, 0)]
            .into_iter()
            .map(|(root, doc)| {
                let _root = push_context_root(root);
                let _doc = push_dispatching_doc(doc);
                let s = seen.clone();
                park_main_callback::<()>(move |()| {
                    s.borrow_mut()
                        .push((current_context_root(), current_dispatching_doc()))
                })
            })
            .collect();
        {
            let _root = push_context_root(4);
            let _doc = push_dispatching_doc(2);
            for id in ids {
                resume_main_callback(id, ());
            }
            assert_eq!(
                (current_context_root(), current_dispatching_doc()),
                (4, Some(2)),
                "the resumer's root and document are restored after each callback"
            );
        }
        assert_eq!(*seen.borrow(), [(9, Some(1)), (0, None)]);
    }

    #[test]
    fn ids_are_distinct_and_independent() {
        let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
        let l1 = log.clone();
        let a = park_main_callback::<()>(move |()| l1.borrow_mut().push("a"));
        let l2 = log.clone();
        let b = park_main_callback::<()>(move |()| l2.borrow_mut().push("b"));
        assert_ne!(a, b);

        // Resume out of order; each id maps to exactly its own callback.
        resume_main_callback(b, ());
        resume_main_callback(a, ());
        assert_eq!(*log.borrow(), vec!["b", "a"]);
    }
}
