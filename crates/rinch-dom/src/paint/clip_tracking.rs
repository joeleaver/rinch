//! The painter's own clip and layer stack: [`ClipTrackingPainter`] forwards
//! every call and keeps [`CLIP_CULL`] and [`OPEN_LAYERS`] in step, the box
//! clips and group layers pushed onto it, and the cull rects read off it
//! ([`visible_paint_rect`], [`text_line_cull_rect`]).

use super::*;

/// Push the `overflow` clip of the box `owner` (its bracket, or a link of a
/// hoisted entry's clip chain), tagged with the box on [`OPEN_LAYERS`]: an
/// absolute entry whose containing block is above the stacking context
/// being painted escapes exactly the clips of its containing block's
/// descendants, and tells them apart by their owner ([`LiftedClips`], #2815).
pub(super) fn push_box_clip(
    painter: &mut dyn Painter,
    owner: RawNodeId,
    transform: Affine,
    shape: &PaintShape,
) {
    CLIP_OWNER.with(|o| o.set(Some(owner)));
    painter.push_clip(Fill::NonZero, transform, shape);
    CLIP_OWNER.with(|o| o.set(None));
}

/// One layer a painter has open: what [`ClipTrackingPainter`] was asked to
/// push, kept so that it can be pushed again (#549).
#[derive(Clone)]
pub(super) enum OpenLayer {
    Clip {
        fill: Fill,
        transform: Affine,
        shape: PaintShape,
        /// The box whose `overflow` clip this is ([`push_box_clip`]).
        owner: Option<RawNodeId>,
    },
    Layer {
        blend: BlendMode,
        opacity: f32,
        transform: Affine,
        bounds: PaintShape,
    },
    Isolated {
        opacity: f32,
        transform: Affine,
        bounds: PaintShape,
    },
    /// A layer on a painter that lifts clips in place
    /// ([`Painter::lift_clips`]): nothing is ever pushed again there, so only
    /// whether it is a clip is kept, and no shape is copied on every push.
    Kept {
        clip: bool,
        /// The box whose `overflow` clip this is ([`push_box_clip`]).
        owner: Option<RawNodeId>,
    },
}

impl OpenLayer {
    pub(super) fn is_clip(&self) -> bool {
        matches!(
            self,
            OpenLayer::Clip { .. } | OpenLayer::Kept { clip: true, .. }
        )
    }

    /// The box whose `overflow` clip this layer is, if it is one
    /// ([`push_box_clip`]).
    pub(super) fn owner(&self) -> Option<RawNodeId> {
        match self {
            OpenLayer::Clip { owner, .. } | OpenLayer::Kept { owner, .. } => *owner,
            _ => None,
        }
    }

    pub(super) fn push(&self, painter: &mut dyn Painter) {
        match self {
            OpenLayer::Clip {
                fill,
                transform,
                shape,
                owner,
            } => {
                CLIP_OWNER.with(|o| o.set(*owner));
                painter.push_clip(*fill, *transform, shape);
                CLIP_OWNER.with(|o| o.set(None));
            }
            OpenLayer::Layer {
                blend,
                opacity,
                transform,
                bounds,
            } => painter.push_layer(*blend, *opacity, *transform, bounds),
            OpenLayer::Isolated {
                opacity,
                transform,
                bounds,
            } => painter.push_isolated_layer(*opacity, *transform, bounds),
            OpenLayer::Kept { .. } => {
                debug_assert!(
                    false,
                    "a layer of a painter that lifts in place is pushed again"
                )
            }
        }
    }
}

