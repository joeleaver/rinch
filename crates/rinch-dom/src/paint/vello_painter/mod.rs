//! [`Painter`] implementation backed by `vello::Scene` for GPU rendering.

#[cfg(feature = "glyph-atlas")]
use peniko::ImageData;
use peniko::kurbo::Affine;
use peniko::{Brush, FontData};
use vello::Scene;

use super::painter::{GlyphSynthesis, PaintGlyph, PaintShape};
// The docs below link `Painter`'s methods; the code calls none of them here.
#[cfg(doc)]
use super::painter::Painter;
use super::slicing::{Open, Slicing, SurfaceSlice};
use peniko::kurbo::Rect;

/// Paint `$body` (with `$s` the scene) where it belongs: on a frame with no
/// split surface, the body itself on the window's scene, its bounds never
/// worked out; else routed by its device bounds (`$bounds()`). A macro, not a
/// generic method: the no-surface path then builds no closure at all.
macro_rules! route {
    ($self:ident, $bounds:expr, |$s:ident| $body:expr) => {
        if !$self.routing {
            let $s = &mut $self.scene;
            $body;
        } else {
            $self.draw_routed(&$bounds, &|$s: &mut Scene| {
                $body;
            })
        }
    };
}

#[macro_use]
mod dispatch;
mod erase;
mod flatten;
mod glyphs;
mod painter_impl;

pub(crate) use dispatch::{fill_into, push_clip_into, push_layer_into, shape_bounds};
use flatten::fine;
use glyphs::encode_glyphs;

/// GPU rendering backend that wraps a [`vello::Scene`].
///
/// Drawing commands are accumulated in the scene and later submitted
/// to the Vello rendering pipeline for GPU execution.
pub struct VelloPainter {
    scene: Scene,
    /// Open on a frame the runtime paints for the split-layer path (#1865).
    slicing: Option<Slicing>,
    /// See [`Self::node_starts`].
    node_starts: std::collections::HashMap<crate::node::RawNodeId, usize>,
    /// See [`Self::refused_splits`].
    refused: Vec<super::painter::RefusedSplit>,
    /// See [`Self::blocked_splits`].
    blocked: Vec<super::slicing::BlockedSplit>,
    /// See [`Self::begin_probe`].
    probe: super::slicing::SplitProbe,
    /// This scene holds a layer that blends with its backdrop (grayscale's
    /// saturation): appended over a split surface, it taints it (D5a).
    reads_backdrop: bool,
    /// [`Painter::set_coarse_curves`]: fills leave their curves to Vello.
    coarse_curves: bool,
    /// A surface was split this frame, so draws are routed by their bounds.
    /// A plain field, so a draw on a frame with none tests one bool and is
    /// otherwise the draw itself (#1899 review: the routing generic cost
    /// 8.1k instructions a text page with no surface).
    routing: bool,
    /// The clips and layers open, each with whether its pop reaches the scene
    /// and the region drawing is confined to with it open: see
    /// [`Painter::push_clip`] here.
    open: Vec<OpenLayer>,
    /// The scenes beneath the open clips, outermost first, on a paint that may
    /// erase: see [`erase`]. Empty on any other.
    beneath: Vec<erase::Beneath>,
    /// The render target tiles are counted inside: see [`Self::set_tile_target`].
    tile_target: Rect,
    /// How many of `open` are layers, not clips: subpixel (LCD) text is drawn
    /// only while none is (#2286 stage 3).
    layers_open: u32,
    /// See [`Self::set_subpixel_text`].
    subpixel_text: bool,
    /// See [`Self::clip_tiles`].
    clip_tiles: u64,
    /// The glyph masks text is drawn from (#2286): the thread's atlas, shared
    /// with every painter on it, unless [`Self::set_glyph_atlas`] gave this
    /// painter its own.
    #[cfg(feature = "glyph-atlas")]
    atlas: super::glyph_atlas::SharedAtlas,
    /// This painter's id in `atlas` (its frames protect what they drew).
    #[cfg(feature = "glyph-atlas")]
    atlas_painter: u32,
    /// See [`Self::take_glyph_stats`].
    glyph_stats: GlyphStats,
    /// See [`Self::set_glyph_atlas_enabled`].
    #[cfg(feature = "glyph-atlas")]
    atlas_enabled: bool,
    /// Runs changing size frame after frame, drawn as outlines meanwhile.
    #[cfg(feature = "glyph-atlas")]
    churn: super::glyph_atlas::SizeChurn,
    /// Scratch reused across glyph runs.
    #[cfg(feature = "glyph-atlas")]
    glyph_scratch: GlyphScratch,
}

