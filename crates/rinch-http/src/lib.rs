//! Cross-platform, callback-based HTTP client for rinch.
//!
//! One [`fetch`] function works on both targets:
//!
//! - **Native** (`cfg(not(target_arch = "wasm32"))`): a blocking [`ureq`] request
//!   runs on a spawned `std::thread`.
//! - **Web** (`cfg(target_arch = "wasm32")`): the browser's `fetch`, on the page
//!   or in a web worker, whichever calls it.
//!
//! On **both** platforms the `on_done` callback is invoked on the main (UI)
//! thread (in a web worker, on the worker), so consumers can update rinch [`Signal`](rinch_core::Signal)s directly
//! with `.set()` from inside the callback. On native the result is sent back to
//! the thread that called `fetch` with a [`rinch_core::HostThread`]; on web the
//! callback already runs on the thread that asked.
//!
//! [`fetch_stream`] hands the body over piece by piece as it arrives, and
//! dropping what it returns cancels the request.
//!
//! # Requests for content the app did not write
//!
//! An app that sends a request on behalf of a plug-in, a script or an address a
//! user typed can limit it:
//!
//! ```
//! use rinch_http::{Credentials, Redirects, Request};
//! use std::time::Duration;
//!
//! # let url = "https://example.com/";
//! let request = Request::get(url)
//!     .credentials(Credentials::Omit)
//!     .redirects(Redirects::Refuse)
//!     .timeout(Duration::from_secs(10))
//!     .max_response_bytes(64 * 1024)
//!     .public_addresses_only();
//! ```
//!
//! All are off by default and hold for every way to send a request. Each fails
//! with an [`HttpError`] of its own. In a browser
//! [`public_addresses_only`](Request::public_addresses_only) **is not a
//! protection**: read there what it can and cannot do.
//!
//! Natively a redirect to an address that cannot be parsed, such as
//! `http://1.2.3.256/`, is an error for a request with any limit set, but
//! without one it still panics on the thread that sends the request, and
//! [`fetch`] and [`fetch_async`] never answer (issue #3941).
//!
//! # Example
//!
//! ```ignore
//! use rinch_http::{fetch, Request};
//!
//! fetch(Request::get("https://example.com/api/thing"), move |result| {
//!     match result {
//!         Ok(resp) if resp.ok() => { /* resp.text() */ }
//!         Ok(resp) => { /* non-2xx: read error body from resp.text() */ }
//!         Err(e) => { /* transport failure */ }
//!     }
//! });
//! ```

use std::time::Duration;

mod address;
mod error;

pub use error::HttpError;

mod stream;
pub use stream::{StreamingResponse, fetch_stream};

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{clear_cookies, fetch, fetch_blocking};

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub use wasm::fetch;

