//! What a panic on the web leaves held, and putting it back.
//!
//! On the web a panic is a trap: the engine takes the wasm frames off the stack
//! without running a destructor, and the page goes on with its next event in the same
//! instance. Whatever a cut frame held for the length of a call stays held: the open
//! batch, the running effect's borrow, the current owner, an editor's borrow.
//!
//! **When: once no JavaScript is on the stack, no rinch frame is alive, so anything
//! still held is a leftover.** The browser runs microtasks at exactly that point, and
//! before the next event. So a panic (or an error the page reports that may have gone
//! through wasm) queues one microtask, and that does the reset. An event an app's
//! callback dispatches itself runs with that callback on the stack, so it is never
//! mistaken for a new one, and nothing is checked or paid for as long as nothing
//! fails. (A wasm stack that is suspended and resumed, as JavaScript Promise
//! Integration does, would be alive with nothing on the stack. rinch must not be built
//! that way: this rule would then end borrows that are in use.)
//!
//! **What: marks and depths go back to their ground state. A borrowed value may be
//! half changed**, and no destructor put it right: a `sort_by` cut in its comparison
//! holds one element twice, and using *or dropping* that frees it twice. So:
//!
//! 1. **Only what was lent by `&` is handed out again**: a value being read, a closure
//!    known to be [`Fn`] ([`holds!`](crate::__holds)). Code that has a `&` changes
//!    something only through a cell, and a cell that was being changed is still shut:
//!    its own borrow was cut too. What was lent by `&mut` (a signal in `update`, an
//!    `FnMut` closure) stays shut for good.
//! 2. **Nothing that was lent when it was cut is ever dropped**, by neither rule 1's
//!    users nor whatever frees its scope: a shut cell in it would drop its half-changed
//!    content without asking. It is leaked, on purpose. [`StackEmpty::release`] does so
//!    for whatever owns the cell; who puts a new value in place of a released one asks
//!    its [`Scar`] and forgets the old one.
//!
//! What a cut frame owned (its `Rc` clones, an `update` closure, the future being
//! polled) needs nothing: it went with the frame and is never dropped.
//!
//! State that is held for the length of a call into app code belongs here: a new
//! thread-local mark or depth gets a reset function, listed in `CORE` in this crate
//! and registered with [`on_reset`] in the others. Where rinch itself must go on after
//! the call, in the same turn, use [`attempt`](crate::attempt) instead.
//!
//! Builds that unwind run their destructors and install nothing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

mod probe;
mod scar;
#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind")))]
mod web;

pub use probe::{own_kind, runs_again};
pub use scar::Scar;

/// Whether a panic is a trap in this build, which runs no destructor.
pub const PANIC_IS_TRAP: bool = cfg!(all(
    target_arch = "wasm32",
    target_os = "unknown",
    not(panic = "unwind")
));

/// Proof that no rinch code is on the stack, so that a borrow still taken belongs to a
/// frame that is gone. Handed to the reset functions.
pub struct StackEmpty(());

/// How [`StackEmpty`] found a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// Not borrowed: no cut frame was using it.
    Free,
    /// Borrowed by a cut frame, and now free again.
    Released,
    /// Borrowed by a cut frame, and left so.
    Shut,
}

impl StackEmpty {
    /// # Safety
    ///
    /// No `Ref` or `RefMut` of a cell later given to the methods here may be alive or
    /// come alive again: it was forgotten, or its frame was cut by a trap.
    unsafe fn assume() -> Self {
        StackEmpty(())
    }

    /// End a borrow that a cut frame left of a cell in `owner`, if `may` says so of
    /// the value. Whether it ends or not, `owner` is never dropped from here on.
    ///
    /// `may` answers for rule 1 of the [module](self): `true` only when the cut code
    /// had no more than a `&` of what is in the cell, whatever kind of borrow of the
    /// cell that took. Who can replace the value later answers for rule 2 there.
    pub fn release<O: ?Sized, T>(
        &self,
        owner: &Rc<O>,
        cell: for<'a> fn(&'a O) -> &'a RefCell<T>,
        may: impl FnOnce(&T) -> bool,
    ) -> Found {
        let cell = cell(owner);
        if cell.try_borrow_mut().is_ok() {
            return Found::Free;
        }
        // Rule 2. The cut frame mostly leaked a clone already; this does not rest on
        // every caller having made one.
        std::mem::forget(Rc::clone(owner));
        // SAFETY: the borrow that is taken belongs to a frame that is gone (`assume`),
        // so nothing writes the value while `may` looks at it.
        if !may(unsafe { &*cell.as_ptr() }) {
            return Found::Shut;
        }
        self.release_unowned(cell);
        Found::Released
    }

    /// [`release`](Self::release) a **shared** borrow only: under it nothing had more
    /// than a `&` of the value.
    pub fn release_shared<O: ?Sized, T>(
        &self,
        owner: &Rc<O>,
        cell: for<'a> fn(&'a O) -> &'a RefCell<T>,
    ) -> Found {
        let shared = cell(owner).try_borrow().is_ok();
        self.release(owner, cell, |_| shared)
    }

    /// End a borrow of `cell` that a cut frame left, with nothing leaked: for a cell
    /// that no `Rc` owns, or whose content the caller takes out and leaks. Both rules
    /// of the [module](self) are the caller's to keep.
    pub fn release_unowned<T>(&self, cell: &RefCell<T>) {
        if cell.try_borrow_mut().is_ok() {
            return;
        }
        // SAFETY: the borrow belongs to a frame that is gone (`assume`), so nothing
        // else reads or writes the cell, and a `RefCell` is interior-mutable, so it may
        // be written through a shared reference. The value is moved out and back in
        // without anything between that could panic, so it is never there twice.
        unsafe {
            let value = std::ptr::read(cell.as_ptr());
            std::ptr::write(std::ptr::from_ref(cell).cast_mut(), RefCell::new(value));
        }
    }
}

