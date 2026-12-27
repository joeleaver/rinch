//! What an app's start function leaves waiting is the page's, not a worker's
//! (issue #3896).
//!
//! Every `rinch::worker` instance runs the app's start function again. The timers
//! and tasks it begins there must not run, its requests must not be sent and its
//! stores not opened, neither when it installs the runtime
//! nor when the first message does: they are the page's work, once more in every
//! worker.
//!
//! This module's page has a wasm instance of its own with no runtime in it, as a
//! worker's is before its first message, so with the loader's mark made, the
//! start function's calls and then the loader's can be made here.

use std::cell::Cell;
use std::rc::Rc;

use crate::page_frame::page_test;
use crate::support::turn::next_task;
use rinch_core::set_timeout;
use rinch_core::task::{sleep, spawn_local};
use rinch_http::{Request, fetch_async};
use rinch_storage::open_app_store;
use wasm_bindgen::JsValue;

thread_local! {
    static HANDLED: Cell<bool> = const { Cell::new(false) };
}

/// A file the test server has: this crate's directory is its root.
const FILE: &str = "/tests/support/page_frame.js";

async fn services() -> (bool, bool) {
    (
        fetch_async(Request::get(FILE)).await.is_ok(),
        open_app_store("rinch-test-3896", "start").await.is_ok(),
    )
}

/// In place of `run_shim`: a handler that leaves a task with a timer in it.
fn shim(_handler: usize, _message: Vec<u8>) {
    spawn_local(async {
        sleep(std::time::Duration::from_millis(1)).await;
        assert_eq!(services().await, (true, true), "control: they work now");
        HANDLED.with(|h| h.set(true));
    });
}

#[page_test]
async fn what_the_start_function_begins_does_not_run_in_a_worker() {
    js_sys::Reflect::set(
        &js_sys::global(),
        &"__rinchWorkerScope".into(),
        &js_sys::Function::new_no_args("return { started: false };")
            .call0(&JsValue::NULL)
            .unwrap(),
    )
    .unwrap();
    let started = Rc::new(Cell::new(false));
    rinch::install_web_runtime();
    let s = started.clone();
    spawn_local(async move { s.set(true) });
    let s = started.clone();
    set_timeout(0, move || s.set(true));

    assert_eq!(services().await, (false, false));

    let shim: fn(usize, Vec<u8>) = shim;
    rinch::worker::__rinch_worker_run(shim as usize, 0, Vec::new());

    // Any browser task will do to wait on; the handler's own is the control.
    while !HANDLED.with(Cell::get) {
        next_task().await;
    }
    assert!(!started.get(), "the page's work ran in the worker");
}
