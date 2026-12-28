//! HTTP, storage, timers and tasks inside a web worker, which has no `window`
//! (issue #3896).
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- document::worker_services_3896::
//! ```

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use crate::page_frame::page_test;
use crate::support::turn::next_task;
use rinch::worker::{Replies, Worker, WorkerEvent};
use rinch_core::task::{sleep, spawn_local};
use rinch_core::{clear_interval, set_interval, set_timeout};
use rinch_http::{Request, fetch, fetch_async, fetch_stream};
use rinch_storage::{Store, open_app_store};
use wasm_bindgen::prelude::*;

/// A file the test server has: this crate's directory is its root.
const FILE: &str = "/tests/support/page_frame.js";
const APP: &str = "rinch-test-3896";

/// The worker's next reply. Panics on an error, or a worker that has ended.
async fn reply(worker: &Worker<String, String>) -> String {
    match worker.next().await {
        Some(WorkerEvent::Message(m)) => m,
        other => panic!("expected a reply, got {other:?}"),
    }
}

/// Run `handler` on `message` and return its first reply.
async fn ask(handler: fn(String, &Replies<String>), message: &str) -> String {
    let worker = Worker::<String, String>::spawn(handler);
    worker.send(message.into());
    reply(&worker).await
}

fn js(source: &str) -> JsValue {
    js_sys::Function::new_no_args(source)
        .call0(&JsValue::NULL)
        .unwrap()
}

/// Poll `future` once.
fn poll_once<F: Future>(future: std::pin::Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

// --- the issue's own list -------------------------------------------------

/// Calls `each` with 1, 2, … on a repeating timer, and stops it at `last`.
fn ticks(last: u32, each: impl Fn(u32) + 'static) {
    let interval = Rc::new(Cell::new(None));
    let (i, count) = (interval.clone(), Cell::new(0));
    interval.set(Some(set_interval(5, move || {
        count.set(count.get() + 1);
        if count.get() == last {
            clear_interval(i.get().unwrap());
        }
        each(count.get());
    })));
}

/// Fetches `url`, saves it, reads it back, then ticks three times.
fn fetch_save_tick(url: String, replies: &Replies<String>) {
    assert!(web_sys::window().is_none(), "a worker has no window");
    let replies = replies.clone();
    spawn_local(async move {
        let file = fetch_async(Request::get(url)).await.unwrap();
        assert!(file.ok(), "{}", file.status);
        let store = open_app_store(APP, "files").await.unwrap();
        store.put("file", &file.body).await.unwrap();
        let back = store.get("file").await.unwrap().expect("saved");
        replies.send(String::from_utf8(back).unwrap());

        let r = replies.clone();
        ticks(3, move |n| r.send(format!("tick {n}")));
        // As fast and twice as many: a fourth of the others would come first.
        ticks(6, move |n| {
            if n == 6 {
                replies.send("no fourth tick".into());
            }
        });
    });
}

#[page_test]
async fn a_worker_fetches_a_file_saves_it_and_runs_a_repeating_timer() {
    let expected = fetch_async(Request::get(FILE)).await.unwrap().text();
    assert!(expected.contains("in_frame"), "positive control: the file");

    let worker = Worker::<String, String>::spawn(fetch_save_tick);
    worker.send(FILE.into());
    assert_eq!(reply(&worker).await, expected);
    for tick in ["tick 1", "tick 2", "tick 3", "no fourth tick"] {
        assert_eq!(reply(&worker).await, tick);
    }

    // The page opens the same store and reads what the worker saved.
    let store = open_app_store(APP, "files").await.unwrap();
    let saved = store.get("file").await.unwrap().expect("shared");
    assert_eq!(String::from_utf8(saved).unwrap(), expected);
}

// --- streamed bodies and cancelling ---------------------------------------

/// Replaces the worker's `fetch` with one whose body the test feeds by hand.
const FAKE_FETCH: &str = "self.fetch = (request) => { \
     self.signal = request.signal; \
     const body = new ReadableStream({ start(c) { self.feed = c; } }); \
     return Promise.resolve(new Response(body, { status: 201, headers: { 'x-a': 'b' } })); };";

fn streams(url: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        // A real body, over the network, in pieces that add up to the file.
        let whole = fetch_async(Request::get(url.clone())).await.unwrap();
        let real = fetch_stream(Request::get(url)).await.unwrap();
        assert!(real.ok());
        assert_eq!(real.into_response().await.unwrap().body, whole.body);

        js(FAKE_FETCH);
        let mut answer = fetch_stream(Request::get("/any")).await.unwrap();
        assert_eq!((answer.status, answer.header("X-A")), (201, Some("b")));
        // A piece is handed over while the body is still open.
        js("self.feed.enqueue(new Uint8Array([1, 2]));");
        assert_eq!(answer.chunk().await.unwrap(), Some(vec![1, 2]));
        // Giving up a wait loses nothing.
        assert!(poll_once(pin!(answer.chunk())).is_pending());
        js("self.feed.enqueue(new Uint8Array([3]));");
        assert_eq!(answer.chunk().await.unwrap(), Some(vec![3]));
        // A body that breaks off is an error, however often it is asked.
        js("self.feed.error(new Error('cut'));");
        assert!(answer.chunk().await.is_err());
        assert!(answer.chunk().await.is_err());

        // And one that ends, ends.
        let mut answer = fetch_stream(Request::get("/any")).await.unwrap();
        js("self.feed.close();");
        assert_eq!(answer.chunk().await.unwrap(), None);
        assert_eq!(answer.chunk().await.unwrap(), None);
        replies.send("streamed".into());
    });
}

