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
    /// Counts the frames: raised with each.
    pub(super) serial: u64,
    /// The frames of a presenter thread that place the surface by its pixels
    /// (`PlacedPixels`).
    pub(super) placed: usize,
    /// While [`Self::placed`]: the frame before, whose memory the next is
    /// copied into, outside the lock.
    pub(super) spare: Option<Arc<Vec<u8>>>,
}

impl SurfaceBuffer {
    /// Copy `pixels` into `into` if nobody else reads it, or a new buffer.
    fn fill(into: &mut Arc<Vec<u8>>, pixels: &[u8]) {
        match Arc::get_mut(into) {
            Some(own) => {
                own.clear();
                own.extend_from_slice(pixels);
            }
            None => *into = Arc::new(pixels.to_vec()),
        }
    }

    fn note(&mut self, width: u32, height: u32, opaque: bool) {
        self.width = width;
        self.height = height;
        self.opaque = opaque;
        self.serial += 1;
    }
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
    pub(super) surface_id: usize,
    /// The interface thread the surface is on.
    pub(super) home: rinch_core::HostThread,
    pub(super) shared: Arc<SurfaceShared>,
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
        self.store(pixels, width, height, opaque);

        self.needs_redraw.store(true, Ordering::Release);

        // Request a repaint directly — calls window.request_redraw() without
        // routing through the event loop queue. This eliminates a full
        // event-loop round-trip of latency for high-performance surfaces.
        // With a presenter thread that shows the frame alone (#3894) no
        // paint is asked for.
        pixels_ready(self.surface_id, self.home);

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            web_blit_surface(self.surface_id, &self.buffer);
        }
    }

    /// Make `pixels` the surface's frame. The lock is held for the copy only
    /// while no presenter thread reads the buffer.
    fn store(&self, pixels: &[u8], width: u32, height: u32, opaque: bool) {
        let mut buf = self.buffer.lock().unwrap();
        if buf.placed == 0 {
            SurfaceBuffer::fill(&mut buf.pixels, pixels);
            buf.note(width, height, opaque);
            return;
        }
        // Another writer that comes meanwhile finds no spare, and makes one.
        let mut next = buf.spare.take().unwrap_or_default();
        drop(buf);
        SurfaceBuffer::fill(&mut next, pixels);
        #[cfg(test)]
        copy_probe::copied(&self.buffer);
        let mut buf = self.buffer.lock().unwrap();
        let old = std::mem::replace(&mut buf.pixels, next);
        buf.note(width, height, opaque);
        let unkept = if buf.placed > 0 {
            buf.spare.replace(old)
        } else {
            Some(old)
        };
        drop(buf);
        drop(unkept);
    }
}

/// Tests only: whether the buffer was free while a placed frame was copied.
#[cfg(test)]
pub(crate) mod copy_probe {
    use super::*;

    thread_local! {
        /// The copies made with the lock free, and with it held.
        pub(crate) static COPIES: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }

    pub(super) fn copied(buffer: &Mutex<SurfaceBuffer>) {
        let free = u32::from(buffer.try_lock().is_ok());
        COPIES.with(|c| c.set((c.get().0 + free, c.get().1 + 1 - free)));
    }
}
