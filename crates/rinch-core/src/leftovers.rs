//! What a panic on the web leaves held, and putting it back.
//!
//! On the web a panic is a trap: the engine takes the wasm frames off the stack
//! without running a destructor, and the page goes on with its next event in the same
//! instance. Whatever a cut frame held for the length of a call stays held: the open
//! batch, the running effect's borrow, the current owner, an editor's borrow.
//!
//! **The rule: once no JavaScript is on the stack, no rinch frame is alive, so anything
//! still held is a leftover, and all of it goes back to its ground state.** The browser
//! runs microtasks at exactly that point, and before the next event. So a panic (or any
//! error the page reports, which a JavaScript exception thrown through wasm is) queues
//! one microtask, and that does the reset. An event an app's callback dispatches
//! itself runs with that callback on the stack, so it is never mistaken for a new one,
//! and nothing is checked or paid for as long as nothing fails.
//!
//! State that is held for the length of a call into app code belongs here: a new
//! thread-local mark or depth gets a reset function, called from [`reset`] in this crate
//! and registered with [`on_reset`] in the others. Where rinch itself must go on after
//! the call, in the same turn, use [`attempt`](crate::attempt) instead.
//!
//! What was being **changed** when it was cut stays held, because it may be half
//! changed: a signal whose `update` closure panicked, an editor cut while it stored and
//! showed an edit. A standard-library `sort_by` cut in its comparison even leaves the
//! same element in a slice twice, so handing that out again would not be memory-safe.
//!
//! Builds that unwind run their destructors and install nothing.

use std::cell::RefCell;

/// Proof that no rinch code is on the stack, so that a borrow still taken belongs to a
/// frame that is gone. Handed to the reset functions.
pub struct StackEmpty(());

impl StackEmpty {
    /// # Safety
    ///
    /// No `Ref` or `RefMut` of a cell later given to the methods here may be alive or
    /// come alive again: it was forgotten, or its frame was cut by a trap.
    unsafe fn assume() -> Self {
        StackEmpty(())
    }

    /// End a borrow of `cell` that a cut frame left. For a value that what ran under
    /// the borrow could not leave half changed, or a closure that was being called.
    /// Whether there was one.
    pub fn release<T>(&self, cell: &RefCell<T>) -> bool {
        self.release_if(cell, |_| true)
    }

    /// [`release`](Self::release), if `may` says so of the value.
    pub fn release_if<T>(&self, cell: &RefCell<T>, may: impl FnOnce(&T) -> bool) -> bool {
        if cell.try_borrow_mut().is_ok() {
            return false;
        }
        // SAFETY: the borrow that is taken belongs to a frame that is gone (`assume`),
        // so nothing reads or writes the value but this function.
        if !may(unsafe { &*cell.as_ptr() }) {
            return false;
        }
        // SAFETY: as above, and a `RefCell` is interior-mutable, so it may be written
        // through a shared reference. The value is moved out and back in without
        // anything between that could panic, so it is never dropped twice.
        unsafe {
            let value = std::ptr::read(cell.as_ptr());
            std::ptr::write(std::ptr::from_ref(cell).cast_mut(), RefCell::new(value));
        }
        true
    }

    /// [`release`](Self::release) a **shared** borrow only: under it the value could
    /// not be changed. One taken to change the value stays.
    pub fn release_shared<T>(&self, cell: &RefCell<T>) -> bool {
        cell.try_borrow().is_ok() && self.release(cell)
    }
}

/// A crate's own reset.
type Reset = fn(&StackEmpty);

