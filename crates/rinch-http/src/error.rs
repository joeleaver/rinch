//! HTTP client error type.

use std::fmt;

/// Errors from an HTTP request.
///
/// The variants for a request that failed by itself carry a human-readable
/// message. The four for a limit the request was given
/// ([`TimedOut`](Self::TimedOut), [`TooLarge`](Self::TooLarge),
/// [`Redirected`](Self::Redirected),
/// [`AddressNotAllowed`](Self::AddressNotAllowed)) carry no address and no text.
///
/// Which error it is still says something about the user's network: a name that
/// leads to a private address is `AddressNotAllowed`, one that does not exist is
/// [`Network`](Self::Network). An app that sends requests for untrusted content
/// should pass on one error for all of them.
///
/// Note that a non-2xx HTTP
/// response (e.g. 404, 500) is **not** an error — it is returned as an
/// `Ok(Response { status, .. })` so callers can read error bodies. Only a
/// failure to complete the request (transport, malformed request, or an
/// unreadable body) surfaces as an `HttpError`.
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(PartialEq))]
#[non_exhaustive]
pub enum HttpError {
    /// A transport-level failure: DNS resolution, connection refused, TLS,
    /// a server that was not connected to or did not answer in the time a
    /// request without a [`timeout`](crate::Request::timeout()) has, or (on
    /// web) a rejected fetch promise.
    Network(String),
    /// The request could not be constructed (e.g. an invalid URL or header).
    InvalidRequest(String),
    /// The response was received but its body could not be read/decoded, or
    /// stopped arriving.
    Body(String),
    /// The exchange was not over within [`Request::timeout`](crate::Request::timeout).
    TimedOut,
    /// The body is larger than
    /// [`Request::max_response_bytes`](crate::Request::max_response_bytes).
    TooLarge,
    /// The server answered with a redirect, and the request
    /// [refuses](crate::Redirects::Refuse) them. Nothing was sent to the address
    /// it named.
    Redirected,
    /// The request, or a redirect it followed, leads to no public address, and
    /// it is for [public addresses only](crate::Request::public_addresses_only).
    AddressNotAllowed,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpError::Network(msg) => write!(f, "http network error: {msg}"),
            HttpError::InvalidRequest(msg) => write!(f, "http invalid request: {msg}"),
            HttpError::Body(msg) => write!(f, "http body error: {msg}"),
            HttpError::TimedOut => f.write_str("http request timed out"),
            HttpError::TooLarge => f.write_str("http response body is too large"),
            HttpError::Redirected => f.write_str("http request was redirected"),
            HttpError::AddressNotAllowed => f.write_str("http address is not a public one"),
        }
    }
}

impl std::error::Error for HttpError {}
