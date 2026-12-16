//! The clip-mask pool: masks sized to their clips, from pooled byte buffers
//! bounded by bytes (#3314).
//!
//! A mask covers only the device rect where it can be non-zero (tiny-skia's
//! fork reads coverage `0` outside it), so masks come in every size. The pool
//! therefore keeps byte buffers, not masks: [`TinySkiaPainter::acquire_mask`]
//! takes the smallest buffer that fits (or grows the largest, to a power of
//! two), zeroes the mask's area of it and wraps it as a mask at the rect's
//! origin; [`TinySkiaPainter::release_mask`] takes the buffer back. Use is
//! counted in buffer capacity, the bytes a mask really holds (a large pooled
//! buffer can serve a small mask). What the pool keeps is bounded in bytes:
//! by the most mask bytes any of the last
//! [`POOL_TRIM_WINDOW`](super::stats::POOL_TRIM_WINDOW) frames had live at
//! once ([`TinySkiaPainter::end_frame`]), and never more than
//! [`mask_pool_cap_bytes`].

use tiny_skia::{IntSize, Mask};

use super::TinySkiaPainter;
use super::clip::ClipMask;
use super::device_rect::DeviceRect;
use super::mask_view::mask_rect;
use super::stats::mask_pool_cap_bytes;

/// The smallest buffer a mask is given: a caret's or a glyph run's damage
/// mask is a few hundred bytes, and a separate allocation for each small
/// size would only churn.
const MIN_MASK_CAPACITY: usize = 4096;

impl TinySkiaPainter {
    /// An all-zero mask covering `rect` (device pixels, inside the surface),
    /// rasterising against the surface's size. An empty `rect` gives a 1x1
    /// mask at the origin — a mask cannot be empty — which the caller pairs
    /// with `EMPTY` bounds. In reference mode, a fresh surface-sized mask at
    /// the origin whatever `rect` says: the oracle paints the way the painter
    /// did before masks were sized to their clips.
    pub(super) fn acquire_mask(&mut self, rect: DeviceRect) -> Mask {
        let (sw, sh) = (self.pixmap.width(), self.pixmap.height());
        let rect = if self.reference_mode {
            DeviceRect::full(sw, sh)
        } else if rect.is_empty() {
            DeviceRect {
                x0: 0,
                y0: 0,
                x1: 1,
                y1: 1,
            }
        } else {
            rect
        };
        let (w, h) = (rect.x1 - rect.x0, rect.y1 - rect.y0);
        let n = w as usize * h as usize;
        let mut buf = self.take_mask_buffer(n);
        self.mask_use.acquired(buf.capacity());
        buf.resize(n, 0);
        self.wrap_mask(buf, rect)
    }

    /// A full mask over `rect` (device pixels, inside the surface, not
    /// empty): coverage 255 everywhere in it and none outside, holding no
    /// bytes (#3660). What a whole-pixel rect clip is; it takes nothing from
    /// the pool.
    pub(super) fn full_mask(&self, rect: DeviceRect) -> Mask {
        debug_assert!(!rect.is_empty() && !self.reference_mode);
        let mut mask = Mask::new_full_at(
            rect.x0 as i32,
            rect.y0 as i32,
            rect.x1 - rect.x0,
            rect.y1 - rect.y0,
        )
        .expect("a full mask's size");
        mask.set_pixmap_size(IntSize::from_wh(self.pixmap.width(), self.pixmap.height()));
        mask
    }

    /// Hand a mask back: its buffer goes to the pool, unless that would take
    /// the pool past its hard cap. A full mask has none.
    pub(super) fn release_mask(&mut self, m: ClipMask) {
        if m.mask.is_full() {
            return;
        }
        let buf = m.mask.take();
        self.mask_use.released(buf.capacity());
        if self.reference_mode {
            return;
        }
        let cap = mask_pool_cap_bytes(self.pixmap.width(), self.pixmap.height());
        if self.mask_pool_bytes + buf.capacity() > cap {
            return;
        }
        self.mask_pool_bytes += buf.capacity();
        self.mask_pool.push(buf);
    }

    /// A copy of `m`, at the same origin and size.
    pub(super) fn clone_mask(&mut self, m: &ClipMask) -> ClipMask {
        let mask = if m.mask.is_full() {
            // No bytes to copy.
            m.mask.clone()
        } else if self.reference_mode {
            self.stats.surface_allocs += 1;
            let mask = m.mask.clone();
            self.mask_use.acquired(mask.data().len());
            mask
        } else {
            let src = m.mask.data();
            let mut buf = self.take_mask_buffer(src.len());
            self.mask_use.acquired(buf.capacity());
            buf.extend_from_slice(src);
            self.wrap_mask(buf, mask_rect(&m.mask))
        };
        ClipMask {
            mask,
            bounds: m.bounds,
            full: m.full,
            damage_only: false,
        }
    }