thread_local! {
    static RESETS: RefCell<Vec<Reset>> = const { RefCell::new(Vec::new()) };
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
/// the browser runs after a panic; public for tests that make a leftover by hand.
///
/// The answer is what was taken out and is the app's, whose `Drop` is app code: drop it
/// once this has returned.
///
/// # Safety
///
/// No rinch frame may be on this thread's stack: a borrow it holds would be ended
/// under it.
pub unsafe fn reset() -> impl Sized {
    // SAFETY: the caller's promise.
    let empty = &unsafe { StackEmpty::assume() };
    let disposal = crate::reactive::reset_leftovers(empty);
    crate::context::reset_leftovers();
    crate::dom::reset_leftovers();
    crate::events::reset_leftovers();
    crate::task::reset_leftovers();
    crate::worker_loop::reset_leftovers();
    let resets = RESETS.with(|r| r.borrow().clone());
    for reset in resets {
        reset(empty);
    }
    disposal
}

/// Watch for panics on this thread. On the web only; call it before app code runs.
/// Idempotent.
pub fn install() {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind")))]
    web::install();
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind")))]
mod web {
    use std::cell::Cell;
    use std::sync::Once;

    use wasm_bindgen::prelude::*;

    use super::reset;

    #[derive(Clone, Copy, PartialEq)]
    enum Stage {
        Idle,
        /// The microtask is queued. `flush`: it runs the effects left queued, too.
        Queued {
            flush: bool,
        },
        /// Resetting. A reset that is itself cut stays here, so it is not tried
        /// again and again.
        Resetting,
        /// Reset, and running app code: what was taken out is dropped, and the
        /// queued effects run.
        Settling,
    }

    thread_local! {
        static STAGE: Cell<Stage> = const { Cell::new(Stage::Idle) };
        static INSTALLED: Cell<bool> = const { Cell::new(false) };
        static ON_FAILURE: Closure<dyn FnMut(JsValue)> = Closure::new(|_| queue());
        static ON_EMPTY_STACK: Closure<dyn FnMut(JsValue)> = Closure::new(|_| run());
    }

    #[wasm_bindgen]
    extern "C" {
        /// The global scope's own, a page's or a worker's.
        #[wasm_bindgen(catch, js_name = addEventListener)]
        fn listen(event: &str, listener: &JsValue) -> Result<(), JsValue>;
    }

    pub(super) fn install() {
        if INSTALLED.replace(true) {
            return;
        }
        // The hook also hears a panic the page's own JavaScript catches.
        static HOOK: Once = Once::new();
        HOOK.call_once(|| {
            // `take_hook` panics during a panic, which on the web never ends.
            if std::thread::panicking() {
                return;
            }
            let before = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                queue();
                before(info);
            }));
        });
        // These hear a JavaScript exception thrown through wasm, and a panic once
        // the app has set a hook of its own.
        ON_FAILURE.with(|f| {
            for event in ["error", "unhandledrejection"] {
                let _ = listen(event, f.as_ref());
            }
        });
    }

    fn queue() {
        let flush = match STAGE.get() {
            Stage::Idle => true,
            // One of the queued effects failed. The rest wait for the next event, as
            // on the desktop; trying again here could go on for ever.
            Stage::Settling => false,
            Stage::Queued { .. } | Stage::Resetting => return,
        };
        STAGE.set(Stage::Queued { flush });
        ON_EMPTY_STACK.with(|f| {
            let _ = js_sys::Promise::resolve(&JsValue::UNDEFINED).then(f);
        });
    }

    fn run() {
        let flush = STAGE.replace(Stage::Resetting) == Stage::Queued { flush: true };
        // SAFETY: a microtask starts with an empty stack, so every rinch frame that
        // held something has returned or was cut.
        let taken_out = unsafe { reset() };
        STAGE.set(Stage::Settling);
        drop(taken_out);
        if flush {
            crate::reactive::batch(|| {});
        }
        STAGE.set(Stage::Idle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A forgotten borrow is what a cut frame leaves.
    #[test]
    fn a_forgotten_borrow_is_released_and_a_change_under_way_is_not() {
        // SAFETY: every borrow below is forgotten.
        let empty = unsafe { StackEmpty::assume() };
        let cell = RefCell::new(vec!["a".to_string()]);
        assert!(!empty.release(&cell), "nothing was held");

        std::mem::forget(cell.borrow());
        assert!(cell.try_borrow_mut().is_err());
        assert!(empty.release_shared(&cell));
        cell.borrow_mut().push("b".into());

        std::mem::forget(cell.borrow_mut());
        assert!(!empty.release_shared(&cell));
        assert!(!empty.release_if(&cell, |v| v.is_empty()));
        assert!(cell.try_borrow().is_err());
        assert!(empty.release(&cell));
        assert_eq!(*cell.borrow(), ["a", "b"]);
    }
}
