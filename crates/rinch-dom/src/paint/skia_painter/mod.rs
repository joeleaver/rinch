//! Software rendering backend using tiny-skia.
//!
//! Implements the [`Painter`] trait for CPU-based rasterization.
//!
//! [`TinySkiaPainter`] and its [`Painter`] impl live here; the work is
//! split by responsibility into the submodules: `convert` (peniko/kurbo
//! to tiny-skia), `device_rect` (where pixels may have been written),
//! `clip` and `layers` (the clip and layer stacks), `mask_pool` (clip masks
//! sized to their clips, and their pool), `mask_view` (reading a mask in
//! device coordinates), `draw` (paths and glyph runs), `image` (images and
//! raster blits), `glyph_blit` (glyph placement and blitters) and `stats`
//! (counters and buffer pools).

use peniko::kurbo::{Affine, Stroke as KurboStroke};
use peniko::{Brush, Fill, FontData};

use tiny_skia::{Pixmap, PixmapPaint, Transform};

use super::glyph_atlas::{SharedAtlas, thread_atlas};
use super::painter::{BlendMode, GlyphSynthesis, PaintGlyph, PaintImage, PaintShape, Painter};

use clip::ClipMask;
use device_rect::{DeviceRect, Touched};
use layers::{LayerState, LiftedMask};
use stats::PoolUse;

pub use stats::SkiaPainterStats;

mod clip;
mod convert;
mod device_rect;
mod draw;
mod exact_rect;
mod glyph_blit;
mod image;
mod layers;
mod mask_pool;
mod mask_view;
mod resize;
mod stats;
mod try_new;

#[cfg(test)]
mod bounded_mask_tests;
#[cfg(test)]
mod full_mask_shapes_tests;
#[cfg(test)]
mod full_mask_tests;
#[cfg(test)]
mod half_pixel_glyph_blit_helper_tests;
#[cfg(test)]
mod huge_clip_3757_tests;
#[cfg(test)]
mod premultiply_tests;
#[cfg(test)]
mod touched_and_lift_tests;
#[cfg(test)]
mod whole_pixel_blit_3316_tests;

// ── TinySkiaPainter ───────────────────────────────────────────────────────

/// Software rendering backend using tiny-skia.
///
/// Rasterizes directly to an RGBA pixel buffer. All drawing operations are
/// immediate — there is no command recording step.
pub struct TinySkiaPainter {
    pixmap: Pixmap,
    /// Current clip mask (intersection of all active clip layers).
    clip_mask: Option<ClipMask>,
    /// Stack of saved layer states.
    layer_stack: Vec<LayerState>,
    /// The open [`Painter::lift_clips`], innermost last (#549).
    lifted: Vec<LiftedMask>,
    /// The depth of `layer_stack` at each open `push_layer` /
    /// `push_isolated_layer` (not clips): subpixel (LCD) text is grey while
    /// any is open, as on the GPU, whatever the push saved (#2286 stage 3).
    layer_marks: Vec<usize>,
    /// See [`Self::set_subpixel_text`].
    subpixel_text: bool,
    /// The glyph masks text is drawn from: the thread's atlas, shared with
    /// every other painter on it (#2286), unless [`Self::set_glyph_atlas`]
    /// gave this painter its own.
    atlas: SharedAtlas,
    /// This painter's id in `atlas` (its frames protect what they drew).
    atlas_painter: u32,
    /// Scratch RGBA buffer a glyph is coloured into before it is drawn.
    glyph_scratch: Vec<u8>,
    /// Scratch for a run's atlas keys and glyph origins, reused across runs.
    glyph_keys: Vec<(u32, u8)>,
    glyph_origins: Vec<(f32, f32)>,
    /// Byte buffers for clip masks, ready for reuse (#3314): masks are the
    /// size of their clips, so the pool keeps buffers, bounded in bytes.
    mask_pool: Vec<Vec<u8>>,
    /// The capacity of every buffer in `mask_pool`, summed.
    mask_pool_bytes: usize,
    /// Fully transparent surface-sized pixmaps ready for reuse as layers.
    layer_pool: Vec<Pixmap>,
    /// While a layer is open: the device pixels drawn into it so far. `None`
    /// outside any layer, where nobody needs to know.
    touched: Option<Touched>,
    mask_use: PoolUse,
    layer_use: PoolUse,
    stats: SkiaPainterStats,
    /// Paint the way this painter did before its caches and pools existed.
    /// For the pixel-diff oracle only.
    reference_mode: bool,
    /// The whole-pixel rects of the last [`Self::push_damage_clip`]: inside
    /// each, the damage mask is 255. Read only while the mask in force is
    /// that clip's (`ClipMask::damage_only`).
    damage_rects: Vec<DeviceRect>,
}

