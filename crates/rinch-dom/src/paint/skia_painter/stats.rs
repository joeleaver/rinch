//! What the software painter counts ([`SkiaPainterStats`]) and how its
//! pools of masks and layer pixmaps are sized ([`PoolUse`]).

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
    /// Mask pixels those pushes worked over: each mask's own area (the clip's
    /// bounds within the enclosing mask's, #3314), filled and intersected. A
    /// surface-sized clip costs the surface; a small one, or any one under a
    /// small damage clip, its own area; one that fully covers the clip
    /// enclosing it, nothing; one lying wholly inside the enclosing clip's
    /// fully covered area, its fill alone (#907).
    pub clip_mask_px: u64,
    /// Opacity layers opened (`push_layer` calls that allocated a layer).
    pub layers: u64,
    /// Layer pixels composited back onto their parent.
    pub layer_px: u64,
    /// Buffers newly allocated, as opposed to reused from the pool: layer
    /// pixmaps (surface-sized), and clip-mask buffers allocated or grown
    /// because no pooled one held the mask (#3314). Zero in a steady state.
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
    /// Pooled buffers released by
    /// [`TinySkiaPainter::end_frame`](super::TinySkiaPainter::end_frame)
    /// because no recent frame needed that many layers, or that many mask
    /// bytes, at once.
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

/// Pooled layer pixmaps kept per painter. A frame reaches this depth only
/// with that many layers open at once. The mask pool's hard cap is this many
/// surfaces' worth of bytes ([`mask_pool_cap_bytes`]): the most it could hold
/// when every mask was surface-sized.
pub(super) const POOL_MAX: usize = 8;

/// The most bytes the mask pool ever keeps for a `width` x `height` surface:
/// [`POOL_MAX`] surface-sized masks, the pool's worst case before masks were
/// sized to their clips (#3314).
pub(super) fn mask_pool_cap_bytes(width: u32, height: u32) -> usize {
    POOL_MAX * width as usize * height as usize
}

/// How many recent frames' peak buffer use the pool is sized to. A buffer
/// beyond the largest peak in this window is released at the end of a frame,
/// so an app that once nested deeply does not keep the extra surfaces for
/// the rest of the session, while one that alternates between two depths
/// does not reallocate every other frame.
pub(super) const POOL_TRIM_WINDOW: usize = 8;

/// Live and peak use of one kind of pooled buffer, and the recent peaks the
/// pool is trimmed to. Layers count buffers (each is surface-sized); masks
/// count bytes (each is the size of its clip, #3314).
#[derive(Default)]
pub(super) struct PoolUse {
    /// Use currently out of the pool (in the clip stack or the layer stack).
    pub(super) live: usize,
    /// The most `live` has been since the last `end_frame`.
    pub(super) peak: usize,
    /// The peaks of the last [`POOL_TRIM_WINDOW`] frames, newest last.
    pub(super) recent: std::collections::VecDeque<usize>,
    /// The largest single acquisition since the last `end_frame`, as
    /// [`Self::needed`] notes it (masks: the buffer a mask needed, which may
    /// be less than the pooled buffer it got).
    pub(super) largest: usize,
    /// The largest acquisitions of the last [`POOL_TRIM_WINDOW`] frames.
    pub(super) recent_largest: std::collections::VecDeque<usize>,
}

impl PoolUse {
    pub(super) fn acquired(&mut self, amount: usize) {
        self.live += amount;
        self.peak = self.peak.max(self.live);
    }

    /// Note that one acquisition needed `amount` (masks only).
    pub(super) fn needed(&mut self, amount: usize) {
        self.largest = self.largest.max(amount);
    }

    /// The most any one acquisition needed in the last
    /// [`POOL_TRIM_WINDOW`] frames, as of the last `end_frame`.
    pub(super) fn recent_largest(&self) -> usize {
        self.recent_largest.iter().copied().max().unwrap_or(0)
    }

    pub(super) fn released(&mut self, amount: usize) {
        self.live = self.live.saturating_sub(amount);
    }

    /// Close a frame and answer how much the pool should keep: the largest
    /// peak of the last [`POOL_TRIM_WINDOW`] frames.
    pub(super) fn end_frame(&mut self) -> usize {
        if self.recent.len() == POOL_TRIM_WINDOW {
            self.recent.pop_front();
        }
        self.recent.push_back(self.peak);
        self.peak = self.live;
        if self.recent_largest.len() == POOL_TRIM_WINDOW {
            self.recent_largest.pop_front();
        }
        self.recent_largest.push_back(self.largest);
        self.largest = 0;
        self.recent.iter().copied().max().unwrap_or(0)
    }
}
