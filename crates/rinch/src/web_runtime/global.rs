//! The browser's scheduling functions, called on the global scope this code
//! runs in: a page's `window` or a web worker's `self` (issue #3896).
//!
//! `web_sys::window()` answers `None` in a worker, though every one of these
//! exists there. Named without an object, JavaScript finds them on whichever
//! global scope it is in. `catch`, because a scope may lack one: an animation
//! frame in a shared worker, a timer in an audio worklet.

use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_name = setTimeout)]
    pub(crate) fn set_timeout(callback: &js_sys::Function, ms: i32) -> Result<i32, JsValue>;

    #[wasm_bindgen(catch, js_name = clearTimeout)]
    fn try_clear_timeout(handle: i32) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, js_name = requestAnimationFrame)]
    pub(crate) fn request_animation_frame(callback: &js_sys::Function) -> Result<i32, JsValue>;

    #[wasm_bindgen(catch, js_name = cancelAnimationFrame)]
    fn try_cancel_animation_frame(handle: i32) -> Result<(), JsValue>;
}

/// Withdraw a timeout. Where there is no `clearTimeout` nothing was ever set.
pub(crate) fn clear_timeout(handle: i32) {
    let _ = try_clear_timeout(handle);
}

/// Withdraw an animation frame, as [`clear_timeout`] does a timeout.
pub(crate) fn cancel_animation_frame(handle: i32) {
    let _ = try_cancel_animation_frame(handle);
}
