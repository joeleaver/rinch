//! Reading and writing a clip mask in device coordinates (#3314).
//!
//! A clip mask is no longer the size of the surface: it covers only the
//! rect where it can be non-zero, and its byte `(0, 0)` lies at its
//! [origin](tiny_skia::Mask::origin). tiny-skia's own draws read coverage `0`
//! outside a mask's rect; the painter's hand-written loops (the opaque image
//! copy, the subpixel glyph blit, the whole-pixel alpha mask, the debug
//! coverage check) read it through [`MaskView`], which does the same, so the
//! origin arithmetic lives here and nowhere else.
//!
//! A clip that is a whole-pixel rect is a *full* mask (#3660,
//! `Mask::new_full_at` on the tiny-skia fork): coverage 255 everywhere in its
//! rect, with no bytes held. [`MaskView`] reads it as 255 inside, 0 outside.

use tiny_skia::Mask;

use super::device_rect::DeviceRect;

/// The rect a mask covers, in device pixels, clamped at `0` (a mask never
/// starts left of or above the surface: the painter makes them inside it).
pub(super) fn mask_rect(mask: &Mask) -> DeviceRect {
    let (ox, oy) = mask.origin();
    let (x0, y0) = (ox.max(0) as u32, oy.max(0) as u32);
    DeviceRect {
        x0,
        y0,
        x1: (ox as i64 + mask.width() as i64).max(0) as u32,
        y1: (oy as i64 + mask.height() as i64).max(0) as u32,
    }
}

/// A mask read in device coordinates: coverage `0` outside its rect.
#[derive(Clone, Copy)]
pub(super) struct MaskView<'a> {
    /// Empty when `full`.
    data: &'a [u8],
    /// A full mask: 255 everywhere inside, no bytes.
    full: bool,
    origin: (i64, i64),
    width: i64,
    height: i64,
}

impl<'a> MaskView<'a> {
    pub(super) fn new(mask: &'a Mask) -> Self {
        let (ox, oy) = mask.origin();
        Self {
            data: mask.data(),
            full: mask.is_full(),
            origin: (ox as i64, oy as i64),
            width: mask.width() as i64,
            height: mask.height() as i64,
        }
    }

    /// The coverage at device pixel `(x, y)`.
    #[inline]
    pub(super) fn at(&self, x: i64, y: i64) -> u8 {
        let (lx, ly) = (x - self.origin.0, y - self.origin.1);
        if lx < 0 || ly < 0 || lx >= self.width || ly >= self.height {
            return 0;
        }
        if self.full {
            return 255;
        }
        self.data[(ly * self.width + lx) as usize]
    }

    /// The coverage of device row `y` over columns `x0..x1`, `0` outside the
    /// mask: the mask's own bytes where they exist, zeros around them.
    pub(super) fn row(&self, y: u32, x0: u32, x1: u32) -> impl Iterator<Item = u8> + 'a {
        let (x0, x1) = (x0 as i64, (x1 as i64).max(x0 as i64));
        let ly = y as i64 - self.origin.1;
        // The part of x0..x1 the mask holds, in device columns.
        let (a, b) = if ly < 0 || ly >= self.height {
            (x1, x1)
        } else {
            let a = x0.max(self.origin.0).min(x1);
            let b = x1.min(self.origin.0 + self.width).max(a);
            (a, b)
        };
        let inside = if a >= b {
            Inside::Bytes([].iter())
        } else if self.full {
            Inside::Full(std::iter::repeat_n(255, (b - a) as usize))
        } else {
            let at = (ly * self.width + (a - self.origin.0)) as usize;
            Inside::Bytes(self.data[at..at + (b - a) as usize].iter())
        };
        let lead = (a - x0) as usize;
        let trail = (x1 - b.max(a)) as usize;
        std::iter::repeat_n(0, lead)
            .chain(inside)
            .chain(std::iter::repeat_n(0, trail))
    }

    /// Device row `y`, columns `x0..x1`, as one slice of the mask's bytes,
    /// when the mask holds all of it (never for a full mask, which holds no
    /// bytes: read it with [`Self::row`]).
    pub(super) fn row_slice(&self, y: u32, x0: u32, x1: u32) -> Option<&'a [u8]> {
        if self.full {
            return None;
        }
        let ly = y as i64 - self.origin.1;
        let (lx0, lx1) = (x0 as i64 - self.origin.0, x1 as i64 - self.origin.0);
        if ly < 0 || ly >= self.height || lx0 < 0 || lx1 > self.width || lx0 > lx1 {
            return None;
        }
        let at = (ly * self.width) as usize;
        Some(&self.data[at + lx0 as usize..at + lx1 as usize])
    }
}

/// The part of a [`MaskView::row`] the mask holds: its bytes, or a full
/// mask's 255s.
enum Inside<'a> {
    Bytes(std::slice::Iter<'a, u8>),
    Full(std::iter::RepeatN<u8>),
}

impl Iterator for Inside<'_> {
    type Item = u8;

    #[inline]
    fn next(&mut self) -> Option<u8> {
        match self {
            Inside::Bytes(it) => it.next().copied(),
            Inside::Full(it) => it.next(),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Inside::Bytes(it) => it.size_hint(),
            Inside::Full(it) => it.size_hint(),
        }
    }
}

/// Device row `y`, columns `x0..x1`, of `mask` to write. The span must lie
/// inside the mask's rect (the painter writes only where it allocated).
pub(super) fn mask_row_mut(mask: &mut Mask, y: u32, x0: u32, x1: u32) -> &mut [u8] {
    let (ox, oy) = mask.origin();
    let w = mask.width() as usize;
    let ly = (y as i64 - oy as i64) as usize;
    let (lx0, lx1) = (
        (x0 as i64 - ox as i64) as usize,
        (x1 as i64 - ox as i64) as usize,
    );
    debug_assert!(lx0 <= lx1 && lx1 <= w && ly < mask.height() as usize);
    &mut mask.data_mut()[ly * w + lx0..ly * w + lx1]
}