/// Issue `request` and resolve to its result — the `async` face of [`fetch`]
/// (issue #1767).
///
/// ```ignore
/// rinch_core::spawn_local(async move {
///     let session = rinch_http::fetch_async(Request::post(login)).await?;
///     let projects = rinch_http::fetch_async(Request::get(list)).await?;
///     projects_signal.set(projects.text());
/// });
/// ```
///
/// The request starts when the future is first polled, and the future is ready
/// on the main (UI) thread, as `fetch`'s callback runs there. Poll it on the
/// main thread — inside [`spawn_local`](rinch_core::spawn_local), say. Dropping
/// it before it completes discards the result; the request itself is not
/// cancelled (natively it is a blocking call on a worker thread, which goes on
/// to the end of the body). For one that can be cancelled, use [`fetch_stream`].
pub fn fetch_async(
    request: Request,
) -> impl std::future::Future<Output = Result<Response, HttpError>> + 'static {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::task::{Poll, Waker};

    type Shared = Rc<RefCell<(Option<Result<Response, HttpError>>, Option<Waker>)>>;
    async move {
        let shared: Shared = Rc::default();
        let filled = shared.clone();
        // Unowned: the callback only hands the result to this future, whose own
        // lifetime (its task's) decides when it goes. Owned by the ambient
        // component, a future polled by something that outlived it would wait
        // for a callback that was dropped unrun.
        rinch_core::reactive::unowned(|| {
            fetch(request, move |result| {
                let waker = {
                    let mut slot = filled.borrow_mut();
                    slot.0 = Some(result);
                    slot.1.take()
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            })
        });
        std::future::poll_fn(move |cx| {
            let mut slot = shared.borrow_mut();
            match slot.0.take() {
                Some(result) => Poll::Ready(result),
                None => {
                    slot.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}

/// HTTP request method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
    Patch,
}

impl Method {
    /// The uppercase HTTP method token (`"GET"`, `"POST"`, ...).
    pub fn as_str(&self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Delete => "DELETE",
            Method::Patch => "PATCH",
        }
    }
}

/// How credentials (cookies, HTTP auth) are sent with a request.
///
/// This mirrors the Fetch API's `credentials` mode and only has meaning on the
/// **web** target. On native it is accepted but ignored (ureq's cookie handling
/// is governed by its own agent configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Credentials {
    /// Never send credentials.
    Omit,
    /// Send credentials only for same-origin requests (the default).
    SameOrigin,
    /// Always send credentials, including cross-origin.
    Include,
}

/// What a request does when the server answers with a redirect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redirects {
    /// Go where it leads (the default).
    ///
    /// Natively a 307 or 308 is followed only for a `GET`; for any other method
    /// it is an [`HttpError::Network`]. After any other redirect the next
    /// request is a `GET` without a body. A browser follows the Fetch standard:
    /// 307 and 308 send the same method and body again, and so do 301 and 302
    /// for a `PUT`, `PATCH` or `DELETE`; a `POST` they turn into a `GET`, as 303
    /// does every method.
    Follow,
    /// Fail with [`HttpError::Redirected`]. Nothing is sent to the address the
    /// redirect names. Cookies set by the redirecting answer are kept, as they
    /// are for one that is followed.
    ///
    /// Natively every 3xx status but 304 counts, if it has a `Location`;
    /// without one it leads nowhere and is an answer like any other. In a
    /// browser 301, 302, 303, 307 and 308 count, with or without a `Location`.
    /// A redirect from another origin that CORS does not let the page read is
    /// an [`HttpError::Network`] there, like any such answer; it is not
    /// followed either.
    Refuse,
}

/// An HTTP request to be issued by [`fetch`].
///
/// Build one with the [`Request::get`] / [`post`](Request::post) /
/// [`put`](Request::put) / [`delete`](Request::delete) / [`patch`](Request::patch)
/// constructors, then chain [`header`](Request::header), [`body`](Request::body) /
/// [`body_str`](Request::body_str), and [`credentials`](Request::credentials).
/// [`redirects`](Request::redirects), [`timeout`](Request::timeout),
/// [`max_response_bytes`](Request::max_response_bytes) and
/// [`public_addresses_only`](Request::public_addresses_only) limit what it may do.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub credentials: Credentials,
    /// See [`Request::redirects`](Request::redirects()).
    pub redirects: Redirects,
    /// See [`Request::timeout`](Request::timeout()).
    pub timeout: Option<Duration>,
    /// See [`Request::max_response_bytes`](Request::max_response_bytes()).
    pub max_response_bytes: Option<u64>,
    /// See [`Request::public_addresses_only`](Request::public_addresses_only()).
    pub public_addresses_only: bool,
}

