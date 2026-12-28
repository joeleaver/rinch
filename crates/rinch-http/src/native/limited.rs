//! A request with limits: [`Request::redirects`], [`Request::timeout`],
//! [`Request::max_response_bytes`], [`Request::public_addresses_only`].
//!
//! It runs on the same agents as any other request, so it shares their cookies.
//! What differs:
//!
//! - Redirects are followed here and not by `ureq`, one request per step, by the
//!   same rules, except that a `Host` header meant for the first server is not
//!   sent to the next, and that a `Location` is read as browsers do
//!   (`//host/path` names a host), and that a `GET` made of a `POST` does not
//!   state the length of the body it lost (`ureq` 3.1 does, and hangs). Each address is thus read before it is used: `ureq` panics on
//!   one its cookie jar cannot parse (`http://1.2.3.256/`), which a server could
//!   send as a `Location`.
//! - With a time limit or public addresses only, each step has a connection of
//!   its own, made in `dial.rs`.
//! - The body is counted as it is handed over, after decompression.

use std::io::Read;
use std::time::{Duration, Instant};

use ureq::http::{HeaderMap, StatusCode, Uri, header::LOCATION};
use url::Url;

use super::dial::{Dial, NotPublic, dialling};
use super::interrupt::Interrupt;
use super::{agent_for, collect_headers, map_ureq_error, start_with};
use crate::{HttpError, Method, Redirects, Request, Response};

/// The time a request without [`Request::timeout`] has, all of it.
pub(super) const BUILT_IN_LIMIT: Duration = Duration::from_secs(60);
/// The part of it that connecting may take.
pub(super) const CONNECT_LIMIT: Duration = Duration::from_secs(30);

/// The longest time limit; `Instant` has an end, which an app's
/// `Duration::MAX` would pass.
const LONGEST: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// Redirects followed before giving up, as `ureq` counts them.
const MAX_REDIRECTS: usize = 10;

/// The most [`fetch`] reads without [`Request::max_response_bytes`], as
/// `ureq`'s `read_to_vec` does for a request without limits.
const DEFAULT_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// One step of a request: the request itself, or a redirect followed.
pub(super) struct Hop {
    clock: Clock,
    public_only: bool,
    interrupt: Interrupt,
}

impl Hop {
    fn dial(&self) -> Dial {
        if self.clock.asked || self.public_only {
            Dial::Limited {
                deadline: self.clock.deadline,
                public_only: self.public_only,
                interrupt: self.interrupt.clone(),
            }
        } else {
            Dial::Ordinary
        }
    }

    pub(super) fn configure<Any>(
        &self,
        builder: ureq::RequestBuilder<Any>,
    ) -> ureq::RequestBuilder<Any> {
        let mut config = builder
            .config()
            // Any redirect comes back as an answer.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_global(Some(self.clock.left()));
        if self.clock.asked {
            // The caller's limit is the only one.
            config = config.timeout_connect(None);
        }
        if self.public_only {
            // Without this the environment's proxy would look the name up and
            // connect in our place.
            config = config.proxy(None);
        }
        if matches!(self.dial(), Dial::Limited { .. }) {
            // No connection is young enough to be taken from the pool, where
            // they were made with no check and no deadline.
            config = config.max_idle_age(Duration::ZERO);
        }
        config.build()
    }
}

/// When a request must be over.
#[derive(Clone, Copy)]
struct Clock {
    deadline: Instant,
    /// By the caller, and not by [`BUILT_IN_LIMIT`].
    asked: bool,
}

impl Clock {
    fn start(limit: Option<Duration>) -> Self {
        Self {
            deadline: Instant::now() + limit.unwrap_or(BUILT_IN_LIMIT).min(LONGEST),
            asked: limit.is_some(),
        }
    }

    fn left(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// What running out of time is called. The built-in limit's errors are
    /// those of a request without limits.
    fn check(&self, otherwise: impl FnOnce(String) -> HttpError) -> Result<(), HttpError> {
        if !self.left().is_zero() {
            Ok(())
        } else if self.asked {
            Err(HttpError::TimedOut)
        } else {
            Err(otherwise(
                ureq::Error::Timeout(ureq::Timeout::Global).to_string(),
            ))
        }
    }

    fn is_timeout(&self, e: &ureq::Error) -> bool {
        self.asked && (matches!(e, ureq::Error::Timeout(_)) || self.left().is_zero())
    }
}

/// An answer whose body is still to be read.
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: LimitedBody,
}