impl Drop for TinySkiaPainter {
    fn drop(&mut self) {
        if let Ok(mut a) = self.atlas.try_borrow_mut() {
            a.forget_painter(self.atlas_painter);
        }
    }
}

impl TinySkiaPainter {
    /// Create a new painter with the given dimensions.
    ///
    /// Panics if width or height is 0.
    pub fn new(width: u32, height: u32) -> Self {
        let atlas = thread_atlas();
        let atlas_painter = atlas.borrow_mut().register_painter();
        Self {
            pixmap: Pixmap::new(width.max(1), height.max(1)).expect("invalid pixmap dimensions"),
            clip_mask: None,
            layer_stack: Vec::new(),
            lifted: Vec::new(),
            layer_marks: Vec::new(),
            subpixel_text: true,
            atlas_painter,
            atlas,
            glyph_scratch: Vec::new(),
            glyph_keys: Vec::new(),
            glyph_origins: Vec::new(),
            mask_pool: Vec::new(),
            mask_pool_bytes: 0,
            layer_pool: Vec::new(),
            touched: None,
            mask_use: PoolUse::default(),
            layer_use: PoolUse::default(),
            stats: SkiaPainterStats::default(),
            reference_mode: false,
            damage_rects: Vec::new(),
        }
    }

    /// Turn every cache and pool off and paint exactly as the painter did
    /// before they existed: every glyph rasterised on every draw, every clip
    /// and layer a fresh surface-sized buffer composited whole, every image
    /// premultiplied per draw.
    ///
    /// Exists so a test can paint the same document both ways in one process
    /// and demand identical pixels (`skia_painter_oracle_tests`). Not for
    /// application use; it only makes things slower.
    #[doc(hidden)]
    pub fn set_reference_mode(&mut self, on: bool) {
        self.reference_mode = on;
    }

    /// The counts since the last [`take_stats`](Self::take_stats).
    pub fn stats(&self) -> SkiaPainterStats {
        self.stats
    }

    /// The counts since the last call, zeroing them.
    pub fn take_stats(&mut self) -> SkiaPainterStats {
        std::mem::take(&mut self.stats)
    }

    /// How many bytes of glyph masks the atlas this painter draws from holds
    /// (accounted: shared with the thread's other painters by default).
    pub fn glyph_cache_bytes(&self) -> usize {
        self.atlas.borrow().bytes()
    }

    /// Drop every glyph mask of the atlas this painter draws from.
    pub fn clear_glyph_cache(&mut self) {
        self.atlas.borrow_mut().clear();
    }

    /// Whether this painter may draw subpixel (LCD) text where the thread's
    /// policy asks for it (the default), or, with `false`, draws grey text
    /// whatever the policy (#2286 stage 3): a scratch surface composited
    /// somewhere else (a blurred `text-shadow`).
    pub fn set_subpixel_text(&mut self, on: bool) {
        self.subpixel_text = on;
    }

    /// Draw text from `atlas` instead of the thread's (a test's own, or one
    /// with a smaller budget).
    pub fn set_glyph_atlas(&mut self, atlas: SharedAtlas) {
        self.atlas.borrow_mut().forget_painter(self.atlas_painter);
        self.atlas_painter = atlas.borrow_mut().register_painter();
        self.atlas = atlas;
    }

    /// The atlas this painter draws text from.
    pub fn glyph_atlas(&self) -> &SharedAtlas {
        &self.atlas
    }