/// A stacking context's `opacity` layer, opened **under** the clips a
/// `position: fixed` descendant of the context escapes rather than over them
/// (#549).
///
/// Paint opens the context's clip ancestors first and the context's layer
/// inside them, and [`LiftedClips`] cannot take a clip off the painter
/// without first popping every layer above it. Popping the group layer
/// composites it: the context's content then reaches the screen as separate
/// groups — before the fixed box, the fixed box, after it — and wherever two of
/// them overlap the `opacity` is applied twice (#2057's review: `(113,63,163)`
/// where Chrome draws `(128,128,228)`, nowhere near the fixed box).
///
/// So when the context holds a fixed box that can draw
/// ([`holds_painted_escaping_fixed`]) and the clips such a box escapes are on
/// top of the stack, the context takes those clips off, pushes its layer and
/// puts the same clips back on top of it. The context's own content is still
/// clipped by them, the fixed entry's lift now pops only clips, and the group
/// is composited once, the fixed box in it. A clip's coverage scales what it
/// clips, and compositing a group is linear in its content's coverage for every
/// blend mode, so clipping inside the group or outside it is the same picture;
/// what can move is the anti-aliased edge of a clip that was split into two
/// clip layers on Vello, a quantisation difference only.
///
/// A context with no such clip open, or none that draws, opens its layer the
/// ordinary way, and pays one length check. So does every context on a
/// painter that lifts clips in place ([`Painter::lift_clips`], the software
/// painter): the fixed box's lift leaves the group open there, and sinking it
/// would only rasterise the clips again (#2057's cost).
pub(super) struct GroupLayer {
    sunk: Vec<OpenLayer>,
}

impl GroupLayer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push(
        tree: &NodeTree,
        node_id: RawNodeId,
        node: &Node,
        painter: &mut dyn Painter,
        opacity: f32,
        transform: Affine,
        bounds: &PaintShape,
    ) -> Self {
        // A painter that lifts clips in place keeps the group where it is:
        // the fixed box's lift leaves it open ([`LiftedClips`]).
        let first = escaped_clips_on_top().filter(|_| !painter.lifts_clips());
        let sunk: Vec<OpenLayer> = match first {
            Some(first)
                if (!contains_fixed_descendants(node)
                    && holds_painted_escaping_fixed(tree, node_id))
                    || holds_escaping_absolute(tree, node_id) =>
            {
                OPEN_LAYERS.with(|l| l.borrow()[first..].to_vec())
            }
            _ => Vec::new(),
        };
        for _ in &sunk {
            painter.pop_layer();
        }
        painter.push_layer(BlendMode::Normal, opacity, transform, bounds);
        for clip in &sunk {
            clip.push(painter);
        }
        GroupLayer { sunk }
    }

    pub(super) fn pop(self, painter: &mut dyn Painter) {
        for _ in &self.sunk {
            painter.pop_layer();
        }
        painter.pop_layer();
        for clip in &self.sunk {
            clip.push(painter);
        }
    }
}

/// Where the run of clips a `position: fixed` box painted now would escape
/// starts, when it is on top of the painter's stack: the clips above
/// [`FIXED_FLOOR`] and above every non-clip layer. `None` when there is none.
fn escaped_clips_on_top() -> Option<usize> {
    let floor = FIXED_FLOOR.with(Cell::get);
    OPEN_LAYERS.with(|l| {
        let l = l.borrow();
        let above = l.get(floor..)?;
        let first = above
            .iter()
            .rposition(|layer| !layer.is_clip())
            .map_or(0, |i| i + 1);
        (first < above.len()).then_some(floor + first)
    })
}

/// The rect nothing drawn right now can reach past: the intersection of every
/// clip the painter has open, grown by [`INK_MARGIN_CSS_PX`]. `None` while no
/// clip is open.
pub(super) fn open_clip_cull() -> Option<Rect> {
    CLIP_CULL.with(|c| c.borrow().last().copied().flatten())
}

/// The rect, in the paint's device pixels, that anything drawn right now can
/// be seen in: the render target (grown by the ink margin) intersected with
/// every open clip and with the bounds of a partial repaint's damage. `None`
/// when none is known (`paint_subtree`, no clip, no damage).
pub(super) fn visible_paint_rect() -> Option<Rect> {
    let target = VIEWPORT.with(|v| v.get().map(|vp| vp.cull));
    let visible = match (target, open_clip_cull()) {
        (Some(a), Some(b)) => Some(a.intersect(b)),
        (a, b) => a.or(b),
    };
    // A partial repaint's damage clip is pushed outside `paint_document`'s
    // `ClipTrackingPainter`, so `CLIP_CULL` never sees it; its rects are here.
    let damage = DIRTY_REGION.with(|v| {
        v.borrow()
            .as_ref()
            .and_then(|rects| rects.iter().copied().reduce(|a, b| a.union(b)))
    });
    match (visible, damage) {
        (Some(a), Some(b)) => Some(a.intersect(b)),
        (a, b) => a.or(b),
    }
}

