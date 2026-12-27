//! Waiting for the browser, without naming a time.

use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(callback: &js_sys::Function, ms: i32) -> JsValue;
}

/// Let the browser run what is waiting. Call it in a loop until what the test
/// waits for has happened; `page_frame.js` fails a test that waits for ever.
pub async fn next_task() {
    let turn = js_sys::Promise::new(&mut |resolve, _| {
        set_timeout(&resolve, 0);
    });
    wasm_bindgen_futures::JsFuture::from(turn).await.unwrap();
}