    /// Close a frame: release pooled layer pixmaps beyond the largest number
    /// any of the last `POOL_TRIM_WINDOW` frames had open at once, and pooled
    /// mask buffers beyond the most mask bytes any of those frames had live
    /// at once, or larger than any one mask those frames needed (#3314). The shell calls this after each software paint; a
    /// painter nobody calls it on keeps what it pooled (bounded by `POOL_MAX`
    /// layers, and `POOL_MAX` surfaces' worth of mask bytes) until it is
    /// resized or dropped.
    pub fn end_frame(&mut self) {
        let keep_mask_bytes = self.mask_use.end_frame();
        let largest_mask = self.mask_use.recent_largest();
        let keep_layers = self.layer_use.end_frame();
        let trimmed = self.trim_mask_pool(keep_mask_bytes, largest_mask)
            + self.layer_pool.len().saturating_sub(keep_layers);
        self.layer_pool.truncate(keep_layers);
        self.stats.surface_trims += trimmed as u64;
    }

    /// How many (mask buffers, layer pixmaps) the pool holds right now. The
    /// mask buffers come in every size: [`Self::pooled_mask_bytes`] is what
    /// they hold.
    pub fn pooled_buffers(&self) -> (usize, usize) {
        (self.mask_pool.len(), self.layer_pool.len())
    }

    /// Get the raw RGBA pixel data (straight alpha, 4 bytes per pixel).
    ///
    /// Note: tiny-skia stores premultiplied alpha internally. This method
    /// returns the raw premultiplied data. For presentation to softbuffer,
    /// the caller may need to convert to the expected format.
    /// The surface's premultiplied RGBA8 pixels, taken: the painter is left
    /// with a 1x1 surface. A filter's raster (#2719) hands them on this way
    /// rather than copying them.
    pub fn take_pixels(mut self) -> Vec<u8> {
        std::mem::replace(&mut self.pixmap, Pixmap::new(1, 1).expect("a 1x1 pixmap")).take()
    }

    pub fn pixels(&self) -> &[u8] {
        self.pixmap.data()
    }

    /// Get mutable access to the raw premultiplied pixel data.
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        self.touch_all();
        self.pixmap.data_mut()
    }

    /// Width of the surface in pixels.
    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    /// Height of the surface in pixels.
    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    /// Clear a rectangular region to white.
    ///
    /// Used for dirty region caching: only the changed area is cleared
    /// before repainting, preserving unchanged pixels from the previous frame.
    pub fn clear_rect_white(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.clear_rect_rgba(x, y, w, h, 255, 255, 255, 255);
    }

    /// Clear a rectangular region to black.
    pub fn clear_rect_black(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.clear_rect_rgba(x, y, w, h, 0, 0, 0, 255);
    }

    /// Clear a rectangular region to a specific premultiplied RGBA color.
    ///
    /// Inlined into each caller, whose constant colour turns the loop into a
    /// `memset` (a partial repaint's white clear cost twice as much out of line).
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn clear_rect_rgba(&mut self, x: u32, y: u32, w: u32, h: u32, r: u8, g: u8, b: u8, a: u8) {
        self.touch_all();
        let pw = self.pixmap.width();
        let ph = self.pixmap.height();
        let x1 = (x + w).min(pw);
        let y1 = (y + h).min(ph);
        let x0 = x.min(x1);
        let y0 = y.min(y1);

        let data = self.pixmap.data_mut();
        for row in y0..y1 {
            let row_start = (row * pw + x0) as usize * 4;
            let row_end = (row * pw + x1) as usize * 4;
            let row_data = &mut data[row_start..row_end];
            for pixel in row_data.as_chunks_mut::<4>().0 {
                pixel[0] = r;
                pixel[1] = g;
                pixel[2] = b;
                pixel[3] = a;
            }
        }
    }

    /// Fill the entire surface with an opaque white background.
    pub fn fill_white(&mut self) {
        self.touch_all();
        self.pixmap.fill(tiny_skia::Color::WHITE);
    }

    /// Fill the entire surface with a fully transparent background.
    pub fn fill_transparent(&mut self) {
        self.touch_all();
        self.pixmap.fill(tiny_skia::Color::TRANSPARENT);
    }

    /// Clear a rectangular region to fully transparent.
    pub fn clear_rect_transparent(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.clear_rect_rgba(x, y, w, h, 0, 0, 0, 0);
    }

    /// Fill the entire surface with an opaque black background.
    ///
    /// Used as the base layer when composite surfaces are present,
    /// matching the GPU compositor's black clear color.
    pub fn fill_black(&mut self) {
        self.touch_all();
        self.pixmap.fill(tiny_skia::Color::BLACK);
    }
}