#[page_test]
async fn a_worker_reads_a_body_as_it_arrives() {
    assert_eq!(ask(streams, FILE).await, "streamed");
}

fn cancels(_: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        let aborted = || js("return self.signal.aborted;").as_bool().unwrap();
        // Dropped with its body still open.
        js(FAKE_FETCH);
        let answer = fetch_stream(Request::get("/any")).await.unwrap();
        assert!(!aborted(), "positive control: it is running");
        drop(answer);
        assert!(aborted(), "dropping the answer aborts it");

        // Dropped before there is an answer.
        js("self.fetch = (r) => { self.signal = r.signal; return new Promise(() => {}); };");
        {
            let mut waiting = pin!(fetch_stream(Request::get("/any")));
            assert!(poll_once(waiting.as_mut()).is_pending());
            assert!(!aborted(), "positive control: it is running");
        }
        assert!(aborted(), "dropping the wait aborts it");
        replies.send("cancelled".into());
    });
}

#[page_test]
async fn dropping_a_streamed_request_cancels_it() {
    assert_eq!(ask(cancels, "").await, "cancelled");
}

// --- storage --------------------------------------------------------------

/// Gives up waiting for a write that has begun, and goes on.
fn abandons_a_put(_: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        let store = open_app_store(APP, "abandoned").await.unwrap();
        store.delete("k").await.unwrap();
        assert!(poll_once(pin!(store.put("k", b"v"))).is_pending());
        // Begun later, so it waits for that write.
        let value = store.get("k").await.unwrap();
        // The abandoned write's `complete` event has come by now. Had it reached
        // a dropped closure, the worker would have ended with an error instead.
        replies.send(format!("{value:?}"));
    });
}

#[page_test]
async fn a_write_nobody_waits_for_still_happens() {
    assert_eq!(
        ask(abandons_a_put, "").await,
        format!("{:?}", Some(b"v".to_vec()))
    );
}

fn without_indexed_db(_: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        js("Object.defineProperty(self, 'indexedDB', { value: undefined });");
        let error = open_app_store(APP, "none").await.err();
        replies.send(error.map_or("opened".into(), |e| e.to_string()));
    });
}

#[page_test]
async fn storage_that_cannot_work_says_so() {
    assert_eq!(
        ask(without_indexed_db, "").await,
        "storage unavailable: IndexedDB not available"
    );
}

// --- the end of a worker --------------------------------------------------

/// Ticks for ever on the `BroadcastChannel` named by the message.
fn ticks_for_ever(channel: String, _: &Replies<String>) {
    let channel = web_sys::BroadcastChannel::new(&channel).unwrap();
    set_interval(5, move || channel.post_message(&JsValue::NULL).unwrap());
}

/// Counts what arrives on a channel.
struct Ticks {
    count: Rc<Cell<u32>>,
    channel: web_sys::BroadcastChannel,
    _on_message: Closure<dyn FnMut()>,
}

