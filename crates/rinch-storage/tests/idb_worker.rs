//! `IdbStore` in a dedicated web worker (issue #3896): a program that runs
//! where there is no `window`. How to run it: `idb.rs`.
#![cfg(target_arch = "wasm32")]

use rinch_storage::{Store, open_app_store};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_dedicated_worker);

#[wasm_bindgen_test]
async fn a_store_works_without_a_window() {
    assert!(
        js_sys::Reflect::get(&js_sys::global(), &"window".into())
            .unwrap()
            .is_undefined()
    );
    let store = open_app_store("rinch-storage-test-3896", "worker")
        .await
        .unwrap();
    store.delete("k").await.unwrap();
    assert_eq!(store.get("k").await.unwrap(), None);
    store.put("k", b"v").await.unwrap();
    assert_eq!(store.get("k").await.unwrap(), Some(b"v".to_vec()));
    assert_eq!(store.list("").await.unwrap(), vec!["k"]);
}
