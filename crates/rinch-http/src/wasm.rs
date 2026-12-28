//! Web (wasm32) HTTP implementation backed by `web_sys::fetch`.
//!
//! The request is issued against the browser's Fetch API, on the thread that
//! asked: the page's, or a web worker's (issue #3896), so `fetch` is looked up
//! on the global scope and never on `window`. Everything stays on that thread,
//! so `on_done` is invoked directly (NOT via `rinch_core::run_on_main_thread`,
//! whose `Send` bound a JS-capturing callback cannot satisfy).

pub(crate) mod limits;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AbortSignal, Request as WebRequest, RequestCredentials, RequestInit, RequestRedirect,
    Response as WebResponse, ResponseType,
};

use crate::{Credentials, HttpCallback, HttpError, Redirects, Request, Response};

/// Issue `request` via `web_sys::fetch` and deliver the result to `on_done`.
///
/// `on_done` runs on the calling thread (the UI thread, or the worker that
/// asked), so it can update that thread's rinch signals directly.
pub fn fetch(request: Request, on_done: impl HttpCallback) {
    spawn_local(async move {
        let result = do_fetch(request).await;
        // One reactive transaction, like every event handler
        // (`rinch_core::batch`): nothing else wraps this call on the web.
        rinch_core::batch(|| on_done(result));
    });
}

async fn do_fetch(request: Request) -> Result<Response, HttpError> {
    if request.has_limits() {
        // Read piece by piece, which is what the limits are kept on.
        return crate::fetch_stream(request).await?.into_response().await;
    }
    let resp = send(&request, None).await?;
    let status = resp.status();
    let headers = collect_headers(&resp.headers());

    // Read the body as raw bytes via `array_buffer()` so `Response.body: Vec<u8>`
    // is byte-accurate — a binary payload (image, gzip, protobuf) survives intact,
    // matching the native target. (Text/JSON callers just `resp.text()` on top.)
    let buffer_promise = resp
        .array_buffer()
        .map_err(|e| HttpError::Body(js_err(&e)))?;
    let buffer_value = JsFuture::from(buffer_promise)
        .await
        .map_err(|e| HttpError::Body(js_err(&e)))?;
    let body = js_sys::Uint8Array::new(&buffer_value).to_vec();

    Ok(Response {
        status,
        headers,
        body,
    })
}

/// Issue `request` and resolve once its status and headers are in. Aborting
/// `signal` cancels it, its body included.
pub(crate) async fn send(
    request: &Request,
    signal: Option<&AbortSignal>,
) -> Result<WebResponse, HttpError> {
    if starting_a_worker() {
        return Err(HttpError::Network(
            "a rinch::worker makes no requests before its first message: the \
             app's start function runs there too, and its requests are the page's"
                .to_string(),
        ));
    }
    let init = RequestInit::new();
    init.set_method(request.method.as_str());
    init.set_credentials(match request.credentials {
        Credentials::Omit => RequestCredentials::Omit,
        Credentials::SameOrigin => RequestCredentials::SameOrigin,
        Credentials::Include => RequestCredentials::Include,
    });

    init.set_signal(signal);
    if request.redirects == Redirects::Refuse {
        // Not "error", whose failure reads like any network error. Either way
        // the browser does not go on to the second address.
        init.set_redirect(RequestRedirect::Manual);
    }

    if let Some(body) = &request.body {
        // Copy the bytes into a JS Uint8Array (a valid fetch BufferSource body).
        let array = js_sys::Uint8Array::from(&body[..]);
        init.set_body(&array.into());
    }

    let web_request = WebRequest::new_with_str_and_init(&absolute_url(&request.url), &init)
        .map_err(|e| HttpError::InvalidRequest(js_err(&e)))?;
    if request.public_addresses_only {
        // The address as the browser has read it, whatever its spelling.
        limits::check_address(&web_request.url())?;
    }

    let headers = web_request.headers();
    for (k, v) in &request.headers {
        headers
            .set(k, v)
            .map_err(|e| HttpError::InvalidRequest(js_err(&e)))?;
    }

    let resp_value = JsFuture::from(global_fetch(&web_request)?)
        .await
        .map_err(|e| HttpError::Network(js_err(&e)))?;

    let response: WebResponse = resp_value
        .dyn_into()
        .map_err(|_| HttpError::Network("fetch result is not a Response".to_string()))?;
    if request.redirects == Redirects::Refuse && response.type_() == ResponseType::Opaqueredirect {
        return Err(HttpError::Redirected);
    }
    // Where redirects ended. Empty for an answer a service worker made up.
    let from = response.url();
    if request.public_addresses_only && !from.is_empty() {
        limits::check_address(&from)?;
    }
    Ok(response)
}

/// `fetch(request)` of the global scope this runs in: a page's `window`, or a
/// worker's `self`, which has no `window`.
fn global_fetch(request: &WebRequest) -> Result<js_sys::Promise, HttpError> {
    let global = js_sys::global();
    js_sys::Reflect::get(&global, &"fetch".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .ok_or_else(|| HttpError::Network("there is no `fetch` here".to_string()))?
        .call1(&global, request)
        .map_err(|e| HttpError::Network(js_err(&e)))?
        .dyn_into()
        .map_err(|_| HttpError::Network("fetch did not return a Promise".to_string()))
}

/// A field of the mark `rinch::worker`'s loader leaves on the global scope
/// (`rinch/src/worker/web.rs`). `None` anywhere but in such a worker.
fn worker_mark(field: &str) -> Option<JsValue> {
    let get = |of: &JsValue, key: &str| js_sys::Reflect::get(of, &key.into()).ok();
    get(&js_sys::global(), "__rinchWorkerScope")
        .filter(JsValue::is_object)
        .and_then(|mark| get(&mark, field))
}

/// Whether this is a `rinch::worker` instance that has had no message yet. It
/// has run the app's start function, as every instance does; a request made
/// there would be sent once more by every worker.
fn starting_a_worker() -> bool {
    worker_mark("started").is_some_and(|started| started.is_falsy())
}

/// `url` as the page would read it.
///
/// A `rinch::worker` runs from a `blob:` URL, against which a relative URL
/// (`/api/projects`) resolves to nothing. Its loader leaves the page's base URL
/// in `__rinchWorkerScope.base`; anywhere else the browser resolves `url` itself.
fn absolute_url(url: &str) -> String {
    worker_mark("base")
        .and_then(|base| base.as_string())
        .and_then(|base| web_sys::Url::new_with_base(url, &base).ok())
        // An invalid `url` is left for `Request` to refuse.
        .map_or_else(|| url.to_string(), |url| url.href())
}

/// Collect a `web_sys::Headers` into a `Vec<(name, value)>`.
///
/// `Headers` is a JS-iterable of `[name, value]` pairs; we walk it via
/// `js_sys::try_iter`. Any malformed entry is skipped rather than failing the
/// whole request.
pub(crate) fn collect_headers(headers: &web_sys::Headers) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(Some(iter)) = js_sys::try_iter(headers) {
        for entry in iter.flatten() {
            // Each entry is a 2-element array: [name, value].
            let pair: js_sys::Array = match entry.dyn_into() {
                Ok(a) => a,
                Err(_) => continue,
            };
            let name = pair.get(0).as_string();
            let value = pair.get(1).as_string();
            if let (Some(name), Some(value)) = (name, value) {
                out.push((name, value));
            }
        }
    }
    out
}

/// Render a `JsValue` error into a debug string.
pub(crate) fn js_err(e: &JsValue) -> String {
    format!("{e:?}")
}
