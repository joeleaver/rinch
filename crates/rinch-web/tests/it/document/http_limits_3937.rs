//! The limits of a request (issue #3937) in a browser: redirects refused, a
//! time limit, a size limit, and what can be done about addresses. The native
//! half is `rinch-http`'s `limits_3937` and its unit tests.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- document::http_limits_3937::
//! ```

use std::time::Duration;

use crate::page_frame::page_test;
use rinch::worker::{Replies, Worker, WorkerEvent};
use rinch_core::task::spawn_local;
use rinch_http::{HttpError, Redirects, Request, fetch_async, fetch_stream};
use wasm_bindgen::prelude::*;

/// A file the test server has: this crate's directory is its root.
const FILE: &str = "/tests/support/page_frame.js";

fn js(source: &str) -> JsValue {
    js_sys::Function::new_no_args(source)
        .call0(&JsValue::NULL)
        .unwrap()
}

/// Run `test` in a worker, whose `fetch` it may replace, and wait for it.
async fn in_a_worker(test: fn(String, &Replies<String>)) {
    let worker = Worker::<String, String>::spawn(test);
    worker.send(FILE.into());
    match worker.next().await {
        Some(WorkerEvent::Message(m)) => assert_eq!(m, "done"),
        other => panic!("expected a reply, got {other:?}"),
    }
}

/// The error of `request`, sent whole, as text: `HttpError` cannot be compared.
async fn error(request: Request) -> Option<String> {
    fetch_async(request).await.err().map(name)
}

fn name(e: HttpError) -> String {
    format!("{e:?}")
}

// --- size, and requests over the network ------------------------------------

async fn real_requests(url: String) {
    let get = || Request::get(url.clone());
    let whole = fetch_async(get()).await.unwrap();
    let size = whole.body.len() as u64;
    assert!(size > 100, "positive control: the file");

    // Every limit that lets it pass, at once.
    let limited = get()
        .redirects(Redirects::Refuse)
        .timeout(Duration::from_secs(60))
        .max_response_bytes(size);
    let same = fetch_async(limited).await.unwrap();
    assert_eq!((same.status, same.body), (whole.status, whole.body.clone()));

    let short = get().max_response_bytes(size - 1);
    assert_eq!(error(short.clone()).await, Some(name(HttpError::TooLarge)));
    let mut answer = fetch_stream(short).await.unwrap();
    let mut got = Vec::new();
    let end = loop {
        match answer.chunk().await {
            Ok(piece) => got.extend(piece.expect("an error comes before the end")),
            Err(e) => break e,
        }
    };
    assert_eq!(name(end), name(HttpError::TooLarge));
    assert_eq!(got, whole.body[..got.len()]);
    assert_eq!(got.len() as u64, size - 1, "the bytes allowed come first");
    let again = answer.chunk().await.err();
    assert_eq!(again.map(name), Some(name(HttpError::TooLarge)));

    // Not a limit, but what the docs of `Request::body` say of a browser.
    let with_body = error(get().body_str("x")).await.unwrap();
    assert!(with_body.starts_with("InvalidRequest"), "{with_body}");

    // The test server is this machine.
    let public = get().public_addresses_only();
    assert_eq!(
        error(public).await,
        Some(name(HttpError::AddressNotAllowed))
    );
}

#[page_test]
async fn limits_on_a_page() {
    let origin = js("return location.origin;").as_string().unwrap();
    real_requests(FILE.into()).await;
    real_requests(format!("{origin}{FILE}")).await;
}

fn limits(url: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        real_requests(url).await;
        replies.send("done".into());
    });
}

#[page_test]
async fn limits_in_a_worker() {
    in_a_worker(limits).await;
}

// --- redirects ---------------------------------------------------------------

/// The test server sends no redirect. This answers as the Fetch standard does
/// to one, for each `redirect` mode.
const REDIRECTING: &str = "self.fetch = (request) => { \
     self.mode = request.redirect; \
     self.signal = request.signal; \
     const manual = request.redirect === 'manual'; \
     const r = new Response(null); \
     Object.defineProperty(r, 'type', { value: manual ? 'opaqueredirect' : 'basic' }); \
     Object.defineProperty(r, 'status', { value: manual ? 0 : 200 }); \
     Object.defineProperty(r, 'url', { value: self.end }); \
     return Promise.resolve(r); };";

