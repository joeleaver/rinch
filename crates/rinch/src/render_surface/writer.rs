//! A surface's CPU pixel buffer and the thread-safe [`SurfaceWriter`] that
//! fills it.

use super::*;

// ── SurfaceBuffer ────────────────────────────────────────────────────────────

/// Shared pixel buffer between the writer thread and the main thread.
pub(crate) struct SurfaceBuffer {
    /// Shared with whatever paint was handed it (`SurfacePixelData::data`),
    /// so collecting a frame copies nothing; `submit_frame` writes in place
    /// when nothing else holds it and allocates a fresh buffer when a paint
    /// still does.
    pub(super) pixels: Arc<Vec<u8>>,
    pub(super) width: u32,
    pub(super) height: u32,
    /// Every alpha in `pixels` is 255. Found by `submit_frame` on the thread
    /// that submits, so the UI thread neither scans nor premultiplies an
    /// opaque frame (#361).
    pub(super) opaque: bool,
}

// ── SurfaceWriter ────────────────────────────────────────────────────────────

/// Write handle for submitting frames from any thread.
///
/// This is `Send + Sync + Clone` so it can be sent to render threads,
/// worker pools, or async runtimes.
#[derive(Clone)]
pub struct SurfaceWriter {
    pub(super) buffer: Arc<Mutex<SurfaceBuffer>>,
    pub(super) needs_redraw: Arc<AtomicBool>,
    #[cfg_attr(
        not(any(
            feature = "windowing",
            all(target_arch = "wasm32", target_os = "unknown")
        )),
        allow(dead_code)
    )]
    pub(super) surface_id: usize,
}

impl SurfaceWriter {
    /// Submit a new RGBA frame. Non-blocking (locks a mutex briefly).
    ///
    /// `pixels` must be `width * height * 4` bytes of RGBA8 data.
    /// Wakes the event loop so the frame is composited on the next paint.
    pub fn submit_frame(&self, pixels: &[u8], width: u32, height: u32) {
        debug_assert_eq!(
            pixels.len(),
            (width * height * 4) as usize,
            "pixel buffer size mismatch: expected {}x{}x4={}, got {}",
            width,
            height,
            width * height * 4,
            pixels.len()
        );

        // Scanned here, before the lock and on the submitting thread: a
        // producer's frame is usually opaque, and knowing it lets the software
        // painter skip the premultiply — and, at the viewport's own size, copy
        // rows instead of sampling (#361).
        let opaque = pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
        {
            let mut buf = self.buffer.lock().unwrap();
            match Arc::get_mut(&mut buf.pixels) {
                Some(own) => {
                    own.clear();
                    own.extend_from_slice(pixels);
                }
                None => buf.pixels = Arc::new(pixels.to_vec()),
            }
            buf.width = width;
            buf.height = height;
            buf.opaque = opaque;
        }

        self.needs_redraw.store(true, Ordering::Release);

        #[cfg(feature = "windowing")]
        {
            // Request a repaint directly — calls window.request_redraw() without
            // routing through the event loop queue. This eliminates a full
            // event-loop round-trip of latency for high-performance surfaces.
            request_repaint(self.surface_id);
        }

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            web_blit_surface(self.surface_id, &self.buffer);
        }
    }
}