impl Ticks {
    fn on(name: &str) -> Self {
        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        let on_message = Closure::<dyn FnMut()>::new(move || c.set(c.get() + 1));
        let channel = web_sys::BroadcastChannel::new(name).unwrap();
        channel.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        Self {
            count,
            channel,
            _on_message: on_message,
        }
    }

    /// Wait for `n` more.
    async fn more(&self, n: u32) {
        let until = self.count.get() + n;
        while self.count.get() < until {
            next_task().await;
        }
    }
}

impl Drop for Ticks {
    fn drop(&mut self) {
        self.channel.close();
    }
}

#[page_test]
async fn a_workers_timers_end_with_it() {
    let (ended, control) = (Ticks::on("3896-ended"), Ticks::on("3896-control"));
    let worker = Worker::<String, String>::spawn(ticks_for_ever);
    let going = Worker::<String, String>::spawn(ticks_for_ever);
    worker.send("3896-ended".into());
    going.send("3896-control".into());
    ended.more(2).await;
    control.more(2).await;

    worker.terminate();
    // What was already on its way arrives; then nothing, while the other ticks on.
    control.more(10).await;
    let at_end = ended.count.get();
    control.more(20).await;
    assert_eq!(ended.count.get(), at_end);
}

/// Leaves one piece of work, which panics.
fn panics_later(how: String, replies: &Replies<String>) {
    let replies = replies.clone();
    match how.as_str() {
        "timer" => {
            set_timeout(1, || panic!("in a timer"));
        }
        "task" => {
            spawn_local(async {
                sleep(Duration::from_millis(1)).await;
                panic!("in a task");
            });
        }
        "request" => fetch(Request::get("data:,x"), |_| panic!("in a callback")),
        _ => {
            set_timeout(1, move || replies.send("fine".into()));
        }
    }
}

#[page_test]
async fn a_panic_after_the_handler_ends_the_worker() {
    assert_eq!(ask(panics_later, "nothing").await, "fine");
    for how in ["timer", "task", "request"] {
        let worker = Worker::<String, String>::spawn(panics_later);
        worker.send(how.into());
        let event = worker.next().await;
        assert!(
            matches!(&event, Some(WorkerEvent::Error(_))),
            "{how}: {event:?}"
        );
        assert!(worker.is_ended(), "{how}");
        assert_eq!(worker.next().await, None, "{how}");
    }
}

/// A timer that panics, and one due right after it that would speak.
fn panics_then_speaks(channel: String, _: &Replies<String>) {
    let channel = web_sys::BroadcastChannel::new(&channel).unwrap();
    set_timeout(0, || panic!("first"));
    set_timeout(0, move || channel.post_message(&JsValue::NULL).unwrap());
}

/// The panic stopped the instance halfway through something: the worker itself
/// stops there, without waiting for the page to hear of it.
#[page_test]
async fn nothing_runs_in_a_worker_after_a_panic() {
    let (after, control) = (Ticks::on("3896-after"), Ticks::on("3896-going"));
    let worker = Worker::<String, String>::spawn(panics_then_speaks);
    worker.send("3896-after".into());
    assert!(matches!(worker.next().await, Some(WorkerEvent::Error(_))));

    let going = Worker::<String, String>::spawn(ticks_for_ever);
    going.send("3896-going".into());
    control.more(10).await;
    assert_eq!(after.count.get(), 0);
}

// --- polled signals -------------------------------------------------------

/// A worker that installs the whole runtime samples polls as a page does, in a
/// scope with animation frames or without.
fn polls(frames: String, replies: &Replies<String>) {
    use rinch_core::reactive::{Effect, PollRate, poll_signal};
    assert!(js("return !!self.requestAnimationFrame;").is_truthy());
    if frames == "no frames" {
        js("self.requestAnimationFrame = undefined;"); // as in a shared worker
    }
    rinch::install_web_runtime();
    let source = Rc::new(Cell::new(0));
    let s = source.clone();
    let polled = poll_signal(move || s.get(), PollRate::EveryFrame);
    let replies = replies.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    Effect::new(move || {
        seen.borrow_mut().push(polled.get());
        if polled.get() == 1 {
            replies.send(format!("{:?}", seen.borrow()));
        }
    });
    source.set(1);
}

#[page_test]
async fn a_worker_can_drain_polls() {
    assert_eq!(ask(polls, "frames").await, "[0, 1]");
    assert_eq!(ask(polls, "no frames").await, "[0, 1]");
}