/// A step of a reset.
type Reset = fn(&StackEmpty);

/// This crate's own steps. The marks first: a later step that is itself cut leaves
/// the most important ones right.
const CORE: [Reset; 9] = [
    |_| crate::reactive::reset_marks(),
    |_| crate::context::reset_leftovers(),
    |_| crate::dom::reset_leftovers(),
    |_| crate::events::reset_leftovers(),
    |_| crate::task::reset_leftovers(),
    |_| crate::worker_loop::reset_leftovers(),
    crate::reactive::reset_effects,
    crate::reactive::reset_signals,
    crate::reactive::reset_memos,
];

thread_local! {
    static RESETS: RefCell<Vec<Reset>> = const { RefCell::new(Vec::new()) };
    /// The next step of the reset under way; 0 when none is.
    static STEP: Cell<usize> = const { Cell::new(0) };
    static RESET_COUNT: Cell<u32> = const { Cell::new(0) };
}

/// How many resets this thread has had: always 0 in a build that unwinds. A flag that
/// is up for the length of a call can hold this count instead of `true`, and counts as
/// down once the count has moved on.
pub fn resets() -> u32 {
    RESET_COUNT.get()
}

/// Have `reset` called on this thread after a panic on the web, with nothing on the
/// stack. Registering the same function again does nothing.
///
/// It must not call app code, a value's `Drop` included.
pub fn on_reset(reset: Reset) {
    RESETS.with(|r| {
        let mut r = r.borrow_mut();
        if !r.iter().any(|known| std::ptr::fn_addr_eq(*known, reset)) {
            r.push(reset);
        }
    });
}

/// Put everything a cut frame left held on this thread back to its ground state. What
/// the browser runs after a panic. Called again after a call that was itself cut, it
/// goes on with the step after the one that failed.
///
/// The answer is what was taken out and is the app's, whose `Drop` is app code: drop it
/// once this has returned.
///
/// # Safety
///
/// No rinch frame may be on this thread's stack: a borrow it holds would be ended
/// under it.
#[cfg_attr(
    not(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind"))),
    allow(dead_code)
)]
unsafe fn reset() -> impl Sized {
    // SAFETY: the caller's promise.
    let empty = &unsafe { StackEmpty::assume() };
    if STEP.get() == 0 {
        RESET_COUNT.set(RESET_COUNT.get().wrapping_add(1));
    }
    loop {
        let at = STEP.get();
        let step = match CORE.get(at) {
            Some(step) => *step,
            None => match RESETS.with(|r| r.try_borrow().ok()?.get(at - CORE.len()).copied()) {
                Some(step) => step,
                None => break,
            },
        };
        STEP.set(at + 1);
        step(empty);
    }
    STEP.set(0);
    // Whole, so it may be dropped: a disposal takes a thing off this list before it
    // runs or drops it, so nothing on it was lent to the code that was cut.
    crate::reactive::take_cut_disposal()
}

/// Watch for panics on this thread. On the web only; call it before app code runs.
/// Idempotent.
pub fn install() {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind")))]
    web::install();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A forgotten borrow is what a cut frame leaves.
    #[test]
    fn only_what_was_lent_by_shared_reference_is_released_and_none_is_dropped() {
        // SAFETY: every borrow below is forgotten.
        let empty = unsafe { StackEmpty::assume() };
        let held = Rc::new(());
        let cell = Rc::new(RefCell::new(held.clone()));
        assert_eq!(empty.release(&cell, |c| c, |_| true), Found::Free);
        assert_eq!(Rc::strong_count(&cell), 1);

        std::mem::forget(cell.borrow());
        assert!(cell.try_borrow_mut().is_err());
        assert_eq!(empty.release_shared(&cell, |c| c), Found::Released);
        assert!(cell.try_borrow_mut().is_ok());

        std::mem::forget(cell.borrow_mut());
        assert_eq!(empty.release_shared(&cell, |c| c), Found::Shut);
        assert!(cell.try_borrow().is_err());
        assert_eq!(empty.release(&cell, |c| c, |_| true), Found::Released);
        assert!(cell.try_borrow_mut().is_ok());

        drop(cell);
        assert_eq!(Rc::strong_count(&held), 2, "it is never dropped");
    }
}
