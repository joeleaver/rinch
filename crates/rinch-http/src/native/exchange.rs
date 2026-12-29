//! One request with its redirects and its limits: [`Request::redirects`],
//! [`Request::timeout`], [`Request::max_response_bytes`],
//! [`Request::public_addresses_only`].
//!
//! - Redirects are followed here and not by `ureq`, one request per step, by its
//!   rules, which are curl's. Each address is thus read before it is used: `ureq`
//!   panics on one its cookie jar cannot parse (`http://1.2.3.256/`), which a
//!   server could send as a `Location` (#3941).
//! - With a time limit or public addresses only, each step has a connection of
//!   its own (`dial.rs`).
//! - The body is counted as it is handed over, after decompression.

use std::fmt::Write as _;
use std::io::Read;
use std::time::{Duration, Instant};

use ureq::http::header::{CONTENT_LENGTH, LOCATION, TRANSFER_ENCODING};
use ureq::http::{HeaderMap, StatusCode, Uri};
use url::Url;

use super::dial::{Dial, NotPublic, dialling, until};
use super::interrupt::Interrupt;
use super::times::Patience;
use super::{agent_for, collect_headers, map_ureq_error, start_with};
use crate::{HttpError, Method, Redirects, Request, Response};

/// The longest time limit; `Instant` has an end, which an app's
/// `Duration::MAX` would pass.
const LONGEST: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// Redirects followed before giving up, as many as `ureq` would.
const MAX_REDIRECTS: usize = 10;

/// The longest body of a redirect that is read, so that its connection can be
/// used again. It is a sentence, if anything.
const REDIRECT_BODY: u64 = 16 * 1024;

/// How long that may take in all. Most often the body came with the head; past
/// this a new connection is sooner made.
const REDIRECT_BODY_TIME: Duration = Duration::from_millis(500);

/// One step of a request: the request itself, or a redirect followed.
pub(super) struct Hop {
    clock: Clock,
    dial: Dial,
}

impl Hop {
    pub(super) fn configure<Any>(
        &self,
        builder: ureq::RequestBuilder<Any>,
    ) -> ureq::RequestBuilder<Any> {
        if !self.dial.is_apart() {
            // As the agent has it. `ureq` keeps the TLS sessions to resume only
            // for requests with no settings of their own.
            return builder;
        }
        let mut config = builder
            .config()
            .timeout_global(self.clock.left())
            // No connection is young enough to be taken from the pool, where
            // they were made with no check and no deadline.
            .max_idle_age(Duration::ZERO);
        if self.dial.public_only {
            // Without this the environment's proxy would look the name up and
            // connect in our place.
            config = config.proxy(None);
        }
        config.build()
    }
}

/// When a request must be over, if it has a [`Request::timeout`].
#[derive(Clone, Copy)]
struct Clock(Option<Instant>);

impl Clock {
    fn start(limit: Option<Duration>) -> Self {
        Self(limit.map(|limit| Instant::now() + limit.min(LONGEST)))
    }

    fn left(&self) -> Option<Duration> {
        let deadline = self.0?;
        Some(deadline.saturating_duration_since(Instant::now()))
    }

    fn check(&self) -> Result<(), HttpError> {
        match self.left() {
            Some(Duration::ZERO) => Err(HttpError::TimedOut),
            _ => Ok(()),
        }
    }

    fn is_timeout(&self, e: &ureq::Error) -> bool {
        self.0.is_some() && (matches!(e, ureq::Error::Timeout(_)) || self.check().is_err())
    }
}

/// An answer whose body is still to be read.
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: AnswerBody,
}

pub(super) fn fetch(request: Request) -> Result<Response, HttpError> {
    let mut answer = open(request, Interrupt::default())?;
    let mut body = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match answer.body.read(&mut buffer)? {
            0 => break,
            read => body.extend_from_slice(&buffer[..read]),
        }
    }
    Ok(Response {
        status: answer.status,
        headers: answer.headers,
        body,
    })
}