/// What the Vello painter's glyph draws did, since the last
/// [`VelloPainter::take_glyph_stats`] (the `glyph_atlas_*` and
/// `glyph_outline_fallbacks` counters).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlyphStats {
    /// The atlas's hits, misses, uploads and evictions.
    #[cfg(feature = "glyph-atlas")]
    pub atlas: super::glyph_atlas::AtlasStats,
    /// Glyphs drawn as outlines: every glyph without the `glyph-atlas`
    /// feature; with it, the ones the atlas does not draw.
    pub outline_fallbacks: u64,
}

impl GlyphStats {
    /// Add these counts to the current frame of `perf`.
    pub fn add_to(&self, perf: &crate::perf::PerfCounters) {
        #[cfg(feature = "glyph-atlas")]
        self.atlas.add_to(perf);
        perf.add(
            crate::perf::Counter::GlyphOutlineFallbacks,
            self.outline_fallbacks,
        );
    }
}

/// One glyph the atlas draws: its mask's image, at a whole device pixel.
#[cfg(feature = "glyph-atlas")]
struct MaskDraw {
    image: ImageData,
    x: f64,
    y: f64,
    /// A subpixel mask (the fork's mask mode 2).
    lcd: bool,
}

#[cfg(feature = "glyph-atlas")]
#[derive(Default)]
struct GlyphScratch {
    keys: Vec<(u32, u8)>,
    places: Vec<super::glyph_atlas::Placement>,
    draws: Vec<MaskDraw>,
    outlines: Vec<PaintGlyph>,
}

/// One clip or layer [`VelloPainter`] has open.
#[derive(Clone, Copy)]
struct OpenLayer {
    /// Its pop has something to pop; `false` for a clip elided as cutting nothing.
    pushed: bool,
    /// Device bounds drawing is confined to while this is open.
    region: Rect,
    /// A layer (opacity, blend, isolation), not a clip: subpixel text is
    /// grey inside it (#2286 stage 3).
    layer: bool,
    /// `region` is exactly what the open clips leave, not just its bounds:
    /// every one of them is an axis-aligned rect. Only then is a clip judged
    /// against it: a rounded clip leaves less than its bounds.
    exact: bool,
}

/// No confinement: before any clip is open.
const EVERYWHERE: Rect = Rect::new(
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
    f64::INFINITY,
    f64::INFINITY,
);

/// Vello's tile edge (`TILE_WIDTH`, `TILE_HEIGHT` in its shaders), in device
/// pixels.
const VELLO_TILE_PX: f64 = 16.0;

/// The tiles a clip or layer with device bounds `bounds` costs in a render to
/// `target`: the 16px tiles its bounds cover once clipped to the target, as
/// `tile_alloc.wgsl` rounds them (down at the near edges, up at the far ones).
/// An empty box, in or clipped by the target, costs none.
///
/// An estimate of what a clip or layer costs, not Vello's `bump.tile`: see
/// [`VelloPainter::clip_tiles`].
pub(crate) fn tile_cost(bounds: Rect, target: Rect) -> u64 {
    let b = bounds.intersect(target);
    if b.width() <= 0.0 || b.height() <= 0.0 {
        return 0;
    }
    let span = |near: f64, far: f64| {
        ((far / VELLO_TILE_PX).ceil() - (near / VELLO_TILE_PX).floor()) as u64
    };
    span(b.x0, b.x1).saturating_mul(span(b.y0, b.y1))
}

