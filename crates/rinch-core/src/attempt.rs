//! Calling an app's code and getting control back also when it panics, on every
//! platform.
//!
//! A `Drop` guard is not enough for that on the web. There a panic is a trap: the
//! JavaScript engine takes the wasm frames off the stack without running a single
//! destructor, up to the JavaScript that called in, and `std::thread::panicking()`
//! stays `true` for the life of the page. The next event then runs in the same
//! instance, with every flag a guard should have cleared still set. So library code
//! that marks "the app is being called" clears the mark after [`attempt`], not in a
//! `Drop`, where it goes on itself after the call. What only has to be right by the
//! next event is put back by [`leftovers`](crate::leftovers), without a cost per call.

/// What cut a call short: a panic, or on the web also a JavaScript exception thrown
/// through it. Go on with it by [`Cut::resume`] once the state is right again.
#[must_use = "a cut that is not resumed hides the panic from the caller"]
pub struct Cut(platform::Cause);

impl Cut {
    /// Let the panic go on, as if [`attempt`] had not stopped it. The panic hook is
    /// not run again. On the web nothing of the frames up to the next `attempt` (or
    /// the event listener) is dropped, as after any panic there.
    pub fn resume(self) -> ! {
        platform::resume(self.0)
    }
}

/// Run `f`. `Err` when a panic cut it short.
///
/// Native builds that unwind use `catch_unwind`. On the web `f` is called through a
/// JavaScript function inside a JavaScript `try`, which the engine leaves by its
/// `catch` when the wasm above it traps. What `f` itself held (a `RefCell` borrow, a
/// guard) is not released there: put `attempt` right around the app's closure and
/// keep rinch's own guards outside of it.
pub fn attempt<R>(f: impl FnOnce() -> R) -> Result<R, Cut> {
    platform::attempt(f).map_err(Cut)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind"))))]
mod platform {
    pub(super) type Cause = Box<dyn std::any::Any + Send>;

    pub(super) fn attempt<R>(f: impl FnOnce() -> R) -> Result<R, Cause> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
    }

    pub(super) fn resume(cause: Cause) -> ! {
        std::panic::resume_unwind(cause)
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(panic = "unwind")))]
mod platform {
    use wasm_bindgen::prelude::*;

    pub(super) type Cause = JsValue;

    #[wasm_bindgen]
    extern "C" {
        /// `Reflect.apply(f, undefined, [])`: a JavaScript function that calls `f`.
        /// `catch` puts the `try` around it.
        #[wasm_bindgen(catch, js_namespace = Reflect, js_name = apply)]
        fn call(f: &mut dyn FnMut(), this: &JsValue, args: &js_sys::Array) -> Result<(), JsValue>;
    }

    pub(super) fn attempt<R>(f: impl FnOnce() -> R) -> Result<R, Cause> {
        let mut f = Some(f);
        let mut answer = None;
        call(
            &mut || answer = f.take().map(|f| f()),
            &JsValue::UNDEFINED,
            &js_sys::Array::new(),
        )?;
        Ok(answer.expect("the call returned, so `f` did"))
    }

    pub(super) fn resume(cause: Cause) -> ! {
        wasm_bindgen::throw_val(cause)
    }
}
