//! Queueing a closure for an interface thread, and running what was queued.
//!
//! A queued closure's thread is settled when it is queued (#3895), not when
//! something drains it:
//!
//! - one sent to a named thread (a [`HostThread`](crate::HostThread), a
//!   [`Signal::send`](crate::Signal::send)) is for that thread;
//! - one an interface thread queues is for itself;
//! - one a native `rinch::worker`'s thread queues is for the interface thread
//!   that made the worker (#3908), unless it has become one itself;
//! - one any other thread queues is for the main interface thread.

use std::sync::atomic::{AtomicBool, Ordering};

use super::super::batch;
use super::inbox::{self, Entry};
use super::{
    QUEUE_THREAD, current_host_serial, current_thread_tag, host_wake, is_host_thread, is_main_host,
    is_main_thread, main_host,
};
use crate::HostThread;
use crate::fn_slot::FnSlot;

/// Dispatcher function for sending closures to the main interface thread.
type DispatchFn = fn(Box<dyn FnOnce() + Send>);

static CROSS_THREAD_DISPATCHER: FnSlot<DispatchFn> = FnSlot::new();

/// Register the function that hands a closure to the main interface thread.
///
/// Called by the host that owns the process at startup. The dispatcher queues
/// the closure ([`queue_main_callback`]) and wakes the main thread's event
/// loop. It is only for that thread: what is for another interface thread goes
/// straight to that thread's queue and calls its
/// [wakers](super::add_host_waker), and never disturbs the main one (#3895).
pub fn set_cross_thread_dispatcher(dispatcher: fn(Box<dyn FnOnce() + Send>)) {
    CROSS_THREAD_DISPATCHER.set(Some(dispatcher));
}

/// Register `dispatcher`, but only if no dispatcher is registered yet.
///
/// [`set_cross_thread_dispatcher`] is last-wins, which is what a host owning the
/// process wants: the desktop shell's dispatcher also wakes its winit event
/// loop, and it must win. An embedded context arms cross-thread dispatch through
/// this door instead, so creating one inside a desktop app cannot displace the
/// runtime's waking dispatcher with a queue-only one. Either way both push with
/// [`queue_main_callback`], so whichever dispatcher is installed, the main
/// thread's drain sees every closure.
pub fn set_cross_thread_dispatcher_if_unset(dispatcher: fn(Box<dyn FnOnce() + Send>)) {
    CROSS_THREAD_DISPATCHER.set_if_unset(dispatcher);
}

/// Where a closure is queued.
#[derive(Clone, Copy)]
enum Target {
    /// The interface thread with this tag, while it has this serial (`0`:
    /// whichever thread holds the tag).
    Host { tag: u32, serial: u64 },
    /// The main interface thread, or while there is none, whichever interface
    /// thread drains first.
    Main,
}

impl Target {
    /// `owner` names a thread, or (`0`) the closure names none: then it is for
    /// this thread if this is an interface thread, for the one that made the
    /// worker on a `rinch::worker`'s thread, else for the main one.
    fn of(owner: u32, serial: u64) -> Self {
        if owner != 0 {
            return Self::Host { tag: owner, serial };
        }
        match current_thread_tag() {
            tag if tag != 0 && is_host_thread() => Self::Host {
                tag,
                serial: current_host_serial(),
            },
            _ => match crate::worker_loop::maker().map_or((0, 0), HostThread::route) {
                (0, _) => Self::Main,
                (tag, serial) => Self::Host { tag, serial },
            },
        }
    }

    /// Whether the cross-thread dispatcher is what reaches it.
    fn is_main(self) -> bool {
        match self {
            Self::Main => true,
            Self::Host { tag, serial: 0 } => main_host().is_some_and(|(main, _)| main == tag),
            Self::Host { tag, serial } => is_main_host(tag, serial),
        }
    }
}