/// Whether clipping to `shape` under `transform` can remove nothing from
/// `region` (device bounds drawing is already confined to): an axis-aligned
/// rect, or rounded rect, that holds all of it. Conservative: `false` for any
/// other shape or transform.
fn clip_holds(transform: Affine, shape: &PaintShape, region: Rect) -> bool {
    let [sx, b, c, sy, _, _] = transform.as_coeffs();
    if b != 0.0 || c != 0.0 || !region.is_finite() {
        return false;
    }
    let holds = |outer: Rect, inner: Rect| {
        outer.x0 <= inner.x0 && outer.y0 <= inner.y0 && outer.x1 >= inner.x1 && outer.y1 >= inner.y1
    };
    match shape {
        PaintShape::Rect(r) => holds(transform.transform_rect_bbox(*r), region),
        PaintShape::RoundedRect(rr) => {
            // A point of the rect lies outside the rounded shape only inside a
            // corner square of the radius' size: a region clear of the corners
            // in either axis is inside.
            let outer = transform.transform_rect_bbox(rr.rect());
            let radii = rr.radii();
            let r = radii
                .top_left
                .max(radii.top_right)
                .max(radii.bottom_left)
                .max(radii.bottom_right)
                * sx.abs().max(sy.abs());
            holds(outer, region)
                && (holds(outer.inset((-r, 0.0)), region) || holds(outer.inset((0.0, -r)), region))
        }
        _ => false,
    }
}

impl VelloPainter {
    /// Create a new `VelloPainter` with an empty scene.
    pub fn new() -> Self {
        #[cfg(feature = "glyph-atlas")]
        let atlas = super::glyph_atlas::thread_atlas();
        #[cfg(feature = "glyph-atlas")]
        let atlas_painter = atlas.borrow_mut().register_painter();
        Self {
            scene: Scene::new(),
            slicing: None,
            node_starts: Default::default(),
            refused: Vec::new(),
            blocked: Vec::new(),
            probe: Default::default(),
            reads_backdrop: false,
            coarse_curves: false,
            routing: false,
            open: Vec::new(),
            beneath: Vec::new(),
            tile_target: EVERYWHERE,
            layers_open: 0,
            subpixel_text: true,
            clip_tiles: 0,
            #[cfg(feature = "glyph-atlas")]
            atlas_painter,
            #[cfg(feature = "glyph-atlas")]
            atlas,
            glyph_stats: GlyphStats::default(),
            #[cfg(feature = "glyph-atlas")]
            atlas_enabled: true,
            #[cfg(feature = "glyph-atlas")]
            churn: Default::default(),
            #[cfg(feature = "glyph-atlas")]
            glyph_scratch: GlyphScratch::default(),
        }
    }

    /// What this painter's glyph draws did since the last call, zeroing it:
    /// the atlas's hits, misses, uploads and evictions, and the glyphs drawn
    /// as outlines. The shell adds the window painter's to each GPU frame.
    pub fn take_glyph_stats(&mut self) -> GlyphStats {
        std::mem::take(&mut self.glyph_stats)
    }

    /// Draw text from `atlas` instead of the thread's.
    #[cfg(feature = "glyph-atlas")]
    pub fn set_glyph_atlas(&mut self, atlas: super::glyph_atlas::SharedAtlas) {
        self.atlas.borrow_mut().forget_painter(self.atlas_painter);
        self.atlas_painter = atlas.borrow_mut().register_painter();
        self.atlas = atlas;
    }

    /// The atlas this painter draws text from.
    #[cfg(feature = "glyph-atlas")]
    pub fn glyph_atlas(&self) -> &super::glyph_atlas::SharedAtlas {
        &self.atlas
    }

    /// Whether this painter may draw subpixel (LCD) text where the thread's
    /// policy asks for it (the default), or, with `false`, draws grey text
    /// whatever the policy (#2286 stage 3). For a scene drawn somewhere its
    /// pixel grid is not known, such as a snapshot composited under a
    /// transform.
    pub fn set_subpixel_text(&mut self, on: bool) {
        self.subpixel_text = on;
    }