/// Issue `request`, following its redirects or refusing them, and return once
/// the status and headers of the answer are in. `interrupt` ends it.
pub(crate) fn open(mut request: Request, interrupt: Interrupt) -> Result<Answer, HttpError> {
    let clock = Clock::start(request.timeout);
    let hop = Hop {
        clock,
        dial: Dial {
            deadline: clock.0,
            public_only: request.public_addresses_only,
            patience: Patience::for_request(&request.url),
            interrupt,
        },
    };
    let agent = agent_for(request.credentials);
    let mut followed = 0;
    let mut url = checked_url(&request.url)?;
    loop {
        hop.clock.check()?;
        let response = dialling(hop.dial.clone(), || start_with(&agent, &request, &hop)).map_err(
            |e| match e {
                ureq::Error::Other(e) if e.is::<NotPublic>() => HttpError::AddressNotAllowed,
                e if hop.clock.is_timeout(&e) => HttpError::TimedOut,
                e => map_ureq_error(e),
            },
        )?;
        // What `ureq` would follow: any 3xx but 304.
        let status = response.status();
        if status.is_redirection() && status != StatusCode::NOT_MODIFIED {
            let location = response.headers().get_all(LOCATION).iter().next_back();
            match (request.redirects, location) {
                (Redirects::Refuse, Some(_)) => return Err(HttpError::Redirected),
                // It leads nowhere, so it is an answer like any other.
                (Redirects::Refuse, None) => {}
                (Redirects::Follow, _) => {
                    let to = redirected_url(&url, response.headers())?;
                    if followed == MAX_REDIRECTS {
                        return Err(HttpError::Network(format!(
                            "too many redirects: {MAX_REDIRECTS} were followed, and the next leads to {to}"
                        )));
                    }
                    followed += 1;
                    redirect(&mut request, status, &url, &to)?;
                    url = to;
                    if !hop.dial.is_apart() {
                        finish(response);
                    }
                    continue;
                }
            }
        }
        return Ok(Answer {
            status: status.as_u16(),
            headers: collect_headers(&response),
            body: AnswerBody {
                reader: response.into_body().into_reader(),
                left: request.max_response_bytes,
                passed: false,
                clock: hop.clock,
            },
        });
    }
}

/// `url`, once both parsers `ureq` puts it through accept it.
pub(super) fn checked_url(url: &str) -> Result<Url, HttpError> {
    let invalid = |e: &dyn std::fmt::Display| HttpError::InvalidRequest(format!("{e}: {url}"));
    let uri: Uri = url.parse().map_err(|e| invalid(&e))?;
    Url::parse(&uri.to_string()).map_err(|e| invalid(&e))
}

/// Read the body of a redirect if it is a short one, for its connection to go
/// back to the pool. Whatever goes wrong, the next step has another.
fn finish(response: ureq::http::Response<ureq::Body>) {
    let headers = response.headers();
    let is_short = match headers.get(CONTENT_LENGTH) {
        Some(length) => length
            .to_str()
            .is_ok_and(|l| l.parse().is_ok_and(|l: u64| l <= REDIRECT_BODY)),
        // Chunked: it ends before the connection does, but does not say where.
        None => headers.contains_key(TRANSFER_ENCODING),
    };
    if !is_short {
        return;
    }
    // One byte more than allowed, to meet the end of a body of just that size.
    let mut body = response.into_body().into_reader().take(REDIRECT_BODY + 1);
    let _ = until(Instant::now() + REDIRECT_BODY_TIME, || {
        std::io::copy(&mut body, &mut std::io::sink())
    });
}

