//! Native clipboard implementation: one worker thread owning one `arboard::Clipboard`.
//!
//! # Why a worker thread (issue #149)
//!
//! A clipboard *read* is a request to whichever process owns the selection. On
//! X11 arboard waits up to 4 seconds for an answer, so a read issued from an
//! event handler froze the whole UI for that long — and the built-in editor
//! paste chained three of them, stacking the worst case.
//!
//! The fix is not to make the read faster (we don't own the other process) but
//! to take it off the UI thread and let a caller stop waiting. Both need the
//! clipboard to live somewhere a caller can *talk to* rather than *hold*:
//!
//! - Every operation is a [`Job`](worker::Job) — a closure posted to the
//!   worker, run there with exclusive access to the backend.
//! - The blocking API posts a job and waits on a reply channel. Dropping that
//!   wait (a timeout) does **not** cancel the job: it still runs to completion on
//!   the worker and its reply is discarded, so the requests queued behind it move
//!   as soon as it finishes. Under the old global `Mutex<Clipboard>` an
//!   abandoning caller could not exist at all — the lock was held for the whole
//!   stall.
//! - The async API posts a job that calls the user's callback on the worker.
//!
//! # Backend seam
//!
//! The worker talks to a [`Backend`](backend::Backend), not to arboard
//! directly, so the queueing, timeout and probe logic is testable with no
//! X11/Wayland display — which CI does not have.
//! [`ArboardBackend`](backend::ArboardBackend) is the only production
//! implementation.

mod backend;
#[cfg(feature = "test-backend")]
mod in_memory;
#[cfg(test)]
mod tests;
mod worker;

use std::time::Duration;

#[cfg(doc)]
use crate::ClipboardError;
use crate::{ClipboardResult, ImageData, RichPaste};

#[cfg(feature = "test-backend")]
pub use in_memory::use_in_memory_clipboard;
use worker::{rich_probe, rich_with_text_probe, run_async, run_blocking, submit};

// ── Blocking API (unchanged signatures) ──────────────────────────────────────

/// Copy text to the clipboard.
pub fn copy_text(text: impl AsRef<str>) -> ClipboardResult<()> {
    let text = text.as_ref().to_string();
    run_blocking(move |b| b.set_text(&text), None)
}

/// Copy text to the clipboard **without waiting** for the write to happen.
///
/// The write is queued on the clipboard worker, so a copy issued from an event
/// handler never blocks the UI thread — not even behind an in-flight paste that
/// is stalled on a hung selection owner. Errors are dropped; use [`copy_text`]
/// when the result matters.
pub fn copy_text_async(text: impl AsRef<str>) {
    let text = text.as_ref().to_string();
    // A write has no result to deliver, so a failed post is simply a copy that
    // did not happen — exactly what `let _ = copy_text(..)` already meant.
    submit(Box::new(move |b| {
        let _ = b.set_text(&text);
    }));
}

/// Copy text **without waiting**, and report the write's result: `on_done` is
/// called with what the clipboard said, **on the clipboard worker thread** (see
/// the module docs for hopping back to the UI). The shape a "Copied" confirmation
/// needs on every target — on the web it is the browser's answer to
/// `navigator.clipboard.writeText`.
pub fn copy_text_then(
    text: impl AsRef<str>,
    on_done: impl FnOnce(ClipboardResult<()>) + Send + 'static,
) {
    let text = text.as_ref().to_string();
    run_async(move |b| b.set_text(&text), on_done);
}

/// Paste text from the clipboard.
///
/// Blocks until the clipboard owner answers — potentially seconds. Prefer
/// [`paste_text_timeout`] or [`paste_text_async`] on an interactive path.
pub fn paste_text() -> ClipboardResult<String> {
    run_blocking(|b| b.get_text(), None)
}

/// [`paste_text`], giving up after `timeout` with [`ClipboardError::TimedOut`].
pub fn paste_text_timeout(timeout: Duration) -> ClipboardResult<String> {
    run_blocking(|b| b.get_text(), Some(timeout))
}

/// [`paste_text`] without blocking: `on_done` is called with the result **on the
/// clipboard worker thread** (see the module docs for hopping back to the UI).
pub fn paste_text_async(on_done: impl FnOnce(ClipboardResult<String>) + Send + 'static) {
    run_async(|b| b.get_text(), on_done);
}

/// Check if the clipboard contains text.
pub fn has_text() -> bool {
    paste_text().is_ok()
}

/// Clear the clipboard contents.
pub fn clear() -> ClipboardResult<()> {
    run_blocking(|b| b.clear(), None)
}

/// Copy an image to the clipboard.
///
/// The image data should be in RGBA format.
pub fn copy_image(image: ImageData) -> ClipboardResult<()> {
    let image = image.into_owned();
    run_blocking(move |b| b.set_image(image), None)
}

/// Paste an image from the clipboard.
///
/// Returns the image data in RGBA format.
pub fn paste_image() -> ClipboardResult<ImageData<'static>> {
    run_blocking(|b| b.get_image(), None)
}