impl Painter for TinySkiaPainter {
    fn reset(&mut self) {
        self.pixmap.fill(tiny_skia::Color::TRANSPARENT);
        // Anything still open is dropped, not pooled: no longer live.
        self.clip_mask = None;
        self.layer_stack.clear();
        self.lifted.clear();
        self.layer_marks.clear();
        self.touched = None;
        self.mask_use.live = 0;
        self.layer_use.live = 0;
        self.stats.atlas.evictions += self
            .atlas
            .borrow_mut()
            .begin_painter_frame(self.atlas_painter);
    }

    fn fill(&mut self, fill: Fill, transform: Affine, brush: &Brush, shape: &PaintShape) {
        self.fill_impl(fill, transform, brush, shape);
    }

    fn erase(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        self.erase_impl(fill, transform, shape);
    }

    fn fill_repeating(
        &mut self,
        fill: Fill,
        transform: Affine,
        tile: &crate::paint::painter::RepeatTile<'_>,
        shape: &PaintShape,
    ) {
        self.fill_repeating_impl(fill, transform, tile, shape);
    }

    fn stroke(
        &mut self,
        stroke: &KurboStroke,
        transform: Affine,
        brush: &Brush,
        shape: &PaintShape,
    ) {
        self.stroke_impl(stroke, transform, brush, shape);
    }

    fn draw_glyphs(
        &mut self,
        font: &FontData,
        font_size: f32,
        transform: Affine,
        synthesis: GlyphSynthesis,
        brush: &Brush,
        hint: bool,
        normalized_coords: &[i16],
        glyphs: &[PaintGlyph],
    ) {
        self.draw_glyphs_impl(
            font,
            font_size,
            transform,
            synthesis,
            brush,
            hint,
            normalized_coords,
            glyphs,
        );
    }

    fn draw_image(&mut self, image: &PaintImage<'_>, transform: Affine) {
        self.draw_image_impl(image, transform);
    }

    fn draw_raster(&mut self, image: &super::painter::RasterImage, x: i32, y: i32, opacity: f32) {
        self.draw_raster_impl(image, x, y, opacity);
    }

    fn draw_alpha_mask(
        &mut self,
        mask: &[u8],
        width: u32,
        height: u32,
        color: peniko::color::AlphaColor<peniko::color::Srgb>,
        transform: Affine,
    ) {
        self.draw_alpha_mask_impl(mask, width, height, color, transform);
    }

    fn push_clip(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        self.push_clip_impl(fill, transform, shape);
    }

    fn push_layer(
        &mut self,
        blend: BlendMode,
        opacity: f32,
        transform: Affine,
        bounds: &PaintShape,
    ) {
        self.push_layer_impl(blend, opacity, transform, bounds);
    }

    fn push_isolated_layer(&mut self, opacity: f32, transform: Affine, bounds: &PaintShape) {
        self.push_isolated_layer_impl(opacity, transform, bounds);
    }

    fn lifts_clips(&self) -> bool {
        true
    }

    fn lift_clips(&mut self, n: usize) -> bool {
        self.lift_clips_impl(n)
    }

    fn restore_lifted_clips(&mut self) {
        self.restore_lifted_clips_impl();
    }

    fn pop_layer(&mut self) {
        self.pop_layer_impl();
    }

    fn append(&mut self, other: &Self) {
        self.touch_all();
        let src = other.pixmap.as_ref();
        let paint = PixmapPaint::default();
        self.pixmap
            .draw_pixmap(0, 0, src, &paint, Transform::identity(), None);
    }
}
