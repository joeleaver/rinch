//! Response bodies read as they arrive, and requests that can be cancelled
//! (issue #3896).

#[cfg_attr(target_arch = "wasm32", path = "stream/wasm.rs")]
#[cfg_attr(not(target_arch = "wasm32"), path = "stream/native.rs")]
mod backend;

use crate::{HttpError, Request, Response};

/// Issue `request` and resolve once its status and headers are in, with the
/// body still to come.
///
/// ```ignore
/// let mut answer = rinch_http::fetch_stream(Request::get("/big.bin")).await?;
/// while let Some(bytes) = answer.chunk().await? {
///     received.update(|n| *n += bytes.len());
/// }
/// ```
///
/// **Dropping cancels.** Drop the future before it resolves, or the
/// [`StreamingResponse`] before its body has ended, and the request is over: in
/// the browser it is aborted at once; natively its connection is closed at once,
/// except while it is connecting: that goes on for up to 30 seconds, or with a
/// [`timeout`](Request::timeout()) until that, or until the system gives the
/// address up (about two minutes on Linux). On Windows a request whose body the
/// server has stopped taking goes on until the server takes more or answers, or
/// the request fails for its [`timeout`](Request::timeout()) or for silence. A
/// server that has received the request may still act on it.
///
/// The request starts when the future is first polled, on the page, in a web
/// worker and natively alike; natively a thread of its own reads the body, a few
/// pieces ahead of [`chunk`](StreamingResponse::chunk) and no further. A stream
/// may take any time, and so may the app between two chunks; what ends it when
/// nothing arrives is described at [`timeout`](Request::timeout()). A
/// [`Request`]'s own limits hold for the body as well: its [`timeout`](Request::timeout()) until the last
/// byte, and [`max_response_bytes`](Request::max_response_bytes()) with an error
/// after the last byte allowed.
pub async fn fetch_stream(request: Request) -> Result<StreamingResponse, HttpError> {
    let (status, headers, body) = backend::open(request).await?;
    Ok(StreamingResponse {
        status,
        headers,
        body,
        failed: None,
    })
}

/// An answer whose body is read piece by piece, from [`fetch_stream`]. Dropping
/// it cancels what is left of the request.
#[non_exhaustive]
pub struct StreamingResponse {
    /// The HTTP status. As with [`Response`], a non-2xx one is not an error.
    pub status: u16,
    /// The response headers, as `(name, value)` pairs.
    pub headers: Vec<(String, String)>,
    body: backend::Body,
    /// What ended the body early, told again by every later `chunk`: a body cut
    /// short must not read as one that ended.
    failed: Option<HttpError>,
}

impl std::fmt::Debug for StreamingResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamingResponse")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .finish_non_exhaustive()
    }
}

impl StreamingResponse {
    /// Whether the status code is in the 2xx success range.
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The first value of the response header named `name` (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        crate::find_header(&self.headers, name)
    }

    /// The next piece of the body, or `None` once all of it has been read.
    ///
    /// A piece is never empty, and is whatever arrived together: its edges mean
    /// nothing (a character may be split between two). An error is final. A
    /// `chunk` future dropped before it resolves loses nothing: the next call
    /// returns that piece.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let next = self.body.next().await;
        if let Err(e) = &next {
            self.failed = Some(e.clone());
        }
        next
    }

    /// Read what is left of the body and answer it as [`fetch`](crate::fetch)
    /// would: the way to a whole response that can still be cancelled.
    pub async fn into_response(mut self) -> Result<Response, HttpError> {
        let mut body = Vec::new();
        while let Some(bytes) = self.chunk().await? {
            body.extend_from_slice(&bytes);
        }
        Ok(Response {
            status: self.status,
            headers: self.headers,
            body,
        })
    }
}
