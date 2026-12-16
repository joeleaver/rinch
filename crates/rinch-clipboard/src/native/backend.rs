//! The backend seam: the system clipboard as the worker sees it, arboard's
//! implementation of it, and the stand-in for a clipboard that could not be
//! created.

use crate::{ClipboardError, ClipboardResult, ImageData};

impl From<arboard::Error> for ClipboardError {
    fn from(err: arboard::Error) -> Self {
        match err {
            arboard::Error::ContentNotAvailable => ClipboardError::ContentTypeMismatch,
            other => ClipboardError::AccessFailed(other.to_string()),
        }
    }
}

// ── The backend seam ─────────────────────────────────────────────────────────

/// The system clipboard, as the worker sees it.
///
/// `&mut self` throughout: the worker owns exactly one backend and runs one job
/// at a time, which is also what arboard wants (`Clipboard` is `Send`, not
/// `Sync`).
pub(crate) trait Backend: Send {
    fn get_text(&mut self) -> ClipboardResult<String>;
    fn set_text(&mut self, text: &str) -> ClipboardResult<()>;
    fn get_html(&mut self) -> ClipboardResult<String>;
    fn set_html(&mut self, html: &str, alt_text: Option<&str>) -> ClipboardResult<()>;
    fn get_image(&mut self) -> ClipboardResult<ImageData<'static>>;
    fn set_image(&mut self, image: ImageData<'_>) -> ClipboardResult<()>;
    fn clear(&mut self) -> ClipboardResult<()>;

    /// Whether this is the stand-in for a backend that could not be created, in
    /// which case the worker throws it away and retries the real one next job.
    fn is_stand_in(&self) -> bool {
        false
    }
}

pub(super) struct ArboardBackend(pub(super) arboard::Clipboard);

impl Backend for ArboardBackend {
    fn get_text(&mut self) -> ClipboardResult<String> {
        Ok(self.0.get_text()?)
    }
    fn set_text(&mut self, text: &str) -> ClipboardResult<()> {
        self.0.set_text(text)?;
        Ok(())
    }
    fn get_html(&mut self) -> ClipboardResult<String> {
        Ok(self.0.get().html()?)
    }
    fn set_html(&mut self, html: &str, alt_text: Option<&str>) -> ClipboardResult<()> {
        self.0.set_html(html, alt_text)?;
        Ok(())
    }
    fn get_image(&mut self) -> ClipboardResult<ImageData<'static>> {
        let image = self.0.get_image()?;
        Ok(ImageData {
            width: image.width,
            height: image.height,
            bytes: image.bytes,
        })
    }
    fn set_image(&mut self, image: ImageData<'_>) -> ClipboardResult<()> {
        self.0.set_image(arboard::ImageData {
            width: image.width,
            height: image.height,
            bytes: image.bytes,
        })?;
        Ok(())
    }
    fn clear(&mut self) -> ClipboardResult<()> {
        self.0.clear()?;
        Ok(())
    }
}

/// The stand-in used when `Clipboard::new()` failed (no display, no compositor).
///
/// Every job still gets an answer — the creation error — instead of the worker
/// dying and taking the queue with it. The worker retries the real backend on
/// the next job, so a clipboard that becomes available later starts working
/// without a restart.
pub(super) struct UnavailableBackend(pub(super) String);

impl UnavailableBackend {
    fn err<T>(&self) -> ClipboardResult<T> {
        Err(ClipboardError::AccessFailed(self.0.clone()))
    }
}

impl Backend for UnavailableBackend {
    fn get_text(&mut self) -> ClipboardResult<String> {
        self.err()
    }
    fn set_text(&mut self, _text: &str) -> ClipboardResult<()> {
        self.err()
    }
    fn get_html(&mut self) -> ClipboardResult<String> {
        self.err()
    }
    fn set_html(&mut self, _html: &str, _alt_text: Option<&str>) -> ClipboardResult<()> {
        self.err()
    }
    fn get_image(&mut self) -> ClipboardResult<ImageData<'static>> {
        self.err()
    }
    fn set_image(&mut self, _image: ImageData<'_>) -> ClipboardResult<()> {
        self.err()
    }
    fn clear(&mut self) -> ClipboardResult<()> {
        self.err()
    }
    fn is_stand_in(&self) -> bool {
        true
    }
}
