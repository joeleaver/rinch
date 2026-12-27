//! One inbox per interface thread: the closures queued for it, in order.
//!
//! An inbox is a lock-free stack that any thread pushes to and only its own
//! thread empties, all at once (#3895). There is no lock because a push or a
//! drain may run on a browser page's main thread, which may not wait for one,
//! and because a thread stopped in the middle of a push must not hold up the
//! other interface threads.
//!
//! The inboxes are a fixed table by [thread tag](super::QueueThread::tag).
//! Tag `0`'s belongs to no thread: it holds the closures queued for "the main
//! interface thread" while there is none.

use std::ptr;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use atomic_waker::AtomicWaker;

use super::MAX_THREAD_TAG;

/// One queued closure.
pub(super) struct Entry {
    /// The [serial](super::QueueThread::serial) of the interface thread it is
    /// for, `0` for whichever thread holds the tag. A thread that reuses the
    /// tag of one that ended never runs that one's closures (#3201).
    pub(super) serial: u64,
    /// When it was queued, against every other entry in the process: a thread
    /// that drains two inboxes runs their entries in one order.
    pub(super) order: u64,
    /// The document and context root whose code queued it, which it runs in
    /// (#963, #1032).
    pub(super) frame: crate::context::CallbackFrame,
    pub(super) callback: Box<dyn FnOnce() + Send>,
    /// The entry pushed before this one.
    next: *mut Entry,
}

impl Entry {
    pub(super) fn new(
        serial: u64,
        frame: crate::context::CallbackFrame,
        callback: Box<dyn FnOnce() + Send>,
    ) -> Self {
        static ORDER: AtomicU64 = AtomicU64::new(0);
        Self {
            serial,
            order: ORDER.fetch_add(1, Ordering::Relaxed),
            frame,
            callback,
            next: ptr::null_mut(),
        }
    }
}

/// The head of an inbox whose tag no interface thread holds: a push is
/// refused. Never dereferenced, and no entry's address (it is not null, and
/// lower than any allocation's).
const CLOSED: *mut Entry = ptr::without_provenance_mut(align_of::<Entry>());

struct Inbox {
    /// The newest entry; null when empty, [`CLOSED`] when nobody drains it.
    head: AtomicPtr<Entry>,
    /// The serial of the interface thread that holds the tag, `0` for none.
    serial: AtomicU64,
    /// What a push wakes: see [`super::host_wake`].
    waker: AtomicWaker,
}

impl Inbox {
    const fn new(head: *mut Entry) -> Self {
        Self {
            head: AtomicPtr::new(head),
            serial: AtomicU64::new(0),
            waker: AtomicWaker::new(),
        }
    }
}

/// The inbox of each thread tag. Entry `0` is not used: see [`UNOWNED`].
static INBOXES: [Inbox; MAX_THREAD_TAG as usize + 1] =
    [const { Inbox::new(CLOSED) }; MAX_THREAD_TAG as usize + 1];

/// The inbox of tag `0`, which never closes.
static UNOWNED: Inbox = Inbox::new(ptr::null_mut());

fn inbox(tag: u32) -> &'static Inbox {
    if tag == 0 {
        &UNOWNED
    } else {
        &INBOXES[tag as usize]
    }
}

/// The serial of the live interface thread tagged `tag`, `0` for none.
pub(super) fn serial_of(tag: u32) -> u64 {
    if tag == 0 {
        return 0;
    }
    inbox(tag).serial.load(Ordering::Acquire)
}

/// Open the inbox `tag` (not `0`) for the interface thread with `serial`,
/// which holds the tag.
pub(super) fn open(tag: u32, serial: u64) {
    let inbox = inbox(tag);
    inbox.serial.store(serial, Ordering::Release);
    inbox.head.store(ptr::null_mut(), Ordering::Release);
}

/// The interface thread tagged `tag` (not `0`) is ending: refuse every later
/// push, and answer what was still queued, for the caller to drop (#3394).
/// Each entry is either answered here or refused, never left behind.
pub(super) fn close(tag: u32) -> Vec<Entry> {
    let inbox = inbox(tag);
    inbox.serial.store(0, Ordering::Release);
    let head = inbox.head.swap(CLOSED, Ordering::AcqRel);
    drop(inbox.waker.take());
    collect(head)
}

/// Push `entry` onto the inbox `tag`: `Ok` with whether it was empty, or the
/// entry back when the thread it is for has ended.
pub(super) fn push(tag: u32, entry: Entry) -> Result<bool, Entry> {
    let inbox = inbox(tag);
    let serial = entry.serial;
    let node = Box::into_raw(Box::new(entry));
    let mut head = inbox.head.load(Ordering::Acquire);
    loop {
        if head == CLOSED || (serial != 0 && inbox.serial.load(Ordering::Acquire) != serial) {
            // SAFETY: `node` came from `Box::into_raw` above and was not
            // published: no exchange succeeded.
            return Err(*unsafe { Box::from_raw(node) });
        }
        // SAFETY: as above, `node` is still this thread's alone.
        unsafe { (*node).next = head };
        match inbox
            .head
            .compare_exchange_weak(head, node, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => return Ok(head.is_null()),
            Err(now) => head = now,
        }
    }
}

/// Take everything queued in the inbox `tag`, oldest first. Only a thread
/// that drains it calls this.
pub(super) fn take(tag: u32) -> Vec<Entry> {
    let head = &inbox(tag).head;
    let mut seen = head.load(Ordering::Acquire);
    // Not a swap: a frame with nothing queued then writes nothing shared, and
    // a closed inbox stays closed.
    while !seen.is_null() && seen != CLOSED {
        match head.compare_exchange_weak(seen, ptr::null_mut(), Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => return collect(seen),
            Err(now) => seen = now,
        }
    }
    Vec::new()
}

/// Whether anything is queued in the inbox `tag`.
pub(super) fn has_entries(tag: u32) -> bool {
    let head = inbox(tag).head.load(Ordering::Acquire);
    !head.is_null() && head != CLOSED
}

/// The entries of a chain taken off an inbox, oldest first.
fn collect(mut head: *mut Entry) -> Vec<Entry> {
    let mut entries = Vec::new();
    while !head.is_null() && head != CLOSED {
        // SAFETY: every entry on a chain came from `Box::into_raw` in `push`,
        // and the exchange that took the chain off its inbox made it this
        // thread's alone.
        let entry = *unsafe { Box::from_raw(head) };
        head = entry.next;
        entries.push(entry);
    }
    entries.reverse();
    entries
}

/// The waker of the inbox `tag`.
pub(super) fn waker(tag: u32) -> &'static AtomicWaker {
    &inbox(tag).waker
}

/// The tag and serial of every live interface thread.
pub(super) fn live() -> impl Iterator<Item = (u32, u64)> {
    (1..=MAX_THREAD_TAG).filter_map(|tag| {
        let serial = serial_of(tag);
        (serial != 0).then_some((tag, serial))
    })
}

#[cfg(test)]
pub(super) fn queued(tag: u32, serial: u64) -> usize {
    // Taken and put back: only the inbox's own thread calls this.
    let entries = take(tag);
    let count = entries.iter().filter(|e| e.serial == serial).count();
    for entry in entries {
        let _ = push(tag, entry);
    }
    count
}

/// Give the inbox `tag` another serial, its entries kept.
#[cfg(test)]
pub(super) fn set_serial_for_test(tag: u32, serial: u64) {
    inbox(tag).serial.store(serial, Ordering::Release);
}