impl Request {
    fn new(method: Method, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            credentials: Credentials::SameOrigin,
            redirects: Redirects::Follow,
            timeout: None,
            max_response_bytes: None,
            public_addresses_only: false,
        }
    }

    /// A `GET` request to `url`.
    pub fn get(url: impl Into<String>) -> Self {
        Self::new(Method::Get, url)
    }

    /// A `POST` request to `url`.
    pub fn post(url: impl Into<String>) -> Self {
        Self::new(Method::Post, url)
    }

    /// A `PUT` request to `url`.
    pub fn put(url: impl Into<String>) -> Self {
        Self::new(Method::Put, url)
    }

    /// A `DELETE` request to `url`.
    pub fn delete(url: impl Into<String>) -> Self {
        Self::new(Method::Delete, url)
    }

    /// A `PATCH` request to `url`.
    pub fn patch(url: impl Into<String>) -> Self {
        Self::new(Method::Patch, url)
    }

    /// Add a request header.
    pub fn header(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((key.into(), value.into()));
        self
    }

    /// Set the request body from raw bytes. An empty one is sent as a body of
    /// length 0.
    ///
    /// A `GET` has none: natively it is sent without the body, and a browser
    /// refuses it with [`HttpError::InvalidRequest`].
    pub fn body(mut self, body: Vec<u8>) -> Self {
        self.body = Some(body);
        self
    }

    /// Set the request body from a string (UTF-8 bytes), as [`body`](Request::body)
    /// does from bytes.
    pub fn body_str(mut self, body: &str) -> Self {
        self.body = Some(body.as_bytes().to_vec());
        self
    }

    /// Set the credentials mode (web-only meaning; ignored on native).
    pub fn credentials(mut self, credentials: Credentials) -> Self {
        self.credentials = credentials;
        self
    }

    /// Follow redirects (the default) or refuse them.
    pub fn redirects(mut self, redirects: Redirects) -> Self {
        self.redirects = redirects;
        self
    }

    /// Give the whole exchange `limit`: the name lookup, connecting, TLS,
    /// sending, waiting, every redirect, and the body to its last byte, also one
    /// that comes a little at a time. Past it the request fails with
    /// [`HttpError::TimedOut`], and its connection is closed.
    ///
    /// Without one a request may take any time, as long as something moves: a
    /// slow download, upload or stream goes on to its end. It has what the
    /// browser gives it on the web. Natively it fails
    ///
    /// - after 30 seconds of looking the name up, or 30 seconds of connecting
    ///   (TLS included), for each redirect anew, with [`HttpError::Network`];
    /// - after 300 seconds in which nothing arrives and nothing can be sent,
    ///   with [`HttpError::Network`] before the status and headers are in and
    ///   [`HttpError::Body`] after. For an upload that stops it
    ///   can be up to a minute more.
    ///
    /// What the system has taken to send counts as sent, up to about 4 MB on
    /// Linux. On an uplink slower than some 14 KB a second the end of an upload
    /// can thus still be on its way when the 300 seconds for the answer are over,
    /// and the request fails: give it a `limit`, which replaces them.
    ///
    /// So a server that sends a byte now and then holds a request for ever: set
    /// a `limit` for one that is not trusted. It replaces all of these, also a
    /// longer one.
    ///
    /// For [`fetch_stream`] it runs from the first poll to the end of the body,
    /// and so includes the time the app takes between two
    /// [`chunk`](StreamingResponse::chunk)s. Natively, pieces already read ahead
    /// are still handed over before the error; a browser drops them.
    ///
    /// Natively such a request has a connection of its own instead of one kept
    /// from an earlier request, and fails if the environment names a SOCKS
    /// proxy. A lookup the system does not finish in time goes on by itself
    /// after the error.
    pub fn timeout(mut self, limit: Duration) -> Self {
        self.timeout = Some(limit);
        self
    }

    /// Fail with [`HttpError::TooLarge`] once the body is larger than `limit`
    /// bytes. Exactly `limit` is allowed.
    ///
    /// Counted are the bytes the app is handed, after decompression, and not
    /// what `Content-Length` promises; reading stops at the limit, so a larger
    /// body is never held in memory. [`fetch_stream`] hands over the first
    /// `limit` bytes, then the error.
    ///
    /// Without a limit a body may have any size, natively and in a browser, and
    /// all but [`fetch_stream`] hold it whole in memory. Natively a body that
    /// does not fit ends the app: set a limit for a server that is not trusted.
    pub fn max_response_bytes(mut self, limit: u64) -> Self {
        self.max_response_bytes = Some(limit);
        self
    }

    /// Reach servers on the public internet only, and fail with
    /// [`HttpError::AddressNotAllowed`] otherwise.
    ///
    /// # Natively
    ///
    /// The address is checked right before each connection to it is made, for
    /// the request and every redirect it follows, so it does not matter how the
    /// address was written or which name led to it. Nothing at all is sent to
    /// an address that is refused (the name was looked up). Refused is what is
    /// not known to be public:
    ///
    /// - IPv4: loopback, private, link-local (with the clouds' metadata
    ///   service), shared (100.64.0.0/10), multicast, broadcast, reserved,
    ///   documentation and benchmarking addresses, all of 0.0.0.0/8,
    ///   192.0.0.0/24 and 192.88.99.0/24, and 168.63.129.16 (Azure's service
    ///   for its virtual machines).
    /// - IPv6: all but global unicast (2000::/3), and in it the protocol
    ///   assignments (2001::/23, with Teredo), documentation and 6to4
    ///   addresses. IPv4-mapped and NAT64 (64:ff9b::/96) addresses are judged by
    ///   the IPv4 address inside.
    ///
    /// Of a name with several addresses only the public ones are tried. The
    /// request has a connection of its own, and goes through no proxy, also if
    /// the environment names one: where only a proxy reaches the internet it
    /// fails.
    ///
    /// Two kinds of public address are refused as well: this machine's own, and
    /// for IPv6 any in the network the machine is in (the same first 64 bits),
    /// where every device of a home has one.
    ///
    /// **This reduces what such a request can reach; it is not a firewall.** It
    /// does not recognize
    ///
    /// - the public address of the user's router, when that is not the machine's
    ///   own,
    /// - devices in another IPv6 network of the same home,
    /// - IPv4 neighbours on a network that hands out public addresses,
    /// - what is behind another interface: a VPN, or a NAT64 gateway with a
    ///   prefix of its own, can lead a public address to a private one. Another
    ///   public address of this machine may be missed too.
    ///
    /// **Some networks make it refuse ordinary sites**, whose addresses look
    /// private there: those with a NAT64 gateway that uses 64:ff9b:1::/48 or a
    /// unique-local prefix, and those behind a VPN or proxy tool that answers
    /// names from 198.18.0.0/15.
    ///
    /// The errors differ for a name that leads to a private address and one that
    /// does not exist, so give untrusted content one error for all of them.
    ///
    /// # In a browser
    ///
    /// **This is not a protection there.** A page is not told which address a
    /// name leads to, so only an address written out in the URL (in any
    /// spelling) and `localhost` names are refused; a name for a private address
    /// is requested like any other. Redirects are followed by the browser,
    /// unseen: if the last one led to such a URL the answer is withheld, but the
    /// request was made. Add [`Redirects::Refuse`] to rule that out. A relative
    /// URL counts as the page's own address, so it is refused on `localhost`.
    pub fn public_addresses_only(mut self) -> Self {
        self.public_addresses_only = true;
        self
    }

    /// Whether any of the four limits is set. Without one `ureq`, or
    /// the browser, follows the redirects.
    fn has_limits(&self) -> bool {
        self.redirects == Redirects::Refuse
            || self.timeout.is_some()
            || self.max_response_bytes.is_some()
            || self.public_addresses_only
    }
}

/// An HTTP response returned to the [`fetch`] callback.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// Whether the status code is in the 2xx success range.
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The response body decoded as UTF-8 (lossily).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The first value of the response header named `name` (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// The result callback for [`fetch`].
///
/// It is invoked on the main (UI) thread on both targets and never crosses a
/// thread boundary (on native it is parked main-thread-side while only the result
/// is dispatched back — see the `native` module), so it does **not** need to be
/// `Send`. This lets callbacks capture `!Send` UI state such as `Rc`-based editor
/// handles or `Signal`s over them.
pub trait HttpCallback: FnOnce(Result<Response, HttpError>) + 'static {}
impl<F> HttpCallback for F where F: FnOnce(Result<Response, HttpError>) + 'static {}
