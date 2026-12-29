//! The interface threads: which threads run an interface, which of them is the
//! main one, and where a write or a closure from another thread goes.
//!
//! An **interface thread** (a *host thread* in the API) runs an interface of
//! its own: it makes signals, runs effects, and drains the closures queued for
//! it. A process may have several, each independent of the others (#3895): a
//! window's, an embedded `RinchContext`'s, and one per test under the test
//! harness. One of them at a time is the **main** one, which gets what names no
//! thread. Being an interface thread says nothing about running the platform's
//! event loop.
//!
//! - [`inbox`]: each thread's queue.
//! - [`queue`]: queueing, draining, and [`run_on_main_thread`].
//! - [`host_wake`]: waking a host that sleeps.
//! - [`tag_pool`]: the tags that name threads in signal ids.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::SIGNAL_STORE;

mod host_wake;
mod inbox;
mod queue;
mod tag_pool;

pub use host_wake::{HostWaker, add_host_waker};
pub(super) use queue::queue_for_main;
#[cfg(test)]
pub(super) use queue::queued_for_host;
pub use queue::{
    clear_main_callbacks, dispatch_main_callback, drain_main_callbacks, main_callbacks_pending,
    queue_main_callback, run_on_main_thread, set_cross_thread_dispatcher,
    set_cross_thread_dispatcher_if_unset,
};
pub(crate) use queue::{
    dispatch_main_callback_for, dispatch_main_callback_to, dispatch_to_main_thread_for,
};
pub(super) use tag_pool::claim_thread_tag;

// ============================================================================
// Interface threads
// ============================================================================

/// Whether any thread has ever registered as the main one. Until one has, a
/// thread that is no interface thread counts as one ([`is_main_thread`]).
static REGISTERED: AtomicBool = AtomicBool::new(false);

/// The main interface thread, as `serial << 8 | tag`; `0` while there is none.
static MAIN: AtomicU64 = AtomicU64::new(0);

const _: () = assert!(MAX_THREAD_TAG <= 0xff, "a tag fits MAIN's low byte");

fn pack(tag: u32, serial: u64) -> u64 {
    serial << 8 | u64::from(tag)
}

/// The main interface thread's tag and serial, if there is one now.
fn main_host() -> Option<(u32, u64)> {
    match MAIN.load(Ordering::Acquire) {
        0 => None,
        main => Some(((main & 0xff) as u32, main >> 8)),
    }
}

/// Wake the thread tagged `tag`, with nothing queued for it.
pub(super) fn call_wakers(tag: u32) {
    host_wake::pushed(tag);
}

/// Whether the interface thread with this tag and serial is the main one.
pub(super) fn is_main_host(tag: u32, serial: u64) -> bool {
    serial != 0 && MAIN.load(Ordering::Acquire) == pack(tag, serial)
}

/// Make the current thread an interface thread
/// ([`mark_host_thread`]), and the main one if the process has none now.
///
/// Called by a host at startup, on the thread its interface runs on, before
/// any signals are used cross-thread. The main interface thread is where a
/// closure goes that names no thread, such as a worker's
/// [`run_on_main_thread`]. The first thread to register is the main one, until
/// it ends; then the next thread to register is. A later thread that registers
/// while there is one is an interface thread beside it.
///
/// A host that must be the main one whatever ran before it (an application's
/// window) calls [`claim_main_thread`].
pub fn register_main_thread() {
    mark_host_thread();
    let _ = MAIN.compare_exchange(0, pack_current(), Ordering::AcqRel, Ordering::Relaxed);
    REGISTERED.store(true, Ordering::Release);
}

/// Make the current thread the main interface thread, in place of the one that
/// was, if any.
///
/// The application's own interface calls this at startup, so that an embedded
/// context started earlier on another thread does not keep the role. The other
/// thread goes on as an interface thread of its own: its signals, its timers
/// and the closures already queued for it stay with it.
pub fn claim_main_thread() {
    mark_host_thread();
    MAIN.store(pack_current(), Ordering::Release);
    REGISTERED.store(true, Ordering::Release);
}

fn pack_current() -> u64 {
    pack(current_thread_tag(), current_host_serial())
}

