//! What the software painter counts ([`SkiaPainterStats`]) and how its
//! pools of surface-sized buffers are sized ([`PoolUse`]).

use crate::paint::glyph_atlas::AtlasStats;

/// What the software painter did, for the perf counters.
///
/// The painter has no document to count into, so it counts here and the
/// shell folds a frame's worth into the document's
/// [`PerfCounters`](crate::perf::PerfCounters) with
/// [`TinySkiaPainter::take_stats`](super::TinySkiaPainter::take_stats). See `docs/src/guide/performance.md`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkiaPainterStats {
    /// The glyph-mask atlas's hits, misses and evictions for this painter's
    /// draws (#2286; it uploads nothing here).
    pub atlas: AtlasStats,
    /// Clip masks pushed (`push_clip` calls).
    pub clip_masks: u64,
    /// Mask pixels those pushes worked over: the clip's bounds, filled and
    /// intersected. A surface-sized clip costs the surface; a small one its
    /// own area; one that fully covers the clip enclosing it, nothing; one lying
    /// wholly inside the enclosing clip's fully covered area, its fill alone
    /// (#907).
    pub clip_mask_px: u64,
    /// Opacity layers opened (`push_layer` calls that allocated a layer).
    pub layers: u64,
    /// Layer pixels composited back onto their parent.
    pub layer_px: u64,
    /// Surface-sized buffers (masks and layer pixmaps) newly allocated, as
    /// opposed to reused from the pool. Zero in a steady state.
    pub surface_allocs: u64,
    /// Images premultiplied at draw time. Zero for a cached `<img>` or
    /// `background-image` after its first software paint; a live frame
    /// source (`RenderSurface`, video, `GameViewport`) is premultiplied on
    /// every draw — unless it was submitted opaque, and then never.
    pub image_premultiplies: u64,
    /// Opaque images copied straight into the surface row by row, with no
    /// premultiply and no `draw_pixmap` (#361 — a software `GameViewport` or
    /// video frame): a draw with no rotation or skew, a positive scale, destination edges on whole pixels, and a clip that is fully on or fully off wherever the frame lands. Scaled
    /// draws count too; only scale 1 is a plain `memcpy` per row.
    pub opaque_image_copies: u64,
    /// Erases (`Painter::erase`, a `GameViewport` clearing its box, #1866)
    /// done as a plain `Source`-transparent rect fill: a square rect under no
    /// rotation or skew and no clip mask where it lands. The others blend a
    /// path `destination-out`.
    pub rect_erases: u64,
    /// Pooled surface-sized buffers released by
    /// [`TinySkiaPainter::end_frame`](super::TinySkiaPainter::end_frame) because no recent frame needed that
    /// many at once.
    pub surface_trims: u64,
}

impl SkiaPainterStats {
    /// Add these counts to the current frame of `perf`.
    pub fn add_to(&self, perf: &crate::perf::PerfCounters) {
        use crate::perf::Counter;
        self.atlas.add_to(perf);
        perf.add(Counter::ClipMasks, self.clip_masks);
        perf.add(Counter::ClipMaskPx, self.clip_mask_px);
        perf.add(Counter::PaintLayers, self.layers);
        perf.add(Counter::LayerPx, self.layer_px);
        perf.add(Counter::PaintSurfaceAllocs, self.surface_allocs);
        perf.add(Counter::ImagePremultiplies, self.image_premultiplies);
        perf.add(Counter::OpaqueImageCopies, self.opaque_image_copies);
        perf.add(Counter::RectErases, self.rect_erases);
        perf.add(Counter::PaintSurfaceTrims, self.surface_trims);
    }
}

/// Pooled surface-sized buffers kept per painter. A frame reaches this depth
/// only with that many clips or layers open at once.
pub(super) const POOL_MAX: usize = 8;

/// How many recent frames' peak buffer use the pool is sized to. A buffer
/// beyond the largest peak in this window is released at the end of a frame,
/// so an app that once nested deeply does not keep the extra surfaces for
/// the rest of the session, while one that alternates between two depths
/// does not reallocate every other frame.
pub(super) const POOL_TRIM_WINDOW: usize = 8;

/// Live and peak counts of one kind of pooled buffer, and the recent peaks
/// the pool is trimmed to.
#[derive(Default)]
pub(super) struct PoolUse {
    /// Buffers of this kind currently out of the pool (in the clip stack or
    /// the layer stack).
    pub(super) live: usize,
    /// The most `live` has been since the last `end_frame`.
    pub(super) peak: usize,
    /// The peaks of the last [`POOL_TRIM_WINDOW`] frames, newest last.
    pub(super) recent: std::collections::VecDeque<usize>,
}

impl PoolUse {
    pub(super) fn acquired(&mut self) {
        self.live += 1;
        self.peak = self.peak.max(self.live);
    }

    pub(super) fn released(&mut self) {
        self.live = self.live.saturating_sub(1);
    }

    /// Close a frame and answer how many buffers the pool should keep.
    pub(super) fn end_frame(&mut self) -> usize {
        if self.recent.len() == POOL_TRIM_WINDOW {
            self.recent.pop_front();
        }
        self.recent.push_back(self.peak);
        self.peak = self.live;
        self.recent.iter().copied().max().unwrap_or(0)
    }
}
