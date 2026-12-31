//! iOS clipboard implementation over `UIPasteboard`: plain text and HTML.
//!
//! Bitmaps are [`ClipboardError::NotSupported`] for now: `UIPasteboard` hands
//! them over as a `UIImage` or encoded data, never as the RGBA this crate's
//! [`ImageData`] carries.
//!
//! Reading another app's content makes iOS 16 and later ask the user, and the
//! read blocks until they answer. The `has_*` probes only look at the types
//! on offer, so they never ask.

use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};
use objc2_ui_kit::UIPasteboard;

use super::{ClipboardError, ClipboardResult, ImageData, RichPaste};

/// `UTType.html`'s identifier.
const HTML: &str = "public.html";
/// `UTType.utf8PlainText`'s identifier.
const TEXT: &str = "public.utf8-plain-text";

pub fn copy_text(text: impl AsRef<str>) -> ClipboardResult<()> {
    let board = UIPasteboard::generalPasteboard();
    // SAFETY: a plain property setter on the shared pasteboard, which UIKit
    // lets any thread use.
    unsafe { board.setString(Some(&NSString::from_str(text.as_ref()))) };
    Ok(())
}

pub fn paste_text() -> ClipboardResult<String> {
    let board = UIPasteboard::generalPasteboard();
    // SAFETY: a plain property getter, as in `copy_text`.
    match unsafe { board.string() } {
        Some(text) => Ok(text.to_string()),
        None => Err(ClipboardError::ContentTypeMismatch),
    }
}

pub fn has_text() -> bool {
    // SAFETY: a plain property getter, as in `copy_text`.
    unsafe { UIPasteboard::generalPasteboard().hasStrings() }
}

pub fn clear() -> ClipboardResult<()> {
    let nothing = NSArray::<NSDictionary<NSString, AnyObject>>::new();
    // SAFETY: an empty array holds no value of a wrong type.
    unsafe { UIPasteboard::generalPasteboard().setItems(&nothing) };
    Ok(())
}

pub fn copy_image(_image: ImageData) -> ClipboardResult<()> {
    Err(ClipboardError::NotSupported)
}

pub fn paste_image() -> ClipboardResult<ImageData<'static>> {
    Err(ClipboardError::NotSupported)
}

pub fn has_image() -> bool {
    false
}

/// One pasteboard item carrying the HTML and, beside it, `alt_text` for apps
/// that paste plain text.
pub fn copy_html(html: impl AsRef<str>, alt_text: Option<&str>) -> ClipboardResult<()> {
    let board = UIPasteboard::generalPasteboard();
    let html_data = NSData::with_bytes(html.as_ref().as_bytes());
    let html_type = NSString::from_str(HTML);
    let Some(alt_text) = alt_text else {
        board.setData_forPasteboardType(&html_data, &html_type);
        return Ok(());
    };
    let text_data = NSData::with_bytes(alt_text.as_bytes());
    let text_type = NSString::from_str(TEXT);
    let item: Retained<NSDictionary<NSString, AnyObject>> =
        NSDictionary::from_slices(&[&*html_type, &*text_type], &[&**html_data, &**text_data]);
    // SAFETY: every value is an `NSData`, which any pasteboard type takes.
    unsafe { board.setItems(&NSArray::from_retained_slice(&[item])) };
    Ok(())
}

pub fn paste_html() -> ClipboardResult<String> {
    let board = UIPasteboard::generalPasteboard();
    let data = board
        .dataForPasteboardType(&NSString::from_str(HTML))
        .ok_or(ClipboardError::ContentTypeMismatch)?;
    Ok(String::from_utf8_lossy(&data.to_vec()).into_owned())
}

pub fn has_html() -> bool {
    let types = NSArray::from_retained_slice(&[NSString::from_str(HTML)]);
    UIPasteboard::generalPasteboard().containsPasteboardTypes(&types)
}

// ── Timed / callback API ──────────────────────────────────────────────────────
//
// `UIPasteboard` is the system's own and answers in place, so every variant is
// a passthrough, as on Android: the callback runs on the calling thread,
// before the `*_async` call returns, and a timeout is not applied.

pub fn copy_text_async(text: impl AsRef<str>) {
    let _ = copy_text(text);
}

pub fn copy_text_then(
    text: impl AsRef<str>,
    on_done: impl FnOnce(ClipboardResult<()>) + Send + 'static,
) {
    on_done(copy_text(text));
}

pub fn paste_text_timeout(_timeout: Duration) -> ClipboardResult<String> {
    paste_text()
}

pub fn paste_text_async(on_done: impl FnOnce(ClipboardResult<String>) + Send + 'static) {
    on_done(paste_text());
}

pub fn paste_image_timeout(_timeout: Duration) -> ClipboardResult<ImageData<'static>> {
    paste_image()
}

pub fn paste_image_async(
    on_done: impl FnOnce(ClipboardResult<ImageData<'static>>) + Send + 'static,
) {
    on_done(paste_image());
}

pub fn copy_html_async(html: impl AsRef<str>, alt_text: Option<&str>) {
    let _ = copy_html(html, alt_text);
}

pub fn copy_html_then(
    html: impl AsRef<str>,
    alt_text: Option<&str>,
    on_done: impl FnOnce(ClipboardResult<()>) + Send + 'static,
) {
    on_done(copy_html(html, alt_text));
}

pub fn paste_html_timeout(_timeout: Duration) -> ClipboardResult<String> {
    paste_html()
}

pub fn paste_html_async(on_done: impl FnOnce(ClipboardResult<String>) + Send + 'static) {
    on_done(paste_html());
}

/// HTML first, then plain text.
pub fn paste_rich() -> ClipboardResult<RichPaste> {
    if has_html() {
        return paste_html().map(RichPaste::Html);
    }
    match paste_text() {
        Ok(text) if !text.is_empty() => Ok(RichPaste::Text(text)),
        Ok(_) => Err(ClipboardError::ContentTypeMismatch),
        Err(e) => Err(e),
    }
}

pub fn paste_rich_timeout(_timeout: Duration) -> ClipboardResult<RichPaste> {
    paste_rich()
}

pub fn paste_rich_async(on_done: impl FnOnce(ClipboardResult<RichPaste>) + Send + 'static) {
    on_done(paste_rich());
}

/// [`paste_rich`], and beside HTML the plain text it was copied with.
pub fn paste_rich_with_text() -> ClipboardResult<(RichPaste, Option<String>)> {
    let rich = paste_rich()?;
    let text = match &rich {
        RichPaste::Html(_) if has_text() => paste_text().ok(),
        _ => None,
    };
    Ok((rich, text))
}

pub fn paste_rich_with_text_timeout(
    _timeout: Duration,
) -> ClipboardResult<(RichPaste, Option<String>)> {
    paste_rich_with_text()
}

pub fn paste_rich_with_text_async(
    on_done: impl FnOnce(ClipboardResult<(RichPaste, Option<String>)>) + Send + 'static,
) {
    on_done(paste_rich_with_text());
}