/// Make the current thread an interface thread: a thread where signals may be
/// written directly, and that drains the closures queued for it (issues #2778,
/// #3895).
///
/// [`register_main_thread`] does this too; call this one for a thread that
/// should never be the main one. (`rinch::testing::TestApp` does at its mount:
/// a test binary runs one app per test thread, several at once.) On an
/// interface thread:
///
/// - [`is_main_thread`] answers `true`, so `set`, `update` and effects work,
///   and [`run_on_main_thread`] runs its closure at once;
/// - a closure queued here (a [`dispatch_main_callback`]) waits for this
///   thread's own [`drain_main_callbacks`], not another's;
/// - a [`Signal::send`](crate::Signal::send) to a signal created here, from
///   any thread, is applied here: at once when sent here, else by this
///   thread's drain. (A signal of a thread that is no interface thread is
///   written as before #2778: on the main one.)
///
/// Lasts for the thread's life. When the thread ends, what is still queued for
/// it is dropped unrun, and so is anything sent to it later.
pub fn mark_host_thread() {
    if is_host_thread() {
        return;
    }
    SIGNAL_STORE.with(|store| store.borrow_mut().claim_tag());
    let tag = current_thread_tag();
    // A serial of its own: a closure for this thread is told from one for a
    // later thread that reuses the tag (#3201).
    static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);
    let serial = NEXT_SERIAL.fetch_add(1, Ordering::Relaxed);
    if tag == 0 {
        tracing::error!(
            "rinch: more than {MAX_THREAD_TAG} threads hold signals at once; this interface \
             thread gets no queue of its own, and what is sent to it may run on another"
        );
    } else {
        inbox::open(tag, serial);
    }
    QUEUE_THREAD.with(|q| {
        q.serial.set(serial);
        q.host.set(true);
    });
    crate::worker_loop::became_interface();
}

/// The interface thread tagged `tag` is ending: it is no host any more, and
/// everything still queued for it is taken, for the caller to drop (#3394).
/// Its signals are gone with it, so none of it could do anything. A closure
/// for this thread is either queued before and taken here, or refused after.
fn end_host(tag: u32) -> Vec<inbox::Entry> {
    let serial = current_host_serial();
    // First, so that a closure for the main thread is never queued here once
    // the inbox has refused it (`queue::push` looks again).
    if serial != 0 {
        let _ = MAIN.compare_exchange(pack(tag, serial), 0, Ordering::AcqRel, Ordering::Relaxed);
    }
    if is_host_tag(tag) {
        inbox::close(tag)
    } else {
        Vec::new()
    }
}

/// Whether a live interface thread holds `tag`: the threads a write can be
/// queued for. A signal of any other thread (a worker that made signals of its
/// own) is written as before #2778.
pub(super) fn is_host_tag(tag: u32) -> bool {
    host_serial(tag) != 0
}

/// The serial of the live interface thread tagged `tag`, `0` when none is.
pub(super) fn host_serial(tag: u32) -> u64 {
    inbox::serial_of(tag)
}

/// The tag and serial of every live interface thread.
pub(super) fn live_hosts() -> impl Iterator<Item = (u32, u64)> {
    inbox::live()
}

/// Whether [`mark_host_thread`] made this thread an interface thread.
fn is_host_thread() -> bool {
    QUEUE_THREAD.try_with(|q| q.host.get()).unwrap_or(false)
}

/// What the queue knows about the current thread.
pub(super) struct QueueThread {
    /// This thread's tag (`0` until its first signal, and when the tags ran
    /// out). Every signal created here carries it in its id
    /// ([`signal_owner`]), so a write from another thread can be queued for
    /// the thread whose store holds the signal.
    pub(super) tag: Cell<u32>,
    /// Made an interface thread by [`mark_host_thread`].
    host: Cell<bool>,
    /// This interface thread's serial, unique in the process for its life
    /// (`0` when it is none): what tells it from a later thread that takes
    /// its tag (#3201).
    serial: Cell<u64>,
    /// The thread the next [`queue_main_callback`] here is for, set around the
    /// dispatcher the queue calls: its tag (`0`: none) and its serial (`0`:
    /// whichever thread holds the tag).
    route: Cell<(u32, u64)>,
}

thread_local! {
    pub(super) static QUEUE_THREAD: QueueThread = const {
        QueueThread {
            tag: Cell::new(0),
            host: Cell::new(false),
            serial: Cell::new(0),
            route: Cell::new((0, 0)),
        }
    };
}

/// This thread's tag, `0` when it has none. Claims nothing.
pub(super) fn current_thread_tag() -> u32 {
    QUEUE_THREAD.try_with(|q| q.tag.get()).unwrap_or(0)
}

/// A signal id is `tag << TAG_SHIFT | slot`: its thread's tag in the high
/// bits, its slot index in the low ones. The generation keeps all 32 bits, so
/// a freed handle is told from its slot's next signal for 2^32 allocations
/// (with the tag in the generation it was 2^24, and a stale handle revived
/// after 16 777 215 — review of #2780).
pub(super) const TAG_SHIFT: u32 = 24;
/// The slot index part of a signal id: at most 2^24 signals alive at once on
/// one thread.
pub(super) const SLOT_MASK: u32 = (1 << TAG_SHIFT) - 1;
/// The most thread tags alive at once (tag `0` is "none").
pub(super) const MAX_THREAD_TAG: u32 = u32::MAX >> TAG_SHIFT;

/// The tag of the thread whose store holds the signal with this id, `0` for
/// none known.
pub(crate) fn signal_owner(id: u32) -> u32 {
    id >> TAG_SHIFT
}

/// This thread's interface-thread serial, `0` when it is none.
pub(super) fn current_host_serial() -> u64 {
    QUEUE_THREAD.try_with(|q| q.serial.get()).unwrap_or(0)
}

