//! The per-thread registry of connection callbacks: each connection's four
//! slots, who registered each one, and the dispatch that delivers an event to
//! them (pruning a callback whose component has unmounted, issues #183/#374).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;

use rinch_core::reactive::{Owner, current_owner, unowned};

use crate::{WsClose, WsError, WsEvent, WsMessage};

/// One registered callback plus the scope that registered it.
///
/// The owner is recorded per **slot**, not per connection. The four callbacks of
/// a connection are usually registered together off one `connect`, but they need
/// not be — a message list and a connection-status badge may each hold the same
/// handle — and a shared per-connection owner would let the live registration
/// keep the unmounted one's callback armed, which is exactly the panic this
/// guards against (issue #183).
pub(crate) struct Slot<T> {
    /// The scope that was rendering when this callback was registered, if any.
    ///
    /// `None` means registration happened outside any render (`main`, a timer, a
    /// detached callback) and the callback has app lifetime. `Some` that has
    /// since been disposed means the component is gone and [`invoke`] must prune
    /// rather than call. `Owner` is a `Weak`, so this keeps nothing alive.
    owner: Option<Owner>,
    /// The document whose code registered this callback (issue #963) and the
    /// context root it was registered in (issue #1032), re-entered around every
    /// call. Delivery is
    /// drained between events on native and comes straight from the socket on
    /// the web, so without it the callback ran under no document — or another
    /// embedded context's — and an interceptor it registered or cleared
    /// reached every document on the thread; and without the root it resolved
    /// the thread-global store namespace, not its embedded context's.
    frame: rinch_core::CallbackFrame,
    cb: Box<dyn FnMut(T)>,
}

impl<T> Slot<T> {
    /// Box a user callback together with the scope that is currently rendering.
    ///
    /// The owner is captured *here*, where the user's closure was created and
    /// where it captured its `Signal`s — not at [`connect`](crate::connect), which may well run
    /// from a different scope, or from none.
    fn new(cb: Box<dyn FnMut(T)>) -> Self {
        Self {
            owner: current_owner(),
            frame: rinch_core::CallbackFrame::current(),
            cb,
        }
    }

    /// Whether the component that registered this callback is gone.
    ///
    /// `false` for an ownerless registration, which has app lifetime.
    fn is_dead(&self) -> bool {
        self.owner.as_ref().is_some_and(|owner| !owner.is_alive())
    }
}

/// The set of callbacks registered for one connection. Stored main-thread-local
/// so the callbacks may be `!Send`. `on_open` is stored as `FnMut(())` purely so
/// every slot shares the generic [`invoke`] dispatch path.
#[derive(Default)]
pub(crate) struct Handlers {
    pub(crate) on_open: Option<Slot<()>>,
    pub(crate) on_message: Option<Slot<WsMessage>>,
    pub(crate) on_close: Option<Slot<WsClose>>,
    pub(crate) on_error: Option<Slot<WsError>>,
}

thread_local! {
    /// Callback sets keyed by connection id, on the main (UI) thread. Type-erased
    /// only by connection; kept thread-local (not global) so the callbacks may be
    /// `!Send`. Mirrors `rinch_core`'s parked-callback registry, but persistent:
    /// a WebSocket fires many events over its lifetime.
    pub(crate) static HANDLERS: RefCell<HashMap<u64, Handlers>> = RefCell::new(HashMap::new());
}

pub(crate) static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Deliver `event` to connection `id`'s callbacks. Called on the main thread —
/// directly on web, and via [`rinch_core::run_on_main_thread`] on native.
pub(crate) fn dispatch(id: u64, event: WsEvent) {
    match event {
        WsEvent::Open => invoke(id, (), |h| &mut h.on_open),
        WsEvent::Message(m) => invoke(id, m, |h| &mut h.on_message),
        WsEvent::Close(c) => invoke(id, c, |h| &mut h.on_close),
        WsEvent::Error(e) => invoke(id, e, |h| &mut h.on_error),
    }
}