    /// Whether a glyph run drawn now may be subpixel text: the painter allows
    /// it and no layer is open. Inside an opacity, blend or isolated layer
    /// the destination is the layer's own pixels, which are not opaque and
    /// are composited later, so text there is grey, as Skia and Chrome draw
    /// it. Clips do not stop it: the fork's per-channel composite reads the
    /// pixel under the clip (`fine.wgsl`'s `lcd_composite`).
    pub fn subpixel_text_allowed(&self) -> bool {
        self.subpixel_text && self.layers_open == 0
    }

    /// Draw text from the glyph-mask atlas (the default) or, with `false`,
    /// every glyph as Vello's outlines, as before #2286: for text whose size
    /// animates every frame (each size is a new set of masks), or to compare.
    #[cfg(feature = "glyph-atlas")]
    pub fn set_glyph_atlas_enabled(&mut self, on: bool) {
        self.atlas_enabled = on;
    }

    /// The render target this frame's scene will be drawn to, in device
    /// pixels: [`Self::clip_tiles`] counts inside it. Call after
    /// [`Painter::reset`], which forgets it, and after
    /// [`Self::begin_slicing`], before painting. With none, nothing is cut:
    /// a snapshot, which is drawn into someone else's frame later.
    pub fn set_tile_target(&mut self, target: Rect) {
        self.tile_target = target;
        if let Some(slicing) = &mut self.slicing {
            slicing.tile_target = target;
        }
    }

    /// An estimate of the tiles the clips and layers encoded for this frame
    /// ask Vello for: `tile_cost` of each one's device bounding box, summed.
    /// Vello allocates a clip's or layer's tiles over its whole bounds,
    /// whatever it holds, its tile and ptcl buffers are fixed, and a frame
    /// past them is dropped (`perf::Counter::VelloClipTiles`).
    ///
    /// Counted: what reaches the window's scene, the inverse clip of the split
    /// path each time it opens, and what a slice keeps: its above scenes that
    /// have draws, replayed clips included, and its mask scenes. Not counted: a
    /// clip [`Painter::push_clip`] elides, and the above scene of a slice
    /// nothing was drawn over, neither of which is rendered. A surface's slices
    /// are separate Vello renders, each with those buffers to itself, added
    /// here as a frame's total cost.
    ///
    /// **Not Vello's `bump.tile`.** Fills and glyph runs are left out, and
    /// their tiles are in `bump.tile`. A box is cut by the target only, where
    /// Vello also cuts it by the bounds of the clips around it, so a clip
    /// nested in a smaller one is overstated; a curved shape's bounds are its
    /// control points'. An appended scene adds what its own painter counted,
    /// not cut by this target.
    ///
    /// Read after [`Self::take_slices`], which adds the split path's part.
    /// [`Painter::reset`] zeroes it.
    pub fn clip_tiles(&self) -> u64 {
        self.clip_tiles
    }

    /// The region drawing is confined to now, and whether it is exact.
    fn region(&self) -> (Rect, bool) {
        self.open
            .last()
            .map_or((EVERYWHERE, true), |o| (o.region, o.exact))
    }

    /// Record a clip or layer pushed into the window's scene, confining
    /// drawing to `shape` under `transform` as well.
    fn opened(&mut self, transform: Affine, shape: &PaintShape, layer: bool) {
        let (region, exact) = self.region();
        let bounds = shape_bounds(transform, shape);
        let region = region.intersect(bounds);
        self.clip_tiles = self
            .clip_tiles
            .saturating_add(tile_cost(bounds, self.tile_target));
        let [_, b, c, _, _, _] = transform.as_coeffs();
        let exact = exact && matches!(shape, PaintShape::Rect(_)) && b == 0.0 && c == 0.0;
        self.open.push(OpenLayer {
            pushed: true,
            region,
            layer,
            exact,
        });
        self.layers_open += u32::from(layer);
    }