thread_local! {
    /// Set while text is drawn into a surface of its own rather than the
    /// paint's device (a blurred `text-shadow`'s mask, `draw_masked`): the
    /// rect, in that surface's pixels, a line must reach to be drawn.
    static TEXT_CULL_SPACE: std::cell::Cell<Option<Rect>> = const { std::cell::Cell::new(None) };
    /// Testing hook: draw every line of a text, as before #2314.
    static TEXT_LINE_CULL_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The rect, in the device pixels text is being drawn in, that a line of text
/// must reach with its ink to be drawn (`text::draw_text`, #2314): the
/// render target grown by the ink margin, the clips the painter has open and
/// a partial repaint's damage ([`visible_paint_rect`]). `None` — draw every
/// line — outside `paint_document` (a `paint_subtree`, the shell's tooltip),
/// where none of those describe the surface being drawn into.
pub(super) fn text_line_cull_rect() -> Option<Rect> {
    if TEXT_LINE_CULL_OFF.with(std::cell::Cell::get) {
        return None;
    }
    if let Some(space) = TEXT_CULL_SPACE.with(std::cell::Cell::get) {
        return Some(space);
    }
    VIEWPORT.with(std::cell::Cell::get)?;
    visible_paint_rect()
}

/// Run `f`, which draws text into a surface of its own, with lines culled
/// against `space`, that surface's own extent in its pixels.
#[cfg(feature = "software-renderer")]
pub(super) fn with_text_cull_space<R>(space: Rect, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Rect>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEXT_CULL_SPACE.with(|s| s.set(self.0));
        }
    }
    let _restore = Restore(TEXT_CULL_SPACE.with(|s| s.replace(Some(space))));
    f()
}

/// Draw every line of every text on this thread, whatever can be seen of it
/// (`false`), or skip the lines whose ink cannot be seen (`true`, the
/// default; #2314). Returns the previous setting. For the pixel oracle.
#[doc(hidden)]
pub fn set_text_line_cull(on: bool) -> bool {
    !TEXT_LINE_CULL_OFF.with(|c| c.replace(!on))
}

/// A [`Painter`] that forwards everything and keeps [`CLIP_CULL`] in step with
/// the clips it forwards (#910).
///
/// The dirty-region and window culls say what nothing can be *seen* outside;
/// this one says what nothing can be *drawn* outside — a scroller's rows past
/// its clip are on the window and inside a dirty rect, and are clipped away
/// all the same. Mirroring the painter's own stack, rather than pushing a cull
/// rect at the call sites that open a bracket, is what makes it exact by
/// construction: a hoisted entry's clip chain, the #545 lift of a stacking
/// root's bracket around a `position: fixed` entry (a `pop_layer` and a
/// `push_clip` of the same shape), and a bracket card K43 elided are all
/// whatever the painter was actually told, with no site to forget.
///
/// A layer pushes an unchanged copy of the entry beneath it: `pop_layer` pops
/// a clip and a layer alike, and a layer's bounds are no clip on the software
/// path. The shape's transformed **bounding box** stands for the shape — never
/// smaller than what it clips to — grown by the ink margin, for the same
/// reason the window's cull rect is: a box's layout rect is not the last word
/// on where it puts ink, and a shadow cast back into a scroller's viewport by
/// a row just past its edge is inside the clip.
pub(super) struct ClipTrackingPainter<'a> {
    inner: &'a mut dyn Painter,
    ink_margin: f64,
    /// `inner` lifts clips in place ([`Painter::lifts_clips`]), so
    /// [`OPEN_LAYERS`] keeps [`OpenLayer::Kept`] for it.
    lifts: bool,
}

