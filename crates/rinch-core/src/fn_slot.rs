//! A process-wide slot for a function pointer the platform installs.

use std::marker::PhantomData;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

/// Holds a function pointer `F`, or none.
///
/// A plain word rather than a mutex: it is read on a browser page's main
/// thread, which may not wait for a lock (#3895), and what it holds is copied
/// out, so nothing is held while the function runs.
pub(crate) struct FnSlot<F>(AtomicPtr<()>, PhantomData<F>);

/// Function pointers a [`FnSlot`] can hold.
///
/// # Safety
///
/// `from_raw(f.into_raw())` must be `f`, and `into_raw` never null.
pub(crate) unsafe trait FnPointer: Copy {
    fn into_raw(self) -> *mut ();
    /// # Safety
    ///
    /// `raw` must come from [`into_raw`](Self::into_raw) of the same type.
    unsafe fn from_raw(raw: *mut ()) -> Self;
}

macro_rules! fn_pointer {
    ($($f:ty),+ $(,)?) => {$(
        // SAFETY: a function pointer is one word, and never null.
        unsafe impl FnPointer for $f {
            fn into_raw(self) -> *mut () {
                self as *mut ()
            }
            unsafe fn from_raw(raw: *mut ()) -> Self {
                // SAFETY: the caller's promise.
                unsafe { std::mem::transmute::<*mut (), $f>(raw) }
            }
        }
    )+};
}
fn_pointer!(fn(Box<dyn FnOnce() + Send>), fn(u64, u32), fn(u64));

impl<F: FnPointer> FnSlot<F> {
    pub(crate) const fn new() -> Self {
        Self(AtomicPtr::new(ptr::null_mut()), PhantomData)
    }

    pub(crate) fn get(&self) -> Option<F> {
        let raw = self.0.load(Ordering::Acquire);
        // SAFETY: a non-null value was stored below, from an `F`.
        (!raw.is_null()).then(|| unsafe { F::from_raw(raw) })
    }

    pub(crate) fn set(&self, f: Option<F>) {
        self.0
            .store(f.map_or(ptr::null_mut(), F::into_raw), Ordering::Release);
    }

    pub(crate) fn set_if_unset(&self, f: F) {
        let _ = self.0.compare_exchange(
            ptr::null_mut(),
            f.into_raw(),
            Ordering::AcqRel,
            Ordering::Relaxed,
        );
    }
}