/// [`paste_image`], giving up after `timeout` with [`ClipboardError::TimedOut`].
pub fn paste_image_timeout(timeout: Duration) -> ClipboardResult<ImageData<'static>> {
    run_blocking(|b| b.get_image(), Some(timeout))
}

/// [`paste_image`] without blocking; `on_done` runs on the clipboard worker thread.
pub fn paste_image_async(
    on_done: impl FnOnce(ClipboardResult<ImageData<'static>>) + Send + 'static,
) {
    run_async(|b| b.get_image(), on_done);
}

/// Check if the clipboard contains an image.
pub fn has_image() -> bool {
    paste_image().is_ok()
}

/// Copy HTML to the clipboard with a plain-text fallback.
///
/// Places both `text/html` and `text/plain` MIME types on the clipboard.
/// Applications that understand HTML will get the rich content, while
/// others fall back to the plain text.
pub fn copy_html(html: impl AsRef<str>, alt_text: Option<&str>) -> ClipboardResult<()> {
    let html = html.as_ref().to_string();
    let alt = alt_text.map(str::to_string);
    run_blocking(move |b| b.set_html(&html, alt.as_deref()), None)
}

/// [`copy_html`] without waiting for the write — see [`copy_text_async`].
pub fn copy_html_async(html: impl AsRef<str>, alt_text: Option<&str>) {
    let html = html.as_ref().to_string();
    let alt = alt_text.map(str::to_string);
    // Errors are dropped, as in `copy_text_async`.
    submit(Box::new(move |b| {
        let _ = b.set_html(&html, alt.as_deref());
    }));
}

/// [`copy_html`] without waiting, reporting the write's result as
/// [`copy_text_then`] does (on the clipboard worker thread).
pub fn copy_html_then(
    html: impl AsRef<str>,
    alt_text: Option<&str>,
    on_done: impl FnOnce(ClipboardResult<()>) + Send + 'static,
) {
    let html = html.as_ref().to_string();
    let alt = alt_text.map(str::to_string);
    run_async(move |b| b.set_html(&html, alt.as_deref()), on_done);
}

/// Paste HTML from the clipboard.
///
/// Returns the HTML content if the clipboard contains `text/html`.
/// Returns `Err(ContentTypeMismatch)` if no HTML is available.
pub fn paste_html() -> ClipboardResult<String> {
    run_blocking(|b| b.get_html(), None)
}

/// [`paste_html`], giving up after `timeout` with [`ClipboardError::TimedOut`].
pub fn paste_html_timeout(timeout: Duration) -> ClipboardResult<String> {
    run_blocking(|b| b.get_html(), Some(timeout))
}

/// [`paste_html`] without blocking; `on_done` runs on the clipboard worker thread.
pub fn paste_html_async(on_done: impl FnOnce(ClipboardResult<String>) + Send + 'static) {
    run_async(|b| b.get_html(), on_done);
}

/// Check if the clipboard contains HTML.
pub fn has_html() -> bool {
    paste_html().is_ok()
}

/// The richest content on the clipboard — `text/html`, else a bitmap, else
/// `text/plain` — resolved in **one** trip to the clipboard.
pub fn paste_rich() -> ClipboardResult<RichPaste> {
    run_blocking(rich_probe, None)
}

/// [`paste_rich`], giving up after `timeout` with [`ClipboardError::TimedOut`].
pub fn paste_rich_timeout(timeout: Duration) -> ClipboardResult<RichPaste> {
    run_blocking(rich_probe, Some(timeout))
}

/// [`paste_rich`] without blocking; `on_done` runs on the clipboard worker thread.
///
/// This is the shape the built-in editor paste uses: one dispatch, one worker
/// pass, one completion — never three stacked worst-case stalls.
pub fn paste_rich_async(on_done: impl FnOnce(ClipboardResult<RichPaste>) + Send + 'static) {
    run_async(rich_probe, on_done);
}

/// [`paste_rich`], and the `text/plain` flavour when the richest answer is
/// `text/html`: `(RichPaste::Html(html), Some(text))` for a copy that offers both
/// (a browser's selection, an address bar's link). The second value is `None`
/// when the first is [`RichPaste::Text`] (it *is* the text) or an image, or the
/// clipboard offers no text beside its html. One trip to the clipboard.
///
/// For a consumer that decides by the text before it takes the html — the
/// editor's paste hook, which is how an app sees that a paste is a URL.
pub fn paste_rich_with_text() -> ClipboardResult<(RichPaste, Option<String>)> {
    run_blocking(rich_with_text_probe, None)
}

/// [`paste_rich_with_text`], giving up after `timeout` with
/// [`ClipboardError::TimedOut`].
pub fn paste_rich_with_text_timeout(
    timeout: Duration,
) -> ClipboardResult<(RichPaste, Option<String>)> {
    run_blocking(rich_with_text_probe, Some(timeout))
}

/// [`paste_rich_with_text`] without blocking; `on_done` runs on the clipboard
/// worker thread. What the built-in editor's Ctrl+V uses.
pub fn paste_rich_with_text_async(
    on_done: impl FnOnce(ClipboardResult<(RichPaste, Option<String>)>) + Send + 'static,
) {
    run_async(rich_with_text_probe, on_done);
}
