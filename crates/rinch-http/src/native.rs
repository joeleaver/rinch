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

mod dial;
mod interrupt;
mod limited;
#[cfg(test)]
mod test_net;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

use rinch_core::{HostThread, park_main_callback, resume_main_callback};

use crate::{Credentials, HttpCallback, HttpError, Method, Request, Response};
pub(crate) use interrupt::Interrupt;
pub(crate) use limited::open;
use limited::{BUILT_IN_LIMIT, CONNECT_LIMIT, Hop, checked_url};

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
/// Without [`Request::max_response_bytes`], a body of more than 10 MB is an
/// [`HttpError::Body`].
pub fn fetch_blocking(request: Request) -> Result<Response, HttpError> {
    if request.has_limits() {
        return limited::fetch(request);
    }
    do_request(request)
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
    AGENT.get_or_init(new_agent)
}

fn new_agent() -> ureq::Agent {
    ureq::Agent::with_parts(
        agent_config(),
        dial::Connections::default(),
        dial::Names::default(),
    )
}

/// The agent `credentials` asks for.
fn agent_for(credentials: Credentials) -> ureq::Agent {
    match credentials {
        // `Omit`: use a throwaway agent with its own empty cookie jar, so no
        // cookies are sent or persisted — matching the web `credentials: "omit"`
        // mode rather than silently attaching the shared jar's cookies.
        Credentials::Omit => new_agent(),
        // `SameOrigin` (default) / `Include` share the process-wide agent + jar.
        Credentials::SameOrigin | Credentials::Include => agent().clone(),
    }
}

fn agent_config() -> ureq::config::Config {
    ureq::config::Config::builder()
        // Do NOT treat non-2xx as an error: a 404/500 with a body round-trips into
        // `Ok(Response { .. })` so callers can read error JSON out of 4xx/5xx bodies.
        .http_status_as_error(false)
        // ureq defaults to NO timeouts. A general HTTP primitive must not let a
        // hung/half-open server block a request thread (and leak its parked
        // callback) forever, so impose sane connect + overall ceilings.
        .timeout_connect(Some(CONNECT_LIMIT))
        .timeout_global(Some(BUILT_IN_LIMIT))
        .build()
}

/// Issue `request`, which has no limits, and return once the status and headers
/// are in; the body is read from the answer.
///
/// The address is parsed first: `ureq` panics on one its cookie jar cannot
/// parse. It still does on one that a redirect leads to (#3941): it reads the
/// cookies for that before it calls anything of ours.
pub(crate) fn start(request: &Request) -> Result<ureq::http::Response<ureq::Body>, HttpError> {
    checked_url(&request.url)?;
    start_with(&agent_for(request.credentials), request, None).map_err(map_ureq_error)
}

fn do_request(request: Request) -> Result<Response, HttpError> {
    let response = start(&request)?;

    let status = response.status().as_u16();

    let headers = collect_headers(&response);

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

/// Send `request` with `agent`. `hop` is given for one step of a request with
/// limits.
fn start_with(
    agent: &ureq::Agent,
    request: &Request,
    hop: Option<&Hop>,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let url = request.url.as_str();

    fn prepare<Any>(
        mut builder: ureq::RequestBuilder<Any>,
        headers: &[(String, String)],
        hop: Option<&Hop>,
    ) -> ureq::RequestBuilder<Any> {
        for (k, v) in headers {
            builder = builder.header(k, v);
        }
        match hop {
            Some(hop) => hop.configure(builder),
            None => builder,
        }
    }

    // `get`/`delete` produce a bodyless builder (`.call()`); `post`/`put`/`patch`
    // produce a body builder (`.send(..)`). Both yield `Result<http::Response<Body>>`.
    // A `DELETE` may have a body, as in a browser, and without one says nothing
    // of its length.
    let headers = &request.headers;
    let with_body = match request.method {
        Method::Get => return prepare(agent.get(url), headers, hop).call(),
        Method::Delete => {
            let builder = prepare(agent.delete(url), headers, hop);
            return match &request.body {
                Some(bytes) => builder.force_send_body().send(&bytes[..]),
                None => builder.call(),
            };
        }
        Method::Post => agent.post(url),
        Method::Put => agent.put(url),
        Method::Patch => agent.patch(url),
    };
    let builder = prepare(with_body, headers, hop);
    match &request.body {
        Some(bytes) => builder.send(&bytes[..]),
        None => builder.send_empty(),
    }
}

pub(crate) fn collect_headers<B>(response: &ureq::http::Response<B>) -> Vec<(String, String)> {
    response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                value.to_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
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
