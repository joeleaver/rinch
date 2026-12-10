//! Image cache and loading pipeline for rinch-dom.
//!
//! Manages decoded images for `<img>` elements and `background-image` CSS.
//! Images are loaded asynchronously on background threads and decoded into
//! RGBA8 pixel data suitable for Vello rendering.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use rinch_core::image::{ImageLoadResult, ImageLoader};

mod cache;
mod decode;
mod draw_size;
mod loads;
mod release_now;
mod reloads;
mod retention;
mod shared_store;
#[cfg(test)]
mod tests;

pub use cache::*;
pub use decode::*;
pub(crate) use draw_size::Fit;
pub use loads::*;
pub use release_now::release_unused_images;
pub(crate) use release_now::request_release;
pub use reloads::*;
pub use retention::*;
pub use shared_store::*;

/// A decoded image ready to paint.
///
/// A raster image (PNG, JPEG, GIF, WebP) is its pixels. An SVG file (#2111)
/// is a [`VectorImage`](crate::svg_image::VectorImage) ([`Self::vector`]),
/// rasterised at each size it is drawn at; its `data` is empty and `width` x
/// `height` is its [`concrete`](crate::svg_image::VectorImage::concrete) size
/// rounded, so code that reads the pixels directly draws nothing.
pub struct DecodedImage {
    /// Raw RGBA8 pixel data, straight (not premultiplied) alpha. Empty for
    /// an SVG file. Shared: pixels an app handed over decoded
    /// ([`ImageLoadResult::Decoded`]) are its own buffer, not a copy.
    pub data: ImagePixels,
    /// Width of the pixels held. Less than the file's own width
    /// ([`Self::file_size`]) when they are a mipmap level of it
    /// ([`Self::level`], #3234).
    pub width: u32,
    /// Height of the pixels held, as `width`.
    pub height: u32,
    /// The file's own (oriented) pixel size, which lays the picture out: the
    /// same as `width` x `height` unless the pixels are a reduced level.
    file_size: (u32, u32),
    /// The mipmap level of the file these pixels are (`0`: the file's own
    /// pixels), each side `file_size / 2^level` rounded up
    /// ([`crate::image_minify::level_size`]).
    level: u32,
    /// Whether rinch decoded these pixels from an encoded file it can be
    /// given again (by the loader, or from a `data:` URL), so the document
    /// may keep a reduced level of them in their place and decode the file
    /// again when it is drawn larger (#3234). Pixels an app handed over
    /// decoded are its own, and are never reduced.
    reducible: bool,
    /// The parsed SVG file, for an SVG source.
    vector: Option<Arc<crate::svg_image::VectorImage>>,
    /// The same pixels premultiplied, made on the first software paint and
    /// kept (the software painter needs premultiplied pixels, and making them
    /// is a pass over the whole image). `None` inside means every pixel is
    /// opaque, so the premultiplied pixels *are* `data` and no copy is kept.
    /// Never filled on the GPU path, which takes straight alpha.
    premultiplied: std::sync::OnceLock<Option<Vec<u8>>>,
    /// The pixels as the one `peniko::Blob` every GPU paint of this image
    /// hands Vello, made on the first. Vello keys its image atlas on the
    /// blob's id: a blob made per paint was a new image every repaint, which
    /// Vello 0.9+ keeps resident beside the earlier copies, and which was
    /// uploaded again every frame (#1955). Never filled on the software path.
    blob: std::sync::OnceLock<peniko::Blob<u8>>,
    /// Process-unique, never reused: what a cache of pixels derived from this
    /// image keys on (a data pointer can be reused by the next image).
    id: u64,
}

/// A [`DecodedImage`]'s pixels: one shared buffer, read as `&[u8]`
/// (`Deref`). Made from a `Vec<u8>` (rinch's own decodes, no copy) or from an
/// `Arc<[u8]>` an app handed over (no copy either), and given to Vello as the
/// same buffer ([`DecodedImage::blob`]).
#[derive(Clone)]
pub struct ImagePixels(Arc<dyn AsRef<[u8]> + Send + Sync>);

impl std::ops::Deref for ImagePixels {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        (*self.0).as_ref()
    }
}

impl AsRef<[u8]> for ImagePixels {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl std::fmt::Debug for ImagePixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImagePixels({} bytes)", self.len())
    }
}

impl PartialEq for ImagePixels {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for ImagePixels {}

impl From<Vec<u8>> for ImagePixels {
    fn from(data: Vec<u8>) -> Self {
        Self(Arc::new(data))
    }
}

impl From<Arc<[u8]>> for ImagePixels {
    fn from(data: Arc<[u8]>) -> Self {
        Self(Arc::new(data))
    }
}

impl DecodedImage {
    /// A decoded image over straight-alpha RGBA8 `data`.
    pub fn new(data: Vec<u8>, width: u32, height: u32) -> Self {
        Self::from_pixels(data.into(), width, height)
    }

    /// A decoded image over straight-alpha RGBA8 pixels an app shares
    /// ([`ImageLoadResult::Decoded`]): the same buffer, not a copy.
    pub fn new_shared(data: Arc<[u8]>, width: u32, height: u32) -> Self {
        Self::from_pixels(data.into(), width, height)
    }

