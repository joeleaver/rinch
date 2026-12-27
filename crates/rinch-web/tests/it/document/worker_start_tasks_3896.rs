//! What an app's start function begins is the page's, not a worker's
//! (issue #3896).
//!
//! Every `rinch::worker` instance runs the app's start function again. The timers
//! and tasks it begins there must not run, its requests must not be sent and its
//! stores not opened, though a message is already waiting for the worker.
//!
//! wasm-bindgen's test runner leaves out a test program's start function, so
//! [`with_a_start_function`] adds one to the glue the worker loads. The rest is
//! real: rinch's loader, the mark it makes, the instance and the message.

use std::cell::{Cell, RefCell};

use crate::page_frame::page_test;
use crate::support::turn::next_task;
use rinch::worker::{Replies, Worker, WorkerEvent, is_worker};
use rinch_core::set_timeout;
use rinch_core::task::{sleep, spawn_local};
use rinch_http::{Request, fetch, fetch_async};
use rinch_storage::open_app_store;
use wasm_bindgen::prelude::*;

thread_local! {
    /// The outcomes of the start function's request and of its store.
    static SENT: RefCell<Option<String>> = const { RefCell::new(None) };
    static OPENED: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Whether the start function's timer or task ran.
    static RAN: Cell<bool> = const { Cell::new(false) };
}

/// A file the test server has: this crate's directory is its root.
const FILE: &str = "/tests/support/page_frame.js";

fn outcome<T, E: std::fmt::Display>(result: Result<T, E>) -> String {
    result.map_or_else(|e| e.to_string(), |_| "done".into())
}

/// The app's start function: `#[wasm_bindgen(start)] async fn main()`.
#[wasm_bindgen]
pub async fn app_start_3896() {
    assert!(is_worker(), "what an app asks to leave its page's work out");
    // Any number of turns of the microtask queue is still the start.
    for _ in 0..50 {
        let ready = js_sys::Promise::resolve(&JsValue::NULL);
        wasm_bindgen_futures::JsFuture::from(ready).await.unwrap();
    }
    rinch::install_web_runtime();
    spawn_local(async { RAN.set(true) });
    set_timeout(0, || RAN.set(true));
    fetch(Request::get(FILE), |r| SENT.set(Some(outcome(r))));
    let store = open_app_store("rinch-test-3896", "start").await;
    OPENED.set(Some(outcome(store)));
}

/// Have the workers `spawn` starts load glue whose `init` runs
/// [`app_start_3896`] once the module is up, as wasm-bindgen's runs a start
/// function.
fn with_a_start_function<T>(spawn: impl FnOnce() -> T) -> T {
    let js = |source: &str| {
        js_sys::Function::new_no_args(source)
            .call0(&JsValue::NULL)
            .unwrap()
    };
    js(r#"
        const real = Worker.prototype.postMessage;
        globalThis.__realPostMessage = real;
        Worker.prototype.postMessage = function (data, ...rest) {
          if (data.glue) {
            const glue = JSON.stringify(data.glue);
            const source = `
              import init, { app_start_3896 } from ${glue};
              export * from ${glue};
              export default async (options) => {
                const wasm = await init(options);
                app_start_3896();
                return wasm;
              };`;
            const blob = new Blob([source], { type: "text/javascript" });
            data.glue = URL.createObjectURL(blob);
          }
          return real.call(this, data, ...rest);
        };
    "#);
    let spawned = spawn();
    js("Worker.prototype.postMessage = globalThis.__realPostMessage;");
    spawned
}

/// Reports what became of the start function's work, and then of its own.
fn report(_: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        while SENT.with_borrow(Option::is_none) || OPENED.with_borrow(Option::is_none) {
            next_task().await;
        }
        replies.send(SENT.take().unwrap());
        replies.send(OPENED.take().unwrap());

        // The same calls work here, and give the start's time to have run.
        sleep(std::time::Duration::from_millis(1)).await;
        replies.send(outcome(fetch_async(Request::get(FILE)).await));
        replies.send(outcome(open_app_store("rinch-test-3896", "start").await));
        replies.send(format!("ran: {}", RAN.get()));
    });
}

#[page_test]
async fn what_the_start_function_begins_does_not_run_in_a_worker() {
    let worker = with_a_start_function(|| Worker::<String, String>::spawn(report));
    // Waiting in the worker before its instance is up.
    worker.send(String::new());

    let mut got = Vec::new();
    while got.len() < 5 {
        match worker.next().await {
            Some(WorkerEvent::Message(m)) => got.push(m),
            other => panic!("expected a reply after {got:?}, got {other:?}"),
        }
    }
    assert!(got[0].contains("before its first message"), "{got:?}");
    assert!(got[1].contains("before its first message"), "{got:?}");
    assert_eq!(got[2..], ["done", "done", "ran: false"], "{got:?}");
}