/// Push `entry` for `target`, and wake whoever drains it. Answers whether that
/// queue was empty.
fn push(target: Target, frame: crate::context::CallbackFrame, f: Box<dyn FnOnce() + Send>) -> bool {
    match target {
        Target::Host { tag, serial } => match inbox::push(tag, Entry::new(serial, frame, f)) {
            Ok(was_empty) => {
                host_wake::pushed(tag);
                was_empty
            }
            Err(refused) => {
                // The host it was for has ended: its signals and parked
                // callbacks are gone, and another thread may hold its tag now.
                tracing::warn!(
                    "rinch: a closure sent to a host thread that has ended (a RinchContext's \
                     thread, or a TestApp's test thread?) was dropped unrun (#3201)"
                );
                drop(refused);
                false
            }
        },
        Target::Main => {
            let mut entry = Entry::new(0, frame, f);
            loop {
                let (tag, serial) = main_host().unwrap_or((0, 0));
                entry.serial = if tag == 0 { 0 } else { serial };
                match inbox::push(tag, entry) {
                    Ok(was_empty) => {
                        host_wake::pushed(tag);
                        return was_empty;
                    }
                    // That thread ended since: it gave up the role first, so
                    // looking again finds another or none.
                    Err(refused) => entry = refused,
                }
            }
        }
    }
}

/// Push `f` onto the queue of the interface thread it is for.
///
/// Returns `true` if that queue was empty before the push. No host keys its wake
/// on it any more: a desktop paint can drain the wake it asked for without
/// running the queue (issue #1540), so the shell asks for a coalesced
/// `ReRender` on every push instead. A host with nothing to wake (an embedded
/// context, whose game loop is already turning) ignores it.
///
/// `f` will run under the document current **here**, on the thread that queues
/// it (issue #963): the document whose code queued it, and none for a closure
/// queued from a worker thread, which is no document's code. The drain runs
/// between events, or inside another embedded context's `update()`, so without
/// this a closure queued by one document's handler ran under no document or a
/// borrowed one. It also runs in the **context root** current here (issue
/// #1032), so a closure queued by an embedded `RinchContext`'s code resolves
/// that context's stores, as an effect does (#136); one queued from a worker
/// thread runs at the thread-global root.
///
/// Which thread runs it is settled here (issues #2778, #3895): this thread when
/// it is an [interface thread](crate::mark_host_thread), else the main one
/// ([`register_main_thread`](crate::register_main_thread)). While there is no
/// main one it waits for the next, or for any other interface thread's drain.
/// Inside a cross-thread dispatcher, a closure sent to a named thread keeps
/// that thread; when it has ended, `f` is dropped here unrun, with a warning
/// (#3201).
pub fn queue_main_callback(f: Box<dyn FnOnce() + Send>) -> bool {
    let frame = crate::context::CallbackFrame::current();
    let (owner, serial) = QUEUE_THREAD
        .try_with(|q| q.route.replace((0, 0)))
        .unwrap_or((0, 0));
    push(Target::of(owner, serial), frame, f)
}

/// Queue `f` for the main interface thread, or while there is none for the next,
/// even from an interface thread. Wakes no event loop: only for when there is
/// no main thread to wake.
pub(in crate::reactive) fn queue_for_main(f: Box<dyn FnOnce() + Send>) {
    push(Target::Main, crate::context::CallbackFrame::current(), f);
}

/// Whether this thread's drain runs what names no thread: it is the main
/// interface thread, or there is none.
fn drains_unowned() -> bool {
    match main_host() {
        Some((tag, serial)) => (tag, serial) == (current_thread_tag(), current_host_serial()),
        None => true,
    }
}

/// Take everything queued that this thread runs, in the order it was queued.
fn take_all() -> Vec<Entry> {
    let (here, serial) = (current_thread_tag(), current_host_serial());
    let mut entries = if here != 0 && serial != 0 {
        inbox::take(here)
    } else {
        Vec::new()
    };
    if drains_unowned() {
        let unowned = inbox::take(0);
        if !unowned.is_empty() {
            entries.extend(unowned);
            entries.sort_by_key(|entry| entry.order);
        }
    }
    entries
}