    /// Pixels rinch decoded from an encoded file (#3234): reducible, see
    /// [`Self::reducible`].
    pub(crate) fn from_file(data: Vec<u8>, width: u32, height: u32) -> Self {
        let mut image = Self::new(data, width, height);
        image.reducible = true;
        image
    }

    /// `pixels`, a `width` x `height` mipmap level `steps` below `source`'s
    /// own pixels (`crate::image_minify`): the same file, at
    /// `source.level() + steps`. Such a copy can stand for the picture in a
    /// cache entry in place of `source` (#3234).
    pub(crate) fn reduced_from(
        source: &DecodedImage,
        pixels: Vec<u8>,
        width: u32,
        height: u32,
        steps: u32,
    ) -> Self {
        let mut image = Self::new(pixels, width, height);
        image.file_size = source.file_size;
        image.level = source.level + steps;
        image.reducible = source.reducible;
        image
    }

    fn from_pixels(data: ImagePixels, width: u32, height: u32) -> Self {
        Self {
            data,
            width,
            height,
            file_size: (width, height),
            level: 0,
            reducible: false,
            vector: None,
            premultiplied: std::sync::OnceLock::new(),
            blob: std::sync::OnceLock::new(),
            id: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
        }
    }

    /// A decoded SVG file (#2111): no pixels of its own, rasterised per draw.
    pub fn from_vector(vector: crate::svg_image::VectorImage) -> Self {
        let (w, h) = vector.concrete();
        let mut image = Self::new(Vec::new(), w.round() as u32, h.round() as u32);
        image.vector = Some(Arc::new(vector));
        image
    }

    /// The SVG file this image is, if it is one.
    pub fn vector(&self) -> Option<&crate::svg_image::VectorImage> {
        self.vector.as_deref()
    }

    /// The image's natural width, height and ratio, which lay an `<img>` out
    /// and size an `auto` background. A raster image's pixel size; an SVG
    /// file's root `width`/`height`/`viewBox`, any of which may be absent.
    pub fn natural(&self) -> crate::svg_image::NaturalSize {
        match &self.vector {
            Some(v) => v.natural(),
            None => crate::svg_image::NaturalSize::of_pixels(self.file_size.0, self.file_size.1),
        }
    }

    /// The file's own pixel size (oriented), whatever level is held: what a
    /// raster picture is laid out and placed by. `width` x `height` for an
    /// SVG file and for pixels an app handed over.
    pub fn file_size(&self) -> (u32, u32) {
        self.file_size
    }

    /// The mipmap level of the file the pixels are: `0` for the file's own
    /// pixels, `n` for pixels each side `2^n` times smaller, rounded up
    /// (#3234).
    pub fn level(&self) -> u32 {
        self.level
    }

    /// Whether the document may hold a reduced level of this picture in its
    /// place, decoding the file again when it is drawn larger (#3234).
    pub fn reducible(&self) -> bool {
        self.reducible && self.vector.is_none()
    }

    /// This image's process-unique identity.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The pixels as one shared `peniko::Blob` (straight alpha), the same
    /// blob, and so the same Vello image, on every call.
    pub fn blob(&self) -> peniko::Blob<u8> {
        self.blob
            .get_or_init(|| peniko::Blob::new(self.data.0.clone()))
            .clone()
    }

    /// The pixels premultiplied, as the software painter draws them. Computed
    /// once per image and cached; `data` itself when every pixel is opaque.
    pub fn premultiplied(&self) -> &[u8] {
        let cached = self.premultiplied.get_or_init(|| {
            if self.data.chunks(4).all(|px| px.get(3) == Some(&255)) {
                None
            } else {
                Some(premultiply_rgba(&self.data))
            }
        });
        cached.as_deref().unwrap_or(&self.data)
    }
}

/// The inverse of [`premultiply_rgba`], for a painter that takes straight
/// alpha (the default [`Painter::fill_repeating`](crate::paint::painter::Painter::fill_repeating)).
pub fn unpremultiply_rgba(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(4) {
        let a = chunk[3];
        if a == 255 || a == 0 {
            out.extend_from_slice(if a == 0 { &[0, 0, 0, 0] } else { chunk });
        } else {
            let f = 255.0 / a as f32;
            for &c in &chunk[..3] {
                out.push((c as f32 * f + 0.5).min(255.0) as u8);
            }
            out.push(a);
        }
    }
    out
}

/// Straight-alpha RGBA8 to premultiplied, rounding to nearest: the
/// arithmetic the software painter's `draw_image` has always used, so a
/// cached copy draws exactly the pixels a per-draw premultiply would.
pub fn premultiply_rgba(data: &[u8]) -> Vec<u8> {
    let mut premul = Vec::with_capacity(data.len());
    for chunk in data.chunks(4) {
        let r = chunk[0];
        let g = chunk[1];
        let b = chunk[2];
        let a = chunk[3];
        if a == 255 {
            premul.extend_from_slice(&[r, g, b, a]);
        } else if a == 0 {
            premul.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let af = a as f32 / 255.0;
            premul.push((r as f32 * af + 0.5) as u8);
            premul.push((g as f32 * af + 0.5) as u8);
            premul.push((b as f32 * af + 0.5) as u8);
            premul.push(a);
        }
    }
    premul
}
