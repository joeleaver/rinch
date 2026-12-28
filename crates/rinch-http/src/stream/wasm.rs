//! The browser half: a `ReadableStream` reader, and an `AbortController` that
//! a drop fires.

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, ReadableStreamDefaultReader};

use crate::wasm::limits::Timer;
use crate::wasm::{collect_headers, js_err, send};
use crate::{HttpError, Request};

/// Aborts its request when dropped. Once the body has been read to its end
/// there is nothing left to abort, and it does nothing.
struct AbortOnDrop(AbortController);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) struct Body {
    /// `None` once the body has ended (or for an answer that has none).
    reader: Option<ReadableStreamDefaultReader>,
    /// The read in progress. Kept here, not in `next`'s future, so dropping
    /// that future does not lose the piece it was waiting for.
    reading: Option<JsFuture>,
    timer: Option<Timer>,
    /// Bytes that may still be handed over, with a limit on them.
    left: Option<u64>,
    /// More than that came.
    passed: bool,
    abort: AbortOnDrop,
}

pub(super) async fn open(
    request: Request,
) -> Result<(u16, Vec<(String, String)>, Body), HttpError> {
    let abort = AbortOnDrop(AbortController::new().map_err(|e| HttpError::Network(js_err(&e)))?);
    if request.timeout.is_some_and(|limit| limit.is_zero()) {
        return Err(HttpError::TimedOut);
    }
    let timer = request.timeout.map(|limit| Timer::start(limit, &abort.0));
    let response = send(&request, Some(&abort.0.signal())).await;
    if expired(&timer) {
        return Err(HttpError::TimedOut);
    }
    let response = response?;
    let body = Body {
        reader: response
            .body()
            .map(|stream| stream.get_reader().unchecked_into()),
        reading: None,
        timer,
        left: request.max_response_bytes,
        passed: false,
        abort,
    };
    Ok((
        response.status(),
        collect_headers(&response.headers()),
        body,
    ))
}

fn expired(timer: &Option<Timer>) -> bool {
    timer.as_ref().is_some_and(Timer::expired)
}

impl Body {
    pub(super) async fn next(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        if self.passed {
            return Err(HttpError::TooLarge);
        }
        let Some(mut bytes) = self.read().await? else {
            return Ok(None);
        };
        if let Some(left) = &mut self.left {
            let allowed = u32::try_from(*left).unwrap_or(u32::MAX);
            if bytes.length() > allowed {
                self.passed = true;
                // The rest is not wanted.
                self.abort.0.abort();
                if allowed == 0 {
                    return Err(HttpError::TooLarge);
                }
                // Cut before it is copied: the browser chose its size.
                bytes = bytes.subarray(0, allowed);
            }
            *left -= u64::from(bytes.length());
        }
        Ok(Some(bytes.to_vec()))
    }

    async fn read(&mut self) -> Result<Option<js_sys::Uint8Array>, HttpError> {
        while let Some(reader) = &self.reader {
            let reading = self
                .reading
                .get_or_insert_with(|| JsFuture::from(reader.read()));
            let read = reading.await;
            self.reading = None;
            if expired(&self.timer) {
                return Err(HttpError::TimedOut);
            }
            // `{ value: Uint8Array, done: false }` or `{ done: true }`.
            let read = read.map_err(|e| HttpError::Body(js_err(&e)))?;
            let field = |name: &str| {
                js_sys::Reflect::get(&read, &name.into()).map_err(|e| HttpError::Body(js_err(&e)))
            };
            if field("done")?.is_truthy() {
                self.reader = None;
                self.timer = None;
                break;
            }
            let bytes = js_sys::Uint8Array::new(&field("value")?);
            if bytes.length() > 0 {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }
}
