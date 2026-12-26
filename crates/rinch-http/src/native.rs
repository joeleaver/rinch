//! Native (non-wasm) HTTP implementation backed by blocking `ureq`.
//!
//! [`fetch_blocking`] is the core: a synchronous request on the **calling** thread
//! using the shared process-wide agent (cookie jar + connection pool). It is the
//! right entry point for code already running off the main thread — e.g. rinch's
//! `NetworkImageLoader`, which runs on the image-decode thread and shares this
//! agent so authenticated image URLs carry the session cookie.
//!
//! The asynchronous [`fetch`] layers UI-thread delivery on top: it runs
//! `fetch_blocking` on a spawned thread and resumes the callback on the main (UI)
//! thread via rinch-core's main-thread callback parking
//! ([`park_main_callback`]). The callback is parked
//! main-thread-side and only the (`Send`) id + result cross the thread boundary, so
//! it need not be `Send` and can capture `!Send` UI state (an `Rc`-based editor
//! handle, a `Signal`).
//!
//! # When a request is given up on
//!
//! What is limited is **silence**, never the whole request ([`Limits`]): a large
//! download or upload over a slow connection takes the time it needs, and one that
//! stops moving fails within a minute.

use std::sync::OnceLock;
use std::time::Duration;

use rinch_core::{HostThread, park_main_callback, resume_main_callback};

use crate::{Credentials, HttpCallback, HttpError, Method, Request, Response};

/// Issue `request` off the calling thread and deliver the result to `on_done` on
/// the main (UI) thread.
///
/// Call from the main thread (the one the rinch runtime registered via
/// `register_main_thread`): `on_done` is parked main-thread-side and resumed there,
/// so it is invoked on the main thread and need not be `Send`. The result is hopped
/// back to the thread that called `fetch` ([`HostThread`]: the main thread in an
/// app, the test's own thread under `rinch::testing::TestApp`, #3201), through
/// the runtime's cross-thread dispatcher where one is registered.
pub fn fetch(request: Request, on_done: impl HttpCallback) {
    // Park the (!Send) callback on the main thread; only the id + Send result
    // travel to the worker and back, to the thread whose registry holds it.
    let id = park_main_callback::<Result<Response, HttpError>>(on_done);
    let home = HostThread::current();
    std::thread::spawn(move || {
        let result = fetch_blocking(request);
        home.run(move || resume_main_callback(id, result));
    });
}

/// Issue `request` **synchronously on the calling thread** and return the result.
///
/// The blocking core [`fetch`] builds on. Because it neither spawns a thread nor
/// touches the main-thread machinery, it is safe (and intended) to call from a
/// worker thread that wants to share the process-wide agent — its cookie jar,
/// connection pool and timeouts. rinch's `NetworkImageLoader` uses this so image
/// loads reuse the app's session instead of a fresh, cookie-less agent per call.
///
/// Only silence is limited: a request that stops moving fails within a minute, one that
/// keeps moving takes the time it needs.
pub fn fetch_blocking(request: Request) -> Result<Response, HttpError> {
    match request.credentials {
        // `Omit`: use a throwaway agent with its own empty cookie jar, so no
        // cookies are sent or persisted — matching the web `credentials: "omit"`
        // mode rather than silently attaching the shared jar's cookies.
        Credentials::Omit => do_request(
            &ureq::Agent::new_with_config(agent_config(LIMITS)),
            LIMITS,
            request,
        ),
        // `SameOrigin` (default) / `Include` share the process-wide agent + jar.
        Credentials::SameOrigin | Credentials::Include => do_request(agent(), LIMITS, request),
    }
}

/// Clear the shared agent's cookie jar — e.g. on logout / session reset.
///
/// A no-op if no request has been made yet (the agent is created lazily). Only
/// affects the shared agent used by non-`Omit` requests.
pub fn clear_cookies() {
    if let Some(agent) = AGENT.get() {
        agent.cookie_jar_lock().clear();
    }
}

/// The process-wide agent.
///
/// Shared (rather than built per request) for two reasons: ureq's **cookie jar
/// lives on the agent**, so session cookies only persist across requests if the
/// agent does — and a fresh agent per request also throws away connection
/// pooling/keep-alive. `Agent` is internally `Arc`-based, so sharing it across the
/// request threads is cheap and its jar is shared.
static AGENT: OnceLock<ureq::Agent> = OnceLock::new();

fn agent() -> &'static ureq::Agent {
    AGENT.get_or_init(|| ureq::Agent::new_with_config(agent_config(LIMITS)))
}