impl<'a> ClipTrackingPainter<'a> {
    pub(super) fn new(inner: &'a mut dyn Painter, ink_margin: f64) -> Self {
        let lifts = inner.lifts_clips();
        ClipTrackingPainter {
            inner,
            ink_margin,
            lifts,
        }
    }
}

impl ClipTrackingPainter<'_> {
    /// Run `f` with `painter` wrapped, on a clip-cull stack of its own. The
    /// stack of an enclosing paint, if any, is set aside and put back.
    ///
    /// The paint's blurred `text-shadow` bookkeeping runs with it
    /// ([`text_shadow::begin_paint`]), and the masks it rasterised are counted
    /// on `perf` (`text_shadow_masks_rasterised`).
    pub(super) fn run<R>(
        painter: &mut dyn Painter,
        scale: f64,
        perf: &crate::perf::PerfCounters,
        f: impl FnOnce(&mut dyn Painter) -> R,
    ) -> R {
        text_shadow::begin_paint();
        let saved = CLIP_CULL.with(|c| std::mem::take(&mut *c.borrow_mut()));
        let saved_layers = OPEN_LAYERS.with(|l| std::mem::take(&mut *l.borrow_mut()));
        let saved_floor = FIXED_FLOOR.with(|f| f.replace(0));
        let mut tracking = ClipTrackingPainter::new(painter, INK_MARGIN_CSS_PX * scale);
        let out = f(&mut tracking);
        CLIP_CULL.with(|c| *c.borrow_mut() = saved);
        OPEN_LAYERS.with(|l| *l.borrow_mut() = saved_layers);
        FIXED_FLOOR.with(|f| f.set(saved_floor));
        perf.add(
            crate::perf::Counter::TextShadowMasksRasterised,
            text_shadow::end_paint(),
        );
        out
    }
}