pub(super) fn fetch(request: Request) -> Result<Response, HttpError> {
    let asked = request.max_response_bytes;
    let request = Request {
        max_response_bytes: Some(asked.unwrap_or(DEFAULT_MAX_BYTES)),
        ..request
    };
    let mut answer = open(request, Interrupt::default())?;
    let mut body = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match answer.body.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => body.extend_from_slice(&buffer[..read]),
            Err(HttpError::TooLarge) if asked.is_none() => {
                let e = ureq::Error::BodyExceedsLimit(DEFAULT_MAX_BYTES);
                return Err(HttpError::Body(e.to_string()));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(Response {
        status: answer.status,
        headers: answer.headers,
        body,
    })
}

/// Issue `request`, following its redirects or refusing them, and return once
/// the status and headers of the answer are in. `interrupt` ends a request with
/// a connection of its own; any other has the built-in time limit.
pub(crate) fn open(mut request: Request, interrupt: Interrupt) -> Result<Answer, HttpError> {
    let hop = Hop {
        clock: Clock::start(request.timeout),
        public_only: request.public_addresses_only,
        interrupt,
    };
    let agent = agent_for(request.credentials);
    let mut followed = 0;
    loop {
        let url = checked_url(&request.url)?;
        hop.clock.check(HttpError::Network)?;
        let response = dialling(hop.dial(), || start_with(&agent, &request, Some(&hop))).map_err(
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
                    if followed == MAX_REDIRECTS {
                        return Err(map_ureq_error(ureq::Error::TooManyRedirects));
                    }
                    followed += 1;
                    let to = redirected_url(&url, response.headers())?;
                    redirect(&mut request, status, to)?;
                    continue;
                }
            }
        }
        return Ok(Answer {
            status: status.as_u16(),
            headers: collect_headers(&response),
            body: LimitedBody {
                reader: response.into_body().into_reader(),
                left: request.max_response_bytes,
                passed: false,
                clock: hop.clock,
            },
        });
    }
}

/// `url`, once both parsers `ureq` puts it through accept it.
fn checked_url(url: &str) -> Result<Url, HttpError> {
    let invalid = |e: &dyn std::fmt::Display| HttpError::InvalidRequest(format!("{e}: {url}"));
    let uri: Uri = url.parse().map_err(|e| invalid(&e))?;
    Url::parse(&uri.to_string()).map_err(|e| invalid(&e))
}

fn redirected_url(from: &Url, headers: &HeaderMap) -> Result<String, HttpError> {
    let location = headers
        .get_all(LOCATION)
        .iter()
        .next_back()
        .ok_or_else(|| HttpError::Network("redirected without a location header".into()))?;
    let to = location
        .to_str()
        .ok()
        .and_then(|location| from.join(location).ok());
    to.map(String::from)
        .ok_or_else(|| HttpError::Network(format!("redirected to a bad address: {location:?}")))
}

/// Turn `request` into the one a redirect asks for, by `ureq`'s rules, which
/// are curl's: a 307 or 308 keeps the method, and is not followed with one that
/// changes something; any other becomes a `GET` without a body.
fn redirect(request: &mut Request, status: StatusCode, to: String) -> Result<(), HttpError> {
    if matches!(
        status,
        StatusCode::TEMPORARY_REDIRECT | StatusCode::PERMANENT_REDIRECT
    ) && request.method != Method::Get
    {
        return Err(map_ureq_error(ureq::Error::RedirectFailed));
    }
    request.method = Method::Get;
    request.body = None;
    request.url = to;
    // What was meant for the first server. The cookie jar adds what is the
    // next one's.
    const DROPPED: [&str; 4] = ["authorization", "cookie", "content-length", "host"];
    request
        .headers
        .retain(|(name, _)| !DROPPED.iter().any(|d| name.eq_ignore_ascii_case(d)));
    Ok(())
}

/// A body that ends in an error once it passes its size or its time.
pub(crate) struct LimitedBody {
    reader: ureq::BodyReader<'static>,
    /// Bytes that may still come. Counted here, after decompression.
    left: Option<u64>,
    /// More than that came.
    passed: bool,
    clock: Clock,
}

impl LimitedBody {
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
        self.clock.check(HttpError::Body)?;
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

    pub(crate) fn deadline(&self) -> Instant {
        self.clock.deadline
    }

    /// The error for a body whose reader took longer than the time limit.
    pub(crate) fn too_late(&self) -> HttpError {
        self.clock
            .check(HttpError::Body)
            .err()
            .unwrap_or(HttpError::TimedOut)
    }
}
