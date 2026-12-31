//! The mark on a value that a cut frame was using.

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind")))]
use std::cell::Cell;

/// Which panic cut a call that was using the value this lies beside, if one did.
/// Nothing at all in a build that unwinds.
#[derive(Default)]
pub struct Scar {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind")))]
    panic: Cell<Option<&'static str>>,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind")))]
impl Scar {
    /// Mark the value, with the panic last heard of.
    pub fn mark(&self) {
        if self.panic.get().is_none() {
            self.panic.set(Some(super::web::last_panic()));
        }
    }

    /// [`mark`](Self::mark), and log `what` ended with the panic that ended it.
    pub fn mark_ended(&self, what: &str) {
        self.mark();
        let panic = self.panic.get().unwrap_or_default();
        tracing::error!("rinch: {what}. The panic: {panic}");
    }

    /// The panic, if the value is marked.
    pub fn panic(&self) -> Option<&'static str> {
        self.panic.get()
    }

    /// Dispose of `old`, which another value has just taken the place of: leaked if it
    /// is marked (rule 2 of the [module](super)), and the mark goes with it.
    pub fn retire<T>(&self, old: T) {
        match self.panic.take() {
            Some(_) => std::mem::forget(old),
            None => drop(old),
        }
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind"))))]
impl Scar {
    /// Mark the value: nothing to do in a build that unwinds.
    pub fn mark(&self) {}

    /// Nothing to do in a build that unwinds.
    pub fn mark_ended(&self, _what: &str) {}

    /// Always `None` in a build that unwinds.
    #[inline(always)]
    pub fn panic(&self) -> Option<&'static str> {
        None
    }

    /// Drop `old`.
    #[inline(always)]
    pub fn retire<T>(&self, old: T) {
        drop(old);
    }
}