    /// Open this frame for the split-layer path (#1865): GPU surfaces offered
    /// through [`Painter::split_surface`] may leave the scene. `window` is the
    /// render target in device pixels. Call after [`Painter::reset`], before
    /// painting; collect with [`Self::take_slices`].
    pub fn begin_slicing(&mut self, window: Rect) {
        self.slicing = Some(Slicing::new(window));
        self.routing = false;
    }

    /// Open this frame to ask what [`Self::begin_slicing`] would split and
    /// refuse, while every surface stays in the scene, whose encoding is that
    /// of a frame not opened at all (#3929). Collect with
    /// [`Self::take_slices`], which then answers none, and
    /// [`Self::take_probe`].
    pub fn begin_probe(&mut self, window: Rect) {
        self.begin_slicing(window);
        if let Some(slicing) = &mut self.slicing {
            slicing.probe = true;
        }
    }

    /// What the last probed frame found, once.
    pub fn take_probe(&mut self) -> super::slicing::SplitProbe {
        std::mem::take(&mut self.probe)
    }

    /// Refuse to split `ids` this frame ([`super::painter::Refusal::MemoryCap`]):
    /// the runtime's memory cap (#1865 D6). Call after [`Self::begin_slicing`];
    /// a frame not opened for slicing splits nothing anyway.
    pub fn refuse_split(&mut self, ids: &[usize]) {
        if let Some(slicing) = &mut self.slicing {
            slicing.refused = ids.to_vec();
        }
    }

    /// The surfaces this frame took out of the scene, in paint order, and the
    /// end of slicing for the frame. Empty when the frame was not opened.
    pub fn take_slices(&mut self) -> Vec<SurfaceSlice> {
        self.routing = false;
        match self.slicing.take() {
            Some(mut slicing) if slicing.probe => {
                self.node_starts.clear();
                self.blocked.clear();
                let tainted = std::mem::take(&mut slicing.tainted_at);
                self.probe = super::slicing::SplitProbe {
                    slices: slicing.finish(&mut self.scene),
                    tainted,
                };
                Vec::new()
            }
            Some(mut slicing) => {
                self.clip_tiles = self.clip_tiles.saturating_add(slicing.kept_tiles());
                self.node_starts = std::mem::take(&mut slicing.starts);
                self.blocked = std::mem::take(&mut slicing.blocked);
                slicing.finish(&mut self.scene)
            }
            None => {
                self.node_starts.clear();
                self.blocked.clear();
                Vec::new()
            }
        }
    }

    /// Where the last sliced frame started each watched node
    /// (`paint::set_paint_order_watch`), as the number of surfaces split
    /// before its first start (#1865 S4): a node started after the `i`th
    /// split (0-based) has a count past `i`, every time it starts, since the
    /// count only grows through a paint. Filled by [`Self::take_slices`].
    pub fn node_starts(&self) -> &std::collections::HashMap<crate::node::RawNodeId, usize> {
        &self.node_starts
    }

    /// The surfaces painted in the scene since [`Painter::reset`] that were
    /// offered through [`Painter::split_surface`], and why.
    pub fn refused_splits(&self) -> &[super::painter::RefusedSplit] {
        &self.refused
    }

    /// The surfaces the last sliced frame left in the scene because their
    /// region overlapped an earlier split's (D7a), with that region. Filled
    /// by [`Self::take_slices`].
    pub fn blocked_splits(&self) -> &[super::slicing::BlockedSplit] {
        &self.blocked
    }

    /// Append `other`'s scene under `transform`, routed like any draw on a
    /// sliced frame (bounds unknown: every region it may meet). The runtime's
    /// drag ghost (#1865). A ghost that blends with its backdrop (grayscale)
    /// over a split surface taints it, as a layer painted in place would.
    pub fn append_scene(&mut self, other: &VelloPainter, transform: Affine) {
        if other.reads_backdrop
            && let Some(slicing) = &mut self.slicing
        {
            slicing.taint_all();
        }
        self.clip_tiles = self.clip_tiles.saturating_add(other.clip_tiles);
        route!(self, || None, |s| s.append(&other.scene, Some(transform)));
    }