/// Give a thread's tag back when its signal store is dropped (the thread is
/// ending). Entries still queued for it, when it was an interface thread, are
/// dropped here unrun (#3394, [`end_host`]), before the tag goes back to the
/// pool, so no later thread that takes the tag ever sees one.
///
/// They are dropped on this thread, during its thread-local teardown: where
/// the values of this thread's own signals are dropped too, and a write
/// closure's captures are such values.
pub(super) fn release_thread_tag(tag: u32, counter: u32) {
    // The thread keeps its tag and serial in `QUEUE_THREAD`, so what these
    // drops queue for it names it, and is refused by the closed inbox.
    drop(end_host(tag));
    tag_pool::give_back(tag, counter);
}

/// Whether the current thread is an interface thread: one where signals may be
/// written directly. (The name is from when a process had one.)
///
/// Also `true` on every thread until a host registers one
/// ([`register_main_thread`]), for tests and code that uses signals without a
/// host.
pub fn is_main_thread() -> bool {
    is_host_thread() || !REGISTERED.load(Ordering::Acquire)
}

/// Which thread a cross-thread write ([`Signal::send`](crate::Signal::send),
/// [`Signal::update_send`](crate::Signal::update_send)) is being made on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WriteThread {
    /// An [interface thread](mark_host_thread): apply
    /// the write here (if the signal is this thread's, see [`route_write`]).
    Main,
    /// Another thread, with a main interface thread registered: dispatch it.
    Other,
    /// No host has registered a main thread yet (issue #1541).
    Unregistered,
}

/// Classify the current thread for a cross-thread write. Costs what
/// [`is_main_thread`] costs; only the [`WriteThread::Unregistered`] answer
/// leaves the caller anything more to decide.
pub(crate) fn write_thread() -> WriteThread {
    if is_host_thread() {
        WriteThread::Main
    } else if REGISTERED.load(Ordering::Acquire) {
        WriteThread::Other
    } else {
        WriteThread::Unregistered
    }
}

/// Where a cross-thread write ([`Signal::send`](crate::Signal::send),
/// [`Signal::update_send`](crate::Signal::update_send)) to the signal with
/// id `id` goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WriteRoute {
    /// Apply it here, now.
    Here,
    /// Queue it through the registered dispatcher (which must exist), for the
    /// thread tagged `owner` (`0`: whichever main thread drains).
    Dispatch { owner: u32 },
    /// Queue it through [`dispatch_main_callback`] (no dispatcher needed),
    /// for the thread tagged `owner`; with `owner == 0` it is applied only if
    /// drained on the registered main thread (issue #1541).
    Queue { owner: u32 },
}

/// Decide [`WriteRoute`] for a write made on this thread (issue #2778).
///
/// A signal names the thread that created it ([`signal_owner`]). When that is
/// a [host thread](mark_host_thread), the write is applied here if this is
/// that thread, and is otherwise queued for its drain. Any other signal (an
/// app's main thread's, a worker's own) is routed as before #2778: to the
/// registered main thread. Nothing is queued for a thread that never drains;
/// a main thread's drain of a write to a worker's signal finds no such signal
/// in its own store (the id names the worker's tag) and drops it with the
/// warning that it was made on a thread that hosts no app (issue #2889),
/// where it used to write the main thread's signal of
/// the same slot. On a main thread with no host threads in the process this
/// costs one relaxed atomic load more than before.
pub(crate) fn route_write(id: u32) -> WriteRoute {
    let tag = signal_owner(id);
    let owner = if is_host_tag(tag) { tag } else { 0 };
    let ours = owner != 0 && owner == current_thread_tag();
    match write_thread() {
        WriteThread::Main if owner == 0 || ours => WriteRoute::Here,
        WriteThread::Main => WriteRoute::Queue { owner },
        WriteThread::Other => WriteRoute::Dispatch { owner },
        WriteThread::Unregistered if ours => WriteRoute::Here,
        WriteThread::Unregistered if owner == 0 && unregistered_write_is_local() => {
            WriteRoute::Here
        }
        WriteThread::Unregistered => WriteRoute::Queue { owner },
    }
}

/// With no main thread registered, whether a cross-thread write made on this
/// thread is this thread's to apply (issue #1541).
///
/// A thread that has never allocated a signal cannot own the one being
/// written — signals live in a thread-local store — so it is a worker
/// writing ahead of the host (a thread spawned in `main()` before
/// `App::run`), and the write is queued for the main thread instead of being
/// applied to this thread's empty store and dropped. A thread that has
/// allocated signals keeps the old behaviour (apply here): the main thread
/// of a test or of `rinch-web`, which registers no main thread at all.
pub(crate) fn unregistered_write_is_local() -> bool {
    SIGNAL_STORE.with(|store| store.borrow().has_allocated())
}

#[cfg(test)]
mod ended_host_tests;
#[cfg(test)]
mod thread_tag_tests;
