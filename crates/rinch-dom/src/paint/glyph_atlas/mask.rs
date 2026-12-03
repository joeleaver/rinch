use peniko::{Blob, ImageAlphaType, ImageData, ImageFormat};

use super::super::text_rasterization::{LcdFilter, SubpixelOrder};

#[cfg(doc)]
use super::RunSpec;

/// How a run's glyphs are rasterised for subpixel (LCD) text (#2286 stage 3):
/// the panel's subpixel order and the filter across subpixels. Part of the
/// run's key: a subpixel mask and a grey one are different masks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LcdMode {
    /// The panel's subpixel order. [`SubpixelOrder::None`] is not a mode: a
    /// run with no order is grey ([`RunSpec::lcd`] `None`).
    pub order: SubpixelOrder,
    /// The filter across subpixels.
    pub filter: LcdFilter,
}

/// What a mask holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskKind {
    /// One coverage byte a pixel, painted in the text colour.
    Coverage,
    /// Three coverage bytes a pixel, red, green and blue: each the coverage
    /// of that channel's subpixel (the panel's order already applied), for
    /// subpixel (LCD) text. Composited per channel over an opaque
    /// destination, and as grey coverage, the three's mean, over any other
    /// ([`GlyphMask::grey`]).
    Subpixel,
    /// RGBA (a COLR glyph or a colour bitmap strike), drawn as it is; the
    /// text colour's alpha still applies. `premultiplied`: a scaled bitmap
    /// strike, premultiplied before it was scaled (#804); otherwise straight.
    Color {
        /// The data is premultiplied already.
        premultiplied: bool,
    },
}

/// One rasterised glyph.
pub struct GlyphMask {
    /// Left edge of the image relative to the glyph's whole-pixel origin.
    pub left: i32,
    /// Top edge above the baseline (swash's placement: positive is up).
    pub top: i32,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// What `data` holds.
    pub kind: MaskKind,
    /// The pixels: `width * height` bytes for [`MaskKind::Coverage`], three
    /// times that (red, green, blue) for [`MaskKind::Subpixel`], four times
    /// that for a colour glyph.
    pub data: Vec<u8>,
    /// The GPU's copy of a coverage mask: RGBA, the coverage in every channel
    /// (so premultiplied), made the first time a Vello scene draws the mask.
    /// For a subpixel mask, the three channels' coverage in red, green and
    /// blue, and their mean in alpha (the fork's mask mode 2).
    pub(super) gpu: Option<ImageData>,
}

/// The grey coverage of a subpixel mask's pixel: the mean of its three
/// channels, rounded. What it paints over a destination that is not opaque.
#[inline]
pub fn grey_of(rgb: [u8; 3]) -> u8 {
    ((rgb[0] as u16 + rgb[1] as u16 + rgb[2] as u16 + 1) / 3) as u8
}

impl GlyphMask {
    /// The image a Vello scene draws this coverage mask through, if one has
    /// been made (the painter asks for it with `want_gpu`).
    pub fn gpu_image(&self) -> Option<&ImageData> {
        self.gpu.as_ref()
    }

    pub(super) fn bytes(&self) -> usize {
        self.data.len() + self.gpu.as_ref().map_or(0, |g| g.data.len())
    }

    /// The grey coverage of pixel `i` (`y * width + x`): the coverage of a
    /// coverage mask, the mean of a subpixel mask's channels; `0` for a
    /// colour glyph.
    pub fn grey(&self, i: usize) -> u8 {
        match self.kind {
            MaskKind::Coverage => self.data[i],
            MaskKind::Subpixel => {
                grey_of([self.data[i * 3], self.data[i * 3 + 1], self.data[i * 3 + 2]])
            }
            MaskKind::Color { .. } => 0,
        }
    }

    /// Make the GPU copy; returns its size in bytes.
    pub(super) fn make_gpu(&mut self) -> usize {
        let mut rgba = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        if self.kind == MaskKind::Subpixel {
            for px in self.data.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[px[0], px[1], px[2], grey_of(*px)]);
            }
        } else {
            for &c in &self.data {
                rgba.extend_from_slice(&[c, c, c, c]);
            }
        }
        let n = rgba.len();
        self.gpu = Some(ImageData {
            data: Blob::from(rgba),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
            width: self.width,
            height: self.height,
        });
        n
    }
}