/// How long a request may go without anything moving.
#[derive(Clone, Copy)]
struct Limits {
    /// Looking the host up, and connecting to it (TLS included): each in all.
    connect: Duration,
    /// Each wait for the server to take or to send something. It starts again
    /// whenever some bytes move, so it says nothing of how long the whole takes.
    silence: Duration,
    /// The slowest upload allowed for, in bytes a second (see [`Limits::for_read`]).
    slowest_upload: usize,
}

const LIMITS: Limits = Limits {
    connect: Duration::from_secs(30),
    silence: Duration::from_secs(60),
    slowest_upload: 4 * 1024,
};

/// The most of an upload taken to be still on its way once all of it is written.
const MOST_UNSENT: usize = 1024 * 1024;

impl Limits {
    /// The longest wait for the server to send something, with `sending` bytes of body
    /// going up first. The last of an upload is written once the system has taken it,
    /// not once it has gone out, so on a slow connection the answer cannot begin for
    /// some time after: that much of the body is given the time it needs.
    fn for_read(&self, sending: usize) -> Duration {
        let unsent = sending.min(MOST_UNSENT) as f64;
        self.silence + Duration::from_secs_f64(unsent / self.slowest_upload as f64)
    }
}

fn agent_config(limits: Limits) -> ureq::config::Config {
    ureq::config::Config::builder()
        // Do NOT treat non-2xx as an error: a 404/500 with a body round-trips into
        // `Ok(Response { .. })` so callers can read error JSON out of 4xx/5xx bodies.
        .http_status_as_error(false)
        // ureq defaults to NO timeouts. A general HTTP primitive must not let a
        // hung/half-open server block a request thread (and leak its parked
        // callback) forever.
        .timeout_resolve(Some(limits.connect))
        .timeout_connect(Some(limits.connect))
        .timeout_per_write(Some(limits.silence))
        .timeout_per_read(Some(limits.silence))
        .build()
}

fn do_request(
    agent: &ureq::Agent,
    limits: Limits,
    request: Request,
) -> Result<Response, HttpError> {
    let url = request.url.as_str();

    // `get`/`delete` produce a bodyless builder (`.call()`); `post`/`put`/`patch`
    // produce a body builder (`.send(..)`). Both yield `Result<http::Response<Body>>`.
    let response = match request.method {
        Method::Get => {
            let mut builder = agent.get(url);
            for (k, v) in &request.headers {
                builder = builder.header(k, v);
            }
            builder.call()
        }
        Method::Delete => {
            let mut builder = agent.delete(url);
            for (k, v) in &request.headers {
                builder = builder.header(k, v);
            }
            builder.call()
        }
        Method::Post | Method::Put | Method::Patch => {
            let mut builder = match request.method {
                Method::Post => agent.post(url),
                Method::Put => agent.put(url),
                _ => agent.patch(url),
            };
            for (k, v) in &request.headers {
                builder = builder.header(k, v);
            }
            match request.body {
                Some(bytes) => builder
                    .config()
                    .timeout_per_read(Some(limits.for_read(bytes.len())))
                    .build()
                    .send(&bytes[..]),
                None => builder.send_empty(),
            }
        }
    };

    let response = response.map_err(map_ureq_error)?;

    let status = response.status().as_u16();

    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                value.to_str().unwrap_or_default().to_string(),
            )
        })
        .collect();

    let body = response
        .into_body()
        .read_to_vec()
        .map_err(|e| HttpError::Body(e.to_string()))?;

    Ok(Response {
        status,
        headers,
        body,
    })
}

