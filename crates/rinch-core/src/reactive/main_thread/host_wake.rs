//! Waking an interface thread that has nothing to do when a closure is queued
//! for it (#3895).
//!
//! A host that sleeps between frames (an embedded context on a thread of its
//! own) adds a waker; a push to the thread's inbox calls it. Each is called at
//! most once until the host looks in its inbox again, by a drain or by asking
//! whether anything is pending: that arms it again *before* looking, so a
//! closure queued meanwhile is either seen or wakes the host again, and none is
//! missed.
//!
//! The desktop and Android loops use the cross-thread dispatcher instead,
//! which asks their event loop for a frame on every push.

use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::sync::Arc;
use std::task::{Wake, Waker};

use super::{current_thread_tag, inbox, main_callbacks_pending, mark_host_thread};

type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// Every waker of one thread, as the one its inbox holds.
struct WakeAll(Vec<WakeFn>);

impl Wake for WakeAll {
    fn wake(self: Arc<Self>) {
        for wake in &self.0 {
            wake();
        }
    }
}

thread_local! {
    /// This thread's wakers, each with the id its [`HostWaker`] removes.
    static WAKERS: RefCell<Vec<(u64, WakeFn)>> = const { RefCell::new(Vec::new()) };
    static NEXT_WAKER: Cell<u64> = const { Cell::new(0) };
    /// [`WAKERS`] as one [`Waker`], `None` with none.
    static ARMED: RefCell<Option<Waker>> = const { RefCell::new(None) };
}

/// Keeps a waker added by [`add_host_waker`]; dropping it removes the waker.
#[must_use = "the waker is removed when this is dropped"]
pub struct HostWaker {
    id: u64,
    /// The waker is the adding thread's, so the guard stays on it.
    _not_send: PhantomData<*const ()>,
}

/// Call `wake` when a closure is queued for this thread while it is not
/// draining: a timer that fired, a [`Signal::send`](crate::Signal::send), an
/// answer from a worker. Makes this thread an interface thread
/// ([`mark_host_thread`]) if it is not one.
///
/// `wake` runs on the thread that queued the closure, so it should only tell
/// this one to run its next frame (set a flag and unpark it, post to its event
/// loop), never block. It is called at most once until this thread next drains
/// ([`drain_main_callbacks`](crate::drain_main_callbacks)) or asks whether it
/// should ([`main_callbacks_pending`]), and at once if
/// something is already queued.
///
/// Where a [cross-thread dispatcher](crate::set_cross_thread_dispatcher) wakes
/// the main interface thread already, a waker added there is called as well.
pub fn add_host_waker(wake: impl Fn() + Send + Sync + 'static) -> HostWaker {
    mark_host_thread();
    let id = NEXT_WAKER.with(|n| n.replace(n.get() + 1));
    let wake: WakeFn = Arc::new(wake);
    WAKERS.with(|w| w.borrow_mut().push((id, wake.clone())));
    rebuild();
    // Queued before the waker was there: nobody else will say so.
    if main_callbacks_pending() {
        wake();
    }
    HostWaker {
        id,
        _not_send: PhantomData,
    }
}

impl Drop for HostWaker {
    fn drop(&mut self) {
        // At thread exit the list may be gone already, and the inbox closed.
        let removed = WAKERS.try_with(|w| {
            let mut wakers = w.borrow_mut();
            let at = wakers.iter().position(|(id, _)| *id == self.id)?;
            Some(wakers.remove(at))
        });
        if let Ok(Some(removed)) = removed {
            rebuild();
            drop(removed);
        }
    }
}

/// Put this thread's wakers, as they are now, on its inbox.
fn rebuild() {
    let all: Vec<WakeFn> = WAKERS.with(|w| w.borrow().iter().map(|(_, f)| f.clone()).collect());
    let waker = (!all.is_empty()).then(|| Waker::from(Arc::new(WakeAll(all))));
    let tag = current_thread_tag();
    if waker.is_none() && tag != 0 {
        drop(inbox::waker(tag).take());
    }
    let old = ARMED.try_with(|a| a.replace(waker));
    drop(old);
    arm();
}

/// Have the next push to this thread's inbox call its wakers. Before each look
/// in the inbox.
pub(super) fn arm() {
    let tag = current_thread_tag();
    if tag == 0 {
        return;
    }
    let _ = ARMED.try_with(|a| {
        if let Some(waker) = &*a.borrow() {
            inbox::waker(tag).register(waker);
        }
    });
}

/// A closure was pushed onto the inbox `tag`: wake whoever drains it. For
/// `0`, that is any interface thread.
pub(super) fn pushed(tag: u32) {
    if tag != 0 {
        inbox::waker(tag).wake();
        return;
    }
    for (tag, _) in inbox::live() {
        inbox::waker(tag).wake();
    }
}
