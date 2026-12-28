//! A surface's CPU frames as a presenter thread's frames place them (#3894).

use super::*;

/// What a presenter reads of a surface that is not drawn by the interface.
pub(crate) enum PlaceSource {
    /// Its newest texture.
    Texture(Placement),
    /// Its newest CPU frame.
    Pixels(PlacedPixels),
}

impl PlaceSource {
    /// The slot the presenter frees waiting textures of.
    pub(crate) fn slot(&self) -> Option<&Arc<TextureSlot>> {
        match self {
            Self::Texture(placement) => Some(placement.slot()),
            Self::Pixels(_) => None,
        }
    }

    pub(crate) fn news(&self) -> NewsSource {
        match self {
            Self::Texture(placement) => NewsSource::Texture(placement.slot().clone()),
            Self::Pixels(pixels) => NewsSource::Pixels(pixels.0.clone()),
        }
    }
}

/// Which way a surface's new frame came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameKind {
    Texture,
    Pixels,
}

/// Where a mailbox looks for the size of a placed surface's newest frame.
#[derive(Clone)]
pub(crate) enum NewsSource {
    Texture(Arc<TextureSlot>),
    Pixels(Arc<Mutex<SurfaceBuffer>>),
}

impl NewsSource {
    pub(crate) fn kind(&self) -> FrameKind {
        match self {
            Self::Texture(_) => FrameKind::Texture,
            Self::Pixels(_) => FrameKind::Pixels,
        }
    }

    pub(crate) fn slot(&self) -> Option<&Arc<TextureSlot>> {
        match self {
            Self::Texture(slot) => Some(slot),
            Self::Pixels(_) => None,
        }
    }

    pub(crate) fn newest_size(&self) -> Option<(u32, u32)> {
        match self {
            Self::Texture(slot) => slot.newest_size(),
            Self::Pixels(buffer) => {
                let buf = buffer.lock().unwrap();
                (!buf.pixels.is_empty()).then_some((buf.width, buf.height))
            }
        }
    }
}

/// A surface's CPU buffer in a frame given to a presenter thread. While one
/// is left, a writer keeps a second buffer and copies outside the lock. The
/// buffer outlives the surface's handles.
pub(crate) struct PlacedPixels(Arc<Mutex<SurfaceBuffer>>);

/// A CPU frame, shared with the surface's buffer.
pub(crate) struct NewestPixels {
    pub(crate) pixels: Arc<Vec<u8>>,
    pub(crate) size: (u32, u32),
    /// Which of the surface's frames this is.
    pub(crate) serial: u64,
}

impl PlacedPixels {
    pub(crate) fn new(buffer: Arc<Mutex<SurfaceBuffer>>) -> Self {
        buffer.lock().unwrap().placed += 1;
        Self(buffer)
    }

    /// The newest frame, when it is not `shown` already; and its serial.
    pub(crate) fn newest(&self, shown: Option<u64>) -> (u64, Option<NewestPixels>) {
        let buf = self.0.lock().unwrap();
        let newest = (shown != Some(buf.serial)).then(|| NewestPixels {
            pixels: buf.pixels.clone(),
            size: (buf.width, buf.height),
            serial: buf.serial,
        });
        (buf.serial, newest)
    }
}

impl Drop for PlacedPixels {
    fn drop(&mut self) {
        let spare = {
            let mut buf = self.0.lock().unwrap();
            buf.placed -= 1;
            if buf.placed == 0 {
                buf.spare.take()
            } else {
                None
            }
        };
        drop(spare);
    }
}

/// The CPU buffer of surface `id`, whatever it is shown by.
pub(crate) fn buffer_of(id: usize) -> Option<Arc<Mutex<SurfaceBuffer>>> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        Some(reg.iter().find(|s| s.id == id)?.buffer.clone())
    })
}

/// Whether surface `id` shows its GPU render callback's frames, whatever its
/// buffer has.
pub(crate) fn drawn_by_callback(id: usize) -> bool {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let surface = reg.iter().find(|s| s.id == id);
        surface.is_some_and(|s| !matches!(surface_route(s, true), SurfaceRoute::Pixels))
    })
}

/// The CPU buffer of surface `id`, when its frames are what shows it. `None` for a
/// surface shown by its texture, or its GPU render callback's, whatever its
/// buffer has.
pub(crate) fn pixel_buffer_of(id: usize) -> Option<Arc<Mutex<SurfaceBuffer>>> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let surface = reg.iter().find(|s| s.id == id)?;
        let by_pixels = matches!(surface_route(surface, true), SurfaceRoute::Pixels)
            && !surface.texture_slot.has_texture();
        by_pixels.then(|| surface.buffer.clone())
    })
}