/// Run every queued callback meant for this thread. Call from an
/// [interface thread](crate::mark_host_thread) only: called on any other thread
/// it runs nothing, leaves the queues for the threads they are for, and logs one
/// warning (#2637).
///
/// The queue is the thread's, and every host on this thread drains the same
/// entries, so a host that drains it runs the work queued against every host on
/// the thread. That is correct rather than merely tolerable: the payload is a
/// `Send` closure that writes its own signals, and signals are thread-local —
/// not per-document — so it does the same thing whoever on the thread runs it.
/// The document it ultimately touches is still repainted by its own host,
/// because a signal change notifies every subscriber (issue #134).
///
/// What it does not run is another thread's (issue #2778): a write to a signal
/// another thread created, or a closure another interface thread queued, waits
/// for that thread's drain.
pub fn drain_main_callbacks() {
    // Off an interface thread the queue is not this thread's to run (#2637): an
    // embedded context updated on a worker took the main thread's work — a
    // fired timer among it — and ran it where its parked callback was not, so
    // the timer was lost and a `sleep` loop on it stopped for good. It stays
    // queued for the main thread's own drain.
    if !is_main_thread() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "rinch: the main-thread queue was drained off the main thread (an embedded \
                 RinchContext updated on a worker?); it is left for the main thread (#2637)"
            );
        }
        return;
    }
    // Before looking in the queue: what is queued from here on wakes the host.
    host_wake::arm();
    let serial = current_host_serial();
    // One transaction per callback, not one for the whole drain: callbacks are
    // queued independently (a `Signal::send`, a timer, a parked continuation),
    // and a later one may rely on an earlier one's effects having run. Each runs
    // under the document that queued it (issue #963), in its context root
    // (issue #1032).
    for entry in take_all() {
        // Pushed as an earlier thread on this tag ended: its signals and
        // parked callbacks are gone (#3421).
        if entry.serial != 0 && entry.serial != serial {
            continue;
        }
        let _frame = entry.frame.enter();
        batch(entry.callback);
    }
}

/// Whether any callback is queued that [`drain_main_callbacks`] would run on
/// this thread.
///
/// For a host that coalesces its wakes: a callback queued while the host was
/// between emptying this queue and re-arming its own wake signal can have had
/// its wake folded into the one being served (issue #988), so the host asks
/// this after re-arming and wakes itself again.
///
/// Asking re-arms this thread's [wakers](super::add_host_waker), as a drain does:
/// a host that is told `false` and goes to sleep is woken by what comes next,
/// whether or not it drained since it was last woken.
pub fn main_callbacks_pending() -> bool {
    host_wake::arm();
    let here = current_thread_tag();
    (here != 0 && inbox::has_entries(here)) || (drains_unowned() && inbox::has_entries(0))
}

/// Drop every queued callback [`drain_main_callbacks`] would run on this
/// thread, without running it (another interface thread's stay queued).
///
/// For host shutdown only: a queued closure typically captures app state that is
/// about to be torn down, so running it there would be worse than losing it.
///
/// A closure's captures may queue more work from their own `Drop` (issue
/// #1061): a render surface's lease releasing itself, a user type calling
/// `Signal::send`. What such a drop queues is pending work like any other, so
/// the queue is emptied again until it stays empty, up to `MAX_CLEAR_ROUNDS`
/// rounds (a `Drop` that queues a closure whose `Drop` queues another, without
/// end, would otherwise never let shutdown finish).
pub fn clear_main_callbacks() {
    const MAX_CLEAR_ROUNDS: usize = 16;
    for _ in 0..MAX_CLEAR_ROUNDS {
        let dropped = take_all();
        if dropped.is_empty() {
            return;
        }
        drop(dropped);
    }
    tracing::warn!(
        "clear_main_callbacks: queued closures kept queueing more from their Drop \
         after {MAX_CLEAR_ROUNDS} rounds; leaving the rest queued"
    );
}

/// Dispatch a closure to the thread tagged `owner` (issue #2778), or for `0` as
/// [`queue_main_callback`] does.
///
/// Panics if that is the main interface thread and no dispatcher has been
/// registered (i.e., rinch runtime not initialized). Reaching this at all means
/// [`register_main_thread`](crate::register_main_thread) was called, which only a
/// host does — so a host that registers the main thread without also registering
/// a dispatcher is strictly worse off than one that registers neither, where
/// [`is_main_thread`] answers `true` and `send()` degrades to a direct `set()`.
/// Registering both is the contract; the panic is what catches a host that forgot
/// (issue #172).
pub(crate) fn dispatch_to_main_thread_for(owner: u32, f: Box<dyn FnOnce() + Send>) {
    if CROSS_THREAD_DISPATCHER.get().is_none() && Target::of(owner, 0).is_main() {
        panic!(
            "Signal::send() called but no cross-thread dispatcher is registered. \
             Ensure the rinch runtime is initialized before using send() from background threads."
        );
    }
    dispatch_main_callback_for(owner, f);
}