    /// A draw on a frame with a split surface, routed by its `bounds`
    /// ([`route!`]).
    #[inline(never)]
    fn draw_routed(&mut self, bounds: &dyn Fn() -> Option<Rect>, op: &dyn Fn(&mut Scene)) {
        let Self { slicing, scene, .. } = self;
        match slicing {
            Some(slicing) => slicing.draw(scene, bounds(), op),
            None => op(scene),
        }
    }

    /// Record and push the entry `make` builds on a sliced frame (the callers
    /// push straight into the scene otherwise, with no copy of the shape).
    /// Out of line, so a frame not opened for slicing pays one test.
    #[inline(never)]
    fn push_sliced(&mut self, make: impl FnOnce() -> Open) {
        if let Some(slicing) = &mut self.slicing {
            slicing.push(&mut self.scene, make());
        }
    }

    /// Pop on a sliced frame.
    #[inline(never)]
    fn pop_sliced(&mut self) {
        if let Some(slicing) = &mut self.slicing {
            slicing.pop(&mut self.scene);
        }
    }

    /// Borrow the underlying scene (read-only).
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Borrow the underlying scene (mutable).
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }
}

impl VelloPainter {
    /// [`Painter::draw_glyphs`] on a frame with a split surface: routed by
    /// the run's bounds, its origins grown by two ems for the glyphs' extent
    /// under any glyph transform (synthetic skew), then mapped.
    #[allow(clippy::too_many_arguments)]
    #[cold]
    #[inline(never)]
    fn draw_glyphs_routed(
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
        let bounds = || {
            let mut it = glyphs.iter();
            let first = it.next()?;
            let mut r = Rect::new(
                first.x as f64,
                first.y as f64,
                first.x as f64,
                first.y as f64,
            );
            for g in it {
                r = r.union_pt((g.x as f64, g.y as f64));
            }
            let em = 2.0 * font_size as f64;
            Some(transform.transform_rect_bbox(r.inflate(em, em)))
        };
        self.draw_routed(&bounds, &|scene: &mut Scene| {
            encode_glyphs(
                scene,
                font,
                font_size,
                transform,
                synthesis,
                brush,
                hint,
                normalized_coords,
                glyphs,
            )
        });
    }
}
#[cfg(feature = "glyph-atlas")]
impl Drop for VelloPainter {
    fn drop(&mut self) {
        if let Ok(mut a) = self.atlas.try_borrow_mut() {
            a.forget_painter(self.atlas_painter);
        }
    }
}

impl Default for VelloPainter {
    fn default() -> Self {
        Self::new()
    }
}

/// The brush transform that makes a sampler that looks at each pixel's
/// top-left CORNER see its CENTRE, for a brush whose brush-to-device map
/// would otherwise be `transform * brush` (#1027, #1798).
///
/// Moving the brush half a DEVICE pixel up and left, `T(-0.5) * transform *
/// brush`, puts the centre where the sampler looks, under any scale,
/// rotation or skew; the shape is unaffected, being drawn with `transform`
/// alone.
///
/// **Only the split-layer compositor's shader takes it now**
/// (`split_compositor.rs`, `fs_surface`, which looks at the corner), through
/// `slicing`. Vello's fine shader once looked at the corner for images and
/// gradients alike, and every image and gradient brush took this shift.
/// Vello 0.9 (linebender/vello#1606) moved its image arm to the pixel centre,
/// so images dropped it with the upgrade to Vello 0.11 (#1955); the fork
/// moved the gradient arms there too (#3564, joeleaver/vello-fork#27), so
/// gradients dropped it with that pin.
///
/// A degenerate `transform` (which draws nothing) keeps `brush`.
pub(crate) fn centre_sampling(transform: Affine, brush: Affine) -> Affine {
    let det = transform.determinant();
    if !det.is_finite() || det == 0.0 {
        return brush;
    }
    transform.inverse() * Affine::translate((-0.5, -0.5)) * transform * brush
}

#[cfg(test)]
mod blob_identity_tests;
#[cfg(test)]
mod clip_elision_in_painter_tests;
#[cfg(test)]
mod sampling_tests;
#[cfg(test)]
mod tile_cost_tests;