fn redirects(_: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        let mode = || js("return self.mode;").as_string().unwrap();
        js(REDIRECTING);
        js("self.end = 'https://example.com/end';");
        let get = || Request::get("https://example.com/");
        let refused = get().redirects(Redirects::Refuse);
        assert_eq!(
            error(refused.clone()).await,
            Some(name(HttpError::Redirected))
        );
        assert_eq!(mode(), "manual");
        let streamed = fetch_stream(refused).await.err().map(name);
        assert_eq!(streamed, Some(name(HttpError::Redirected)));

        assert!(fetch_async(get()).await.unwrap().ok());
        assert_eq!(mode(), "follow");
        let timed = get().timeout(Duration::from_secs(60));
        assert!(fetch_async(timed).await.unwrap().ok());
        assert_eq!(mode(), "follow");

        // Followed to a private address: made, but not handed over.
        let public = || get().public_addresses_only();
        assert!(fetch_async(public()).await.unwrap().ok());
        js("self.end = 'http://192.168.0.1/';");
        let withheld = error(public()).await;
        assert_eq!(withheld, Some(name(HttpError::AddressNotAllowed)));
        assert!(js("return self.signal.aborted;").is_truthy());
        replies.send("done".into());
    });
}

#[page_test]
async fn a_redirect_is_refused_and_told_apart() {
    in_a_worker(redirects).await;
}

// --- time ---------------------------------------------------------------------

/// A `fetch` that never answers, or whose body drips for ever; aborted, it
/// fails as a browser's does.
const SLOW: &str = "self.fetch = (request) => { \
     const signal = self.signal = request.signal; \
     if (request.url.endsWith('silent')) { \
       return new Promise((_, no) => signal.addEventListener('abort', () => no(signal.reason))); \
     } \
     const body = new ReadableStream({ start(c) { \
       const drip = setInterval(() => c.enqueue(new Uint8Array([1])), 5); \
       signal.addEventListener('abort', () => { clearInterval(drip); c.error(signal.reason); }); \
     } }); \
     return Promise.resolve(new Response(body)); };";

fn times_out(_: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        let aborted = || js("return self.signal.aborted;").is_truthy();
        js(SLOW);
        for path in ["/silent", "/drip"] {
            let request = Request::get(path).timeout(Duration::from_millis(80));
            assert_eq!(
                error(request).await,
                Some(name(HttpError::TimedOut)),
                "{path}"
            );
            assert!(aborted(), "{path}");
        }
        js("self.signal = undefined;");
        let none = Request::get("/drip").timeout(Duration::ZERO);
        assert_eq!(error(none).await, Some(name(HttpError::TimedOut)));
        assert!(js("return self.signal === undefined;").is_truthy(), "sent");

        // The longest limit is not mistaken for none.
        let long = Request::get("/drip").timeout(Duration::MAX);
        let mut answer = fetch_stream(long).await.unwrap();
        for _ in 0..3 {
            assert!(answer.chunk().await.unwrap().is_some());
        }
        assert!(!aborted());
        drop(answer);
        assert!(aborted());

        // An endless body is aborted at its size, also while the stream is held.
        let endless = Request::get("/drip").max_response_bytes(3);
        let mut held = fetch_stream(endless.clone()).await.unwrap();
        // More pieces than there may be: a limit that fails must not hang this.
        let mut pieces = 0;
        while held.chunk().await.is_ok() {
            pieces += 1;
            assert!(pieces <= 3, "the size limit does not hold");
        }
        assert!(aborted());
        drop(held);
        assert_eq!(error(endless).await, Some(name(HttpError::TooLarge)));
        assert!(aborted());
        replies.send("done".into());
    });
}

#[page_test]
async fn a_request_runs_out_of_time() {
    in_a_worker(times_out).await;
}

// --- addresses ------------------------------------------------------------------

fn addresses(_: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        js("self.sent = 0; self.fetch = () => { \
              self.sent++; return Promise.resolve(new Response('sent')); };");
        let sent = || js("return self.sent;").as_f64().unwrap();
        for host in [
            "127.0.0.1",
            "127.0.0.1.",
            "127.1",
            "2130706433",
            "0x7f.1",
            "0177.0.0.1",
            "0",
            "10.1.2.3",
            "169.254.169.254",
            "localhost",
            "LocalHost.",
            "a.localhost",
            "[::1]",
            "[::ffff:127.0.0.1]",
            "[fd00::1]",
        ] {
            let request = Request::get(format!("http://{host}/")).public_addresses_only();
            let refused = error(request).await;
            assert_eq!(refused, Some(name(HttpError::AddressNotAllowed)), "{host}");
        }
        assert_eq!(sent(), 0.0);
        // A name may lead anywhere: a browser does not say, and the docs do.
        for host in ["93.184.1.1", "[2606:4700::1111]", "router.test"] {
            let request = Request::get(format!("http://{host}/")).public_addresses_only();
            assert_eq!(fetch_async(request).await.unwrap().text(), "sent", "{host}");
        }
        assert_eq!(sent(), 3.0);
        replies.send("done".into());
    });
}

#[page_test]
async fn a_private_address_written_out_is_refused() {
    in_a_worker(addresses).await;
}