    /// An empty buffer with room for `n` bytes: the pooled one that fits most
    /// closely, else the largest pooled one grown, else a new one. Growing or
    /// allocating counts as an allocation (`PaintSurfaceAllocs`), and either
    /// gives the buffer [`Self::mask_capacity`]`(n)`.
    fn take_mask_buffer(&mut self, n: usize) -> Vec<u8> {
        let want = self.mask_capacity(n);
        self.mask_use.needed(want);
        if !self.reference_mode {
            let fit = (self.mask_pool.iter().enumerate())
                .filter(|(_, b)| b.capacity() >= n)
                .min_by_key(|(_, b)| b.capacity())
                .map(|(i, _)| i);
            let pick = fit.or_else(|| {
                (self.mask_pool.iter().enumerate())
                    .max_by_key(|(_, b)| b.capacity())
                    .map(|(i, _)| i)
            });
            if let Some(i) = pick {
                let mut buf = self.mask_pool.swap_remove(i);
                self.mask_pool_bytes -= buf.capacity();
                buf.clear();
                if buf.capacity() < n {
                    self.stats.surface_allocs += 1;
                    buf.reserve_exact(want);
                }
                return buf;
            }
        }
        self.stats.surface_allocs += 1;
        Vec::with_capacity(want)
    }

    /// The capacity to give a buffer that must hold `n` bytes: the next power
    /// of two and at least [`MIN_MASK_CAPACITY`], never more than the
    /// surface. Masks change size from frame to
    /// frame (a damage rect, a scroller's visible part), and growing a buffer
    /// to exactly each new size reallocated on most frames whose mask was a
    /// little larger than the last: rounding up amortizes that the way `Vec`
    /// does, at most doubling a buffer, and the pool's byte bound counts the
    /// rounded capacity.
    pub(super) fn mask_capacity(&self, n: usize) -> usize {
        let surface = self.pixmap.width() as usize * self.pixmap.height() as usize;
        n.next_power_of_two()
            .max(MIN_MASK_CAPACITY)
            .min(surface)
            .max(n)
    }

    /// `buf` (exactly the rect's bytes) as a mask at `rect`'s origin that
    /// rasterises against the surface: without the surface's size, a path
    /// crossing its edge would be chopped elsewhere and anti-aliased
    /// differently from the surface-sized mask it stands for.
    fn wrap_mask(&self, buf: Vec<u8>, rect: DeviceRect) -> Mask {
        let size = IntSize::from_wh(rect.x1 - rect.x0, rect.y1 - rect.y0).expect("a mask's size");
        let mut mask = Mask::from_vec(buf, size).expect("a mask's buffer");
        mask.set_origin(rect.x0 as i32, rect.y0 as i32);
        mask.set_pixmap_size(IntSize::from_wh(self.pixmap.width(), self.pixmap.height()));
        mask
    }

    /// Trim the mask pool to `keep` bytes, never above its hard cap, and to
    /// buffers no larger than `largest`, the most any one mask needed in the
    /// window: of those, the largest that fit are kept, as a large buffer
    /// serves a small mask and not the other way round. Answers how many
    /// buffers went.
    ///
    /// Use is counted in buffer capacity, so a small clip that keeps taking
    /// a surface-sized buffer would keep the peak, and the pool, at a surface
    /// for good. The `largest` rule lets such a buffer go once no mask in the
    /// window needed it; the small clip then allocates a buffer of its own
    /// size, once, and keeps that.
    pub(super) fn trim_mask_pool(&mut self, keep: usize, largest: usize) -> usize {
        let keep = keep.min(mask_pool_cap_bytes(
            self.pixmap.width(),
            self.pixmap.height(),
        ));
        let oversized = self.mask_pool.iter().any(|b| b.capacity() > largest);
        if self.mask_pool_bytes <= keep && !oversized {
            return 0;
        }
        self.mask_pool
            .sort_unstable_by_key(|b| std::cmp::Reverse(b.capacity()));
        let before = self.mask_pool.len();
        let mut held = 0;
        self.mask_pool.retain(|b| {
            let fits = b.capacity() <= largest && held + b.capacity() <= keep;
            if fits {
                held += b.capacity();
            }
            fits
        });
        self.mask_pool_bytes = held;
        before - self.mask_pool.len()
    }

    /// How many bytes of mask buffers the pool holds right now (#3314).
    pub fn pooled_mask_bytes(&self) -> usize {
        self.mask_pool_bytes
    }
}
