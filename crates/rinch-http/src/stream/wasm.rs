//! The browser half: a `ReadableStream` reader, and an `AbortController` that
//! a drop fires.

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, ReadableStreamDefaultReader};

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
    _abort: AbortOnDrop,
}

pub(super) async fn open(
    request: Request,
) -> Result<(u16, Vec<(String, String)>, Body), HttpError> {
    let abort = AbortOnDrop(AbortController::new().map_err(|e| HttpError::Network(js_err(&e)))?);
    let response = send(request, Some(&abort.0.signal())).await?;
    let body = Body {
        reader: response
            .body()
            .map(|stream| stream.get_reader().unchecked_into()),
        reading: None,
        _abort: abort,
    };
    Ok((
        response.status(),
        collect_headers(&response.headers()),
        body,
    ))
}

impl Body {
    pub(super) async fn next(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        while let Some(reader) = &self.reader {
            let reading = self
                .reading
                .get_or_insert_with(|| JsFuture::from(reader.read()));
            let read = reading.await;
            self.reading = None;
            // `{ value: Uint8Array, done: false }` or `{ done: true }`.
            let read = read.map_err(|e| HttpError::Body(js_err(&e)))?;
            let field = |name: &str| {
                js_sys::Reflect::get(&read, &name.into()).map_err(|e| HttpError::Body(js_err(&e)))
            };
            if field("done")?.is_truthy() {
                self.reader = None;
                break;
            }
            let bytes = js_sys::Uint8Array::new(&field("value")?).to_vec();
            if !bytes.is_empty() {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }
}