/// Map a ureq error to [`HttpError`].
///
/// With `http_status_as_error(false)`, a non-2xx status never reaches here. URL /
/// request-construction failures map to [`HttpError::InvalidRequest`] (matching the
/// web target, which reports the same class as `InvalidRequest`); everything else
/// is a transport/protocol failure ([`HttpError::Network`]).
fn map_ureq_error(err: ureq::Error) -> HttpError {
    match err {
        ureq::Error::BadUri(msg) => HttpError::InvalidRequest(msg),
        ureq::Error::Http(e) => HttpError::InvalidRequest(e.to_string()),
        other => HttpError::Network(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Instant;

    const QUICK: Limits = Limits {
        connect: Duration::from_secs(5),
        silence: Duration::from_millis(500),
        slowest_upload: 1024 * 1024,
    };

    /// A server for one request: its url, and what `serve` makes of the connection. The
    /// connection stays open until the client lets it go.
    fn server<T: Send + 'static>(
        serve: impl FnOnce(&mut TcpStream) -> T + Send + 'static,
    ) -> (String, std::thread::JoinHandle<T>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let out = serve(&mut stream);
            stream
                .set_read_timeout(Some(Duration::from_secs(20)))
                .unwrap();
            let _ = std::io::copy(&mut stream, &mut std::io::sink());
            out
        });
        (url, handle)
    }

    /// The request's headers (and whatever of its body came with them).
    fn read_headers(stream: &mut TcpStream) -> Vec<u8> {
        let mut got = Vec::new();
        let mut buf = [0; 1024];
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0, "the request ended early");
            got.extend_from_slice(&buf[..n]);
        }
        got
    }

    fn run(request: Request) -> (Result<Response, HttpError>, Duration) {
        let agent = ureq::Agent::new_with_config(agent_config(QUICK));
        let began = Instant::now();
        let result = do_request(&agent, QUICK, request);
        (result, began.elapsed())
    }

    /// Given up on after the silence, and not long after.
    fn gave_up_in_time(took: Duration, at_least: Duration) {
        assert!(took >= at_least, "{took:?}");
        assert!(took < at_least + Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn a_slow_but_steady_answer_takes_the_time_it_needs() {
        let (url, _server) = server(|s| {
            read_headers(s);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n")
                .unwrap();
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(100));
                s.write_all(b"x").unwrap();
            }
        });
        let (result, took) = run(Request::get(url));
        assert_eq!(result.expect("a steady answer").body, [b'x'; 20]);
        assert!(
            took > QUICK.silence * 3,
            "{took:?}: the server was not slow"
        );
    }

    #[test]
    fn a_server_that_never_answers_is_given_up_on() {
        let (url, _server) = server(|s| {
            read_headers(s);
        });
        let (result, took) = run(Request::get(url));
        assert!(matches!(result, Err(HttpError::Network(_))), "{result:?}");
        gave_up_in_time(took, QUICK.silence);
    }

    #[test]
    fn an_answer_that_stops_halfway_is_given_up_on() {
        let (url, _server) = server(|s| {
            read_headers(s);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\nxxx")
                .unwrap();
        });
        let (result, took) = run(Request::get(url));
        assert!(matches!(result, Err(HttpError::Body(_))), "{result:?}");
        gave_up_in_time(took, QUICK.silence);
    }

    /// More than the system takes in at once, so that the writes themselves have to wait.
    const LARGE: usize = 24 * 1024 * 1024;

    #[test]
    fn a_slow_but_steady_upload_takes_the_time_it_needs() {
        let (url, server) = server(|s| {
            let head = read_headers(s);
            let end = head.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            let mut got = head.len() - end;
            let mut buf = vec![0; 1024 * 1024];
            while got < LARGE {
                std::thread::sleep(Duration::from_millis(100));
                // A megabyte or so each time.
                let until = got + buf.len();
                while got < until.min(LARGE) {
                    got += s.read(&mut buf).unwrap();
                }
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
            got
        });
        let (result, took) = run(Request::post(url).body(vec![b'x'; LARGE]));
        assert_eq!(result.expect("a steady upload").body, b"ok");
        assert!(
            took > QUICK.silence * 3,
            "{took:?}: the server was not slow"
        );
        assert_eq!(server.join().unwrap(), LARGE);
    }

    #[test]
    fn a_stalled_upload_is_given_up_on() {
        let (url, _server) = server(|s| {
            read_headers(s);
            // Nothing more is read, for longer than any wait below.
            std::thread::sleep(Duration::from_secs(10));
        });
        let (result, took) = run(Request::post(url).body(vec![b'x'; LARGE]));
        assert!(matches!(result, Err(HttpError::Network(_))), "{result:?}");
        gave_up_in_time(took, QUICK.silence);
    }

    #[test]
    fn the_answer_to_an_upload_is_waited_for_as_long_as_the_rest_may_take_to_go() {
        assert_eq!(LIMITS.for_read(0), Duration::from_secs(60));
        assert_eq!(LIMITS.for_read(400 * 1024), Duration::from_secs(160));
        // No more of it can be waiting to go than the system holds.
        assert_eq!(LIMITS.for_read(MOST_UNSENT), LIMITS.for_read(usize::MAX));
        assert_eq!(LIMITS.for_read(usize::MAX), Duration::from_secs(60 + 256));
    }
}