/// Invoke one callback slot without holding the registry borrow across the call.
///
/// The callback is *taken out* of the registry (releasing the borrow), invoked,
/// then put back only if the entry still exists and the slot is still empty. This
/// makes re-entrancy safe: a callback may drop the [`WsHandle`](crate::WsHandle) (which re-enters
/// the registry to deregister) or register a replacement callback without a
/// double-borrow panic.
///
/// A callback whose registering component has since unmounted is **dropped here
/// and not put back** (issue #183). Running it would hand a disposed component's
/// state to the next frame, and a read of a freed
/// [`Signal`](rinch_core::Signal) panics; putting it back would leave the slot
/// armed and re-checked for every event the connection ever delivers. Dropping
/// on the first dead dispatch prunes the slot and releases what the callback
/// captured; [`sweep_dead`] then takes the connection's other dead slots with
/// it. The entry itself stays, because [`WsHandle::drop`](crate::WsHandle) is still
/// what removes it.
///
/// A live callback runs with its registering component as the **ambient owner**,
/// so a `Signal` it creates belongs to that component rather than to whatever
/// the event loop happened to be doing. An *ownerless* callback runs under
/// [`unowned`] for the same reason in reverse: it has app lifetime, so what it
/// allocates must not be handed to whatever scope the dispatch happens to be
/// nested inside.
fn invoke<T: 'static>(id: u64, arg: T, select: impl Fn(&mut Handlers) -> &mut Option<Slot<T>>) {
    let taken = HANDLERS.with(|h| h.borrow_mut().get_mut(&id).and_then(|hs| select(hs).take()));
    let Some(Slot {
        owner,
        frame,
        mut cb,
    }) = taken
    else {
        return;
    };

    if owner.as_ref().is_some_and(|owner| !owner.is_alive()) {
        // Worded like `rinch_core::main_thread::resume_main_callback`'s line for
        // the same prune: without it, a socket whose frames still arrive but
        // reach nothing after a route change says so nowhere (issue #374).
        tracing::debug!(
            "dropping socket callback on connection {}: the component that registered it was unmounted",
            id
        );
        // Dropped here, outside the borrow above, and deliberately NOT put back.
        drop(cb);
        sweep_dead(id);
        return;
    }

    // One reactive transaction per callback, like every event handler
    // (`rinch_core::batch`). On native this is already inside the main-thread
    // drain's batch and joins it; on the web `dispatch` is called straight from
    // the socket's JS callback, so this is the only one.
    //
    // It runs under the document that registered it (issue #963), in its
    // context root (issue #1032).
    {
        let _frame = frame.enter();
        match &owner {
            Some(owner) => rinch_core::batch(|| owner.run(|| cb(arg))),
            None => rinch_core::batch(|| unowned(|| cb(arg))),
        }
    }

    HANDLERS.with(|h| {
        if let Some(hs) = h.borrow_mut().get_mut(&id) {
            let slot = select(hs);
            if slot.is_none() {
                *slot = Some(Slot { owner, frame, cb });
            }
        }
    });
}

/// Drop every callback on connection `id` whose registering component is gone.
///
/// Each slot prunes itself when it is next dispatched, but a slot may never be
/// dispatched again — `on_open` has already fired, `on_error` never fires on a
/// healthy socket — so on a handle that outlives its component those callbacks
/// would hold what they captured for the life of the process. Called only from
/// the pruning branch of [`invoke`], so a healthy connection pays nothing.
fn sweep_dead(id: u64) {
    // Bound to a `let` that outlives the borrow: the callbacks being dropped are
    // user code whose `Drop` may re-enter the registry.
    let _dead = HANDLERS.with(|h| {
        h.borrow_mut().get_mut(&id).map(|hs| {
            (
                take_dead(&mut hs.on_open),
                take_dead(&mut hs.on_message),
                take_dead(&mut hs.on_close),
                take_dead(&mut hs.on_error),
            )
        })
    });
}

/// Take a slot out if the component that registered it is gone; leave it
/// otherwise. Returns the callback so the caller can drop it outside the borrow.
fn take_dead<T>(slot: &mut Option<Slot<T>>) -> Option<Slot<T>> {
    if slot.as_ref().is_some_and(Slot::is_dead) {
        slot.take()
    } else {
        None
    }
}

/// Install `cb` into the slot `select` picks out for connection `id`, recording
/// the scope that is currently rendering so [`invoke`] can tell whether it is
/// still alive.
///
/// A no-op if `id` is not registered — the handle was dropped, or the connection
/// failed before the callbacks were attached.
pub(crate) fn install<T: 'static>(
    id: u64,
    select: impl Fn(&mut Handlers) -> &mut Option<Slot<T>>,
    cb: Box<dyn FnMut(T)>,
) {
    // Built before the borrow, for two reasons. `Slot::new` captures the ambient
    // owner, which must be read where the user's closure was created; and the
    // callback being displaced is user code whose `Drop` may re-enter the
    // registry (dropping a `WsHandle`, say), which inside the `borrow_mut` would
    // be a `BorrowMutError`. `_displaced` outlives the borrow.
    let slot = Slot::new(cb);
    let _displaced = HANDLERS.with(|h| {
        h.borrow_mut()
            .get_mut(&id)
            .and_then(|hs| select(hs).replace(slot))
    });
}