/// Queue `f` for this thread when it is an
/// [interface thread](crate::mark_host_thread), else for the main one, without
/// running it here and without panicking for a missing dispatcher.
///
/// For a caller that must not panic and must not run `f` inline — a `Drop`,
/// which may run on any thread, inside a borrow `f` needs, or at thread exit.
/// Where a dispatcher is registered and `f` is for the main interface thread it
/// gets `f` exactly as a `Signal::send` would, so a host that wakes its loop for
/// a queued closure (the desktop shell, Android) wakes for this one too. Where
/// none is, `f` is queued plainly.
///
/// Why not [`queue_main_callback`] from such a caller: a closure pushed past
/// the dispatcher gets no wake of its own and waits for the next sender's. A
/// host whose dispatcher wakes only for a push onto an empty queue (the
/// desktop shell's rule until #1540) strands it for good: the next sender
/// finds the queue non-empty and asks for no wake either (issue #1035).
///
/// No lock is held while the dispatcher runs, so one that drops something whose
/// `Drop` dispatches in turn does not deadlock (issue #1061).
pub fn dispatch_main_callback(f: Box<dyn FnOnce() + Send>) {
    dispatch_main_callback_for(0, f);
}

/// [`dispatch_main_callback`], with the closure queued for the thread tagged
/// `owner` (issue #2778; `0` as unrouted).
pub(crate) fn dispatch_main_callback_for(owner: u32, f: Box<dyn FnOnce() + Send>) {
    dispatch_main_callback_to(owner, 0, f);
}

/// [`dispatch_main_callback_for`], for the interface thread tagged `owner`
/// while it has serial `serial` (`0`: whichever thread holds the tag): the route
/// a [`HostThread`](crate::HostThread) sends by (#3201).
pub(crate) fn dispatch_main_callback_to(owner: u32, serial: u64, f: Box<dyn FnOnce() + Send>) {
    let target = Target::of(owner, serial);
    // The dispatcher wakes the main interface thread, so only what is for that
    // thread goes through it.
    let Some(dispatch) = CROSS_THREAD_DISPATCHER.get().filter(|_| target.is_main()) else {
        push(target, crate::context::CallbackFrame::current(), f);
        return;
    };
    // The route reaches `queue_main_callback` through a thread-local set
    // around the call, so a dispatcher keeps its one-argument shape.
    let previous = QUEUE_THREAD
        .try_with(|q| q.route.replace((owner, serial)))
        .ok();
    dispatch(f);
    if let Some(previous) = previous {
        let _ = QUEUE_THREAD.try_with(|q| q.route.set(previous));
    }
}

/// Run a closure on this thread when it is an interface thread, else on the
/// main one.
///
/// Called on an [interface thread](crate::mark_host_thread) (in an app with one
/// window and nothing embedded elsewhere, that is the main thread), it runs `f`
/// at once. Called on any other thread, it sends `f` through the registered
/// cross-thread dispatcher (installed by the rinch runtime) to the **main**
/// interface thread, to run at its next event-loop wake. Panics only if called
/// from a background thread with no dispatcher registered.
///
/// With several interface threads (an embedded `RinchContext` on a thread of its
/// own), a worker started by one of the others does not belong to it, and its
/// closure goes to the main one all the same. To come back to the thread that
/// started the work, take a [`HostThread`](crate::HostThread) there first, or
/// write one of its signals with [`Signal::send`](crate::Signal::send), which
/// goes to the thread that made the signal.
///
/// A `rinch::worker` handler, and the tasks and timers it starts, need neither: on
/// the desktop their closures run on the interface thread that made the worker,
/// not on the worker (#3908), unless a `RinchContext` made in the handler has made
/// the worker's thread an interface thread itself.
///
/// This is the transport half of the main-thread callback machinery; see
/// [`crate::main_thread`] for parking a `!Send` continuation and resuming it here.
pub fn run_on_main_thread(f: impl FnOnce() + Send + 'static) {
    if crate::worker_loop::is_current() {
        // Asked first: with no main thread registered (a `TestApp`), every
        // thread answers `is_main_thread`.
        dispatch_main_callback(Box::new(f));
    } else if is_main_thread() {
        f();
    } else {
        dispatch_to_main_thread_for(0, Box::new(f));
    }
}

/// How many entries are queued for the interface thread with serial `serial`,
/// this one.
#[cfg(test)]
pub(in crate::reactive) fn queued_for_host(serial: u64) -> usize {
    inbox::queued(current_thread_tag(), serial)
}
