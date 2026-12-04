//! A page of its own for each module of a merged test program.
//!
//! The browser tests are grouped into a few programs because a program is dear
//! to start (wasm-bindgen's pass over the wasm, then a browser). But each test
//! file was written for a page and a wasm instance nothing else had used:
//! rinch keeps dozens of thread-locals, installs page-global listeners once,
//! and looks a browser's abilities up once. So a merged program runs each
//! module in an **iframe**: a fresh document, and a fresh instance of this same
//! wasm. Nothing crosses from one module to the next, in any order.
//!
//! [`page_test`] is `#[wasm_bindgen_test]` with that detour. In the program's
//! own page the test asks for its module's frame (made when the module
//! changes) and runs the same test there; in the frame its body runs. A failed
//! or timed-out test's frame is thrown away, so what it left half done reaches
//! no other test.

use std::future::Future;

pub use rinch_web_test_macro::page_test;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/tests/support/page_frame.js")]
extern "C" {
    fn in_frame() -> bool;
    async fn run_in_frame(module: &str, path: &str) -> JsValue;
}

/// What [`page_test`] makes of a test's body.
pub async fn run<F: Future<Output = ()>>(module: &str, path: &str, body: impl FnOnce() -> F) {
    if in_frame() {
        return body().await;
    }
    if let Some(failure) = run_in_frame(module, path).await.as_string() {
        panic!("in {module}'s page:\n{failure}");
    }
}