impl Painter for ClipTrackingPainter<'_> {
    fn reset(&mut self) {
        CLIP_CULL.with(|c| c.borrow_mut().clear());
        OPEN_LAYERS.with(|l| l.borrow_mut().clear());
        FIXED_FLOOR.with(|f| f.set(0));
        self.inner.reset();
    }
    fn fill(&mut self, fill: Fill, transform: Affine, brush: &Brush, shape: &PaintShape) {
        self.inner.fill(fill, transform, brush, shape);
    }
    fn set_coarse_curves(&mut self, coarse: bool) {
        self.inner.set_coarse_curves(coarse);
    }
    fn fill_color(
        &mut self,
        fill: Fill,
        transform: Affine,
        color: AlphaColor<Srgb>,
        shape: &PaintShape,
    ) {
        self.inner.fill_color(fill, transform, color, shape);
    }
    fn stroke(
        &mut self,
        stroke: &peniko::kurbo::Stroke,
        transform: Affine,
        brush: &Brush,
        shape: &PaintShape,
    ) {
        self.inner.stroke(stroke, transform, brush, shape);
    }
    fn stroke_color(
        &mut self,
        stroke: &peniko::kurbo::Stroke,
        transform: Affine,
        color: AlphaColor<Srgb>,
        shape: &PaintShape,
    ) {
        self.inner.stroke_color(stroke, transform, color, shape);
    }
    fn draw_glyphs(
        &mut self,
        font: &peniko::FontData,
        font_size: f32,
        transform: Affine,
        synthesis: painter::GlyphSynthesis,
        brush: &Brush,
        hint: bool,
        normalized_coords: &[i16],
        glyphs: &[painter::PaintGlyph],
    ) {
        self.inner.draw_glyphs(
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
    fn draw_image(&mut self, image: &painter::PaintImage<'_>, transform: Affine) {
        self.inner.draw_image(image, transform);
    }
    fn draw_gpu_image(&mut self, image: &peniko::ImageData, transform: Affine) {
        self.inner.draw_gpu_image(image, transform);
    }
    fn draw_raster(&mut self, image: &painter::RasterImage, x: i32, y: i32, opacity: f32) {
        self.inner.draw_raster(image, x, y, opacity);
    }
    fn fill_repeating(
        &mut self,
        fill: Fill,
        transform: Affine,
        tile: &painter::RepeatTile<'_>,
        shape: &PaintShape,
    ) {
        self.inner.fill_repeating(fill, transform, tile, shape);
    }
    fn draw_alpha_mask(
        &mut self,
        mask: &[u8],
        width: u32,
        height: u32,
        color: AlphaColor<Srgb>,
        transform: Affine,
    ) {
        self.inner
            .draw_alpha_mask(mask, width, height, color, transform);
    }
    fn erase(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        self.inner.erase(fill, transform, shape);
    }
    fn push_clip(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        let bounds = transform
            .transform_rect_bbox(shape.bounding_box())
            .inflate(self.ink_margin, self.ink_margin);
        CLIP_CULL.with(|c| {
            let mut c = c.borrow_mut();
            let next = match c.last().copied().flatten() {
                Some(open) => open.intersect(bounds),
                None => bounds,
            };
            c.push(Some(next));
        });
        let owner = CLIP_OWNER.with(|o| o.take());
        let kept = if self.lifts {
            OpenLayer::Kept { clip: true, owner }
        } else {
            OpenLayer::Clip {
                fill,
                transform,
                shape: shape.clone(),
                owner,
            }
        };
        OPEN_LAYERS.with(|l| l.borrow_mut().push(kept));
        self.inner.push_clip(fill, transform, shape);
    }
    fn push_layer(
        &mut self,
        blend: BlendMode,
        opacity: f32,
        transform: Affine,
        bounds: &PaintShape,
    ) {
        CLIP_CULL.with(|c| {
            let mut c = c.borrow_mut();
            let open = c.last().copied().flatten();
            c.push(open);
        });
        let kept = if self.lifts {
            OpenLayer::Kept {
                clip: false,
                owner: None,
            }
        } else {
            OpenLayer::Layer {
                blend,
                opacity,
                transform,
                bounds: bounds.clone(),
            }
        };
        OPEN_LAYERS.with(|l| l.borrow_mut().push(kept));
        self.inner.push_layer(blend, opacity, transform, bounds);
    }
    fn push_isolated_layer(&mut self, opacity: f32, transform: Affine, bounds: &PaintShape) {
        CLIP_CULL.with(|c| {
            let mut c = c.borrow_mut();
            let open = c.last().copied().flatten();
            c.push(open);
        });
        let kept = if self.lifts {
            OpenLayer::Kept {
                clip: false,
                owner: None,
            }
        } else {
            OpenLayer::Isolated {
                opacity,
                transform,
                bounds: bounds.clone(),
            }
        };
        OPEN_LAYERS.with(|l| l.borrow_mut().push(kept));
        self.inner.push_isolated_layer(opacity, transform, bounds);
    }
    fn pop_layer(&mut self) {
        CLIP_CULL.with(|c| {
            c.borrow_mut().pop();
        });
        OPEN_LAYERS.with(|l| {
            l.borrow_mut().pop();
        });
        self.inner.pop_layer();
    }
    fn lifts_clips(&self) -> bool {
        self.lifts
    }
    fn lift_clips(&mut self, n: usize) -> bool {
        if !self.lifts || !self.inner.lift_clips(n) {
            return false;
        }
        // What can be seen while the clips are lifted is what the layers
        // below them let through. `OPEN_LAYERS` keeps them (they are still
        // open, and come back); the cull gets an entry of its own, which every
        // push meanwhile intersects with and `restore_lifted_clips` pops. When
        // the cull stack does not reach below them (a filter's raster starts
        // its own, #2719), no clip culls: the side to err on.
        CLIP_CULL.with(|c| {
            let mut c = c.borrow_mut();
            let below = c.len().checked_sub(n + 1).and_then(|i| c[i]);
            c.push(below);
        });
        true
    }
    fn restore_lifted_clips(&mut self) {
        CLIP_CULL.with(|c| {
            c.borrow_mut().pop();
        });
        self.inner.restore_lifted_clips();
    }
    fn split_surface(&mut self, split: &painter::SurfaceSplit) -> painter::SplitVerdict {
        self.inner.split_surface(split)
    }
    fn note_node_start(&mut self, node: RawNodeId) {
        self.inner.note_node_start(node)
    }
}