/// Where a redirect leads. Whatever is wrong with that is the server's fault,
/// so never an [`HttpError::InvalidRequest`].
///
/// An empty `Location`, or only a fragment, is the same address again, as in the
/// URL standard: the server may have set a cookie and answer differently now.
fn redirected_url(from: &Url, headers: &HeaderMap) -> Result<Url, HttpError> {
    let location = headers
        .get_all(LOCATION)
        .iter()
        .next_back()
        .ok_or_else(|| HttpError::Network("redirected without a location header".into()))?;
    let to = from.join(&ascii(location.as_bytes())).ok();
    to.filter(|to| matches!(to.scheme(), "http" | "https"))
        .and_then(|to| checked_url(to.as_str()).ok())
        .ok_or_else(|| HttpError::Network(format!("redirected to a bad address: {location:?}")))
}

/// `location` with every byte outside ASCII percent-encoded. For UTF-8, which
/// some servers send as it is, the URL standard comes to the same, in a host
/// too, which it decodes again. Other bytes reach the server as it wrote them:
/// so do browsers, where `ureq` has an error.
fn ascii(location: &[u8]) -> String {
    let mut text = String::with_capacity(location.len());
    for &byte in location {
        if byte.is_ascii() {
            text.push(byte.into());
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
    }
    text
}

/// Turn `request` into the one a redirect asks for, by `ureq`'s rules, which
/// are curl's: a 307 or 308 keeps the method, and is not followed with one that
/// changes something; any other becomes a `GET` without a body.
fn redirect(
    request: &mut Request,
    status: StatusCode,
    from: &Url,
    to: &Url,
) -> Result<(), HttpError> {
    if matches!(
        status,
        StatusCode::TEMPORARY_REDIRECT | StatusCode::PERMANENT_REDIRECT
    ) && request.method != Method::Get
    {
        return Err(map_ureq_error(ureq::Error::RedirectFailed));
    }
    // What was meant for the first server, or belongs to the body left behind.
    // The cookie jar adds what is the next one's.
    let same_server =
        (from.host(), from.port_or_known_default()) == (to.host(), to.port_or_known_default());
    let bodyless = request.method != Method::Get;
    request.headers.retain(|(name, _)| {
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            "authorization" | "cookie" | "content-length" => false,
            "host" => same_server,
            "content-type" | "content-encoding" | "content-language" | "content-location"
            | "transfer-encoding" | "expect" => !bodyless,
            _ => true,
        }
    });
    request.method = Method::Get;
    request.body = None;
    request.url = to.to_string();
    Ok(())
}

/// A body that ends in an error once it passes its size or its time.
pub(crate) struct AnswerBody {
    reader: ureq::BodyReader<'static>,
    /// Bytes that may still come. Counted here, after decompression.
    left: Option<u64>,
    /// More than that came.
    passed: bool,
    clock: Clock,
}

impl AnswerBody {
    /// The next bytes, or `0` at the end. All that is allowed is handed over
    /// before [`HttpError::TooLarge`] says that there was more.
    pub(crate) fn read(&mut self, buffer: &mut [u8]) -> Result<usize, HttpError> {
        if self.passed {
            return Err(HttpError::TooLarge);
        }
        // At most one byte past the limit: enough to tell "exactly" from "more".
        let room = match self.left {
            Some(left) => usize::try_from(left.saturating_add(1)).unwrap_or(usize::MAX),
            None => usize::MAX,
        };
        let room = room.min(buffer.len());
        let read = loop {
            match self.reader.read(&mut buffer[..room]) {
                Ok(read) => break read,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    let e = ureq::Error::from(e);
                    return Err(if self.clock.is_timeout(&e) {
                        HttpError::TimedOut
                    } else {
                        HttpError::Body(e.to_string())
                    });
                }
            }
        };
        if read == 0 {
            return Ok(0);
        }
        // Bytes already received are read without waiting, and so without
        // meeting the connection's own deadline.
        self.clock.check()?;
        let Some(left) = self.left else {
            return Ok(read);
        };
        let allowed = usize::try_from(left).unwrap_or(usize::MAX).min(read);
        self.left = Some(left - allowed as u64);
        self.passed = allowed < read;
        if allowed == 0 {
            return Err(HttpError::TooLarge);
        }
        Ok(allowed)
    }

    /// The time limit, which the wait for a reader has to keep as well.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.clock.0
    }
}
