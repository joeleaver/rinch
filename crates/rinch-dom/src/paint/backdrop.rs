//! `backdrop-filter` (#2719): what is painted behind an element, filtered,
//! drawn under the element's own painting and clipped to its border box.
//!
//! **What "behind" is.** Filter Effects 2 reads the *backdrop root image*:
//! everything the nearest **backdrop root** has painted before the element.
//! A backdrop root is the document, or an ancestor with a `filter`, an
//! `opacity` below 1, a `mask-image` or a `backdrop-filter`
//! ([`is_root`]). The root's own effects are not in its image — its opacity,
//! filter and mask apply to the group the element is drawn into afterwards,
//! and a root's own filtered backdrop is not part of what it painted.
//! Measured in Chrome 157: a backdrop-blurred box inside an `opacity: 0.8`
//! box blurs only that box's content and is then faded with it; a box
//! inside another backdrop-filtered box blurs the outer box's background,
//! not the outer box's blurred backdrop.
//!
//! **How it is read.** No painter can read back what it has drawn (the GPU
//! painter only encodes a scene), so the backdrop is painted **again**:
//! paint keeps a stack of the backdrop roots it is inside ([`RootGuard`]),
//! and [`draw`] paints the innermost one, bare ([`is_bare`]: without its own
//! opacity, filter, mask and backdrop), into a `TinySkiaPainter` the size of
//! the element's box on the device, culled to it, and **stops** when it
//! reaches the element ([`stop_here`]): everything paint enters after that
//! returns at once. The same code runs under both painters.
//!
//! **The filter** is the `filter` list's (`paint::filter`), with one
//! difference measured in Chrome 157: the blur reads no pixel past the
//! element's box — the backdrop is cut to the box and its edges mirrored
//! ([`super::filter::Edge::Mirror`]). The result is composited, inside the
//! element's `opacity` (Chrome draws it faded with the element), through a
//! clip of the element's border box (rounded) and before its background.
//!
//! **Damage and staleness** are one question, answered in [`spread`]: which
//! pixels of which backdrop elements a change behind them reaches.
//!
//! **Costs and limits.** Each paint of a backdrop element paints what is
//! behind it, inside its box, a second time, and filters it. A GPU frame
//! (`RenderSurface`, `GameViewport`, host texture) behind it is not in that
//! paint, and neither is anything the host draws under the embed overlay:
//! the backdrop is what rinch paints. Backdrop elements nest at most
//! [`MAX_DEPTH`] deep in one another's backdrops; past that, one draws no
//! backdrop unless it has one kept, and nothing painted with one missing is
//! kept ([`CutShort`]).
#![cfg_attr(not(feature = "filter-raster"), allow(dead_code))]

use std::cell::{Cell, RefCell};

use peniko::kurbo::{Affine, Rect};

#[cfg(feature = "filter-raster")]
use crate::node::NodeTree;
use crate::node::{Node, RawNodeId};

mod spread;

pub(super) use spread::{grow_damage, invalidate};

/// A backdrop root paint is inside: where [`super::paint_node`] was asked to
/// paint it.
#[derive(Clone, Copy)]
struct RootFrame {
    node: RawNodeId,
    offset_x: f64,
    offset_y: f64,
    parent_transform: Affine,
}

thread_local! {
    static ROOTS: RefCell<Vec<RootFrame>> = const { RefCell::new(Vec::new()) };
    /// The element whose backdrop is being painted: paint stops there.
    static STOP: Cell<Option<RawNodeId>> = const { Cell::new(None) };
    /// Paint reached [`STOP`]: everything after it draws nothing.
    static STOPPED: Cell<bool> = const { Cell::new(false) };
    /// The backdrop root being painted for a backdrop, without its own
    /// effects.
    static BARE: Cell<Option<RawNodeId>> = const { Cell::new(None) };
    /// How many backdrops are being painted inside one another.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    /// [`MAX_DEPTH`] left a backdrop out ([`CutShort`]).
    static CUT_SHORT: Cell<bool> = const { Cell::new(false) };
}

/// How many backdrops may be painted inside one another (a backdrop element
/// painted as part of another's backdrop paints its own).
pub(super) const MAX_DEPTH: u32 = 4;

/// Watches one raster being painted for a backdrop that [`MAX_DEPTH`] leaves
/// out of it. Such a raster is not the box's picture, only what could be drawn
/// that deep, so it must not be kept: its key is the same at every depth, and a
/// frame that starts at the box would draw it as the real one.
pub(super) struct CutShort {
    outer: bool,
}

impl CutShort {
    pub(super) fn watch() -> Self {
        Self {
            outer: CUT_SHORT.with(|c| c.replace(false)),
        }
    }

    /// Whether one was left out since [`Self::watch`]. It is missing from
    /// whatever this raster is painted into as well.
    pub(super) fn finish(self) -> bool {
        let cut = CUT_SHORT.with(Cell::get);
        CUT_SHORT.with(|c| c.set(cut || self.outer));
        cut
    }
}

/// Whether `node` is a backdrop root: it has a `filter` or `backdrop-filter`
/// (both cached in [`Node::has_filter`]), an `opacity` below 1 or a
/// `mask-image`.
#[inline]
pub(super) fn is_root(node: &Node) -> bool {
    node.has_filter()
        || node.computed_style.opacity < 1.0
        || !node.computed_style.mask_image.is_empty()
}

/// While alive, paint is inside the backdrop root it was pushed for.
pub(super) struct RootGuard;

impl RootGuard {
    pub(super) fn push(
        node: RawNodeId,
        offset_x: f64,
        offset_y: f64,
        parent_transform: Affine,
    ) -> Self {
        ROOTS.with(|r| {
            r.borrow_mut().push(RootFrame {
                node,
                offset_x,
                offset_y,
                parent_transform,
            })
        });
        RootGuard
    }
}

impl Drop for RootGuard {
    fn drop(&mut self) {
        ROOTS.with(|r| {
            r.borrow_mut().pop();
        });
    }
}

/// Whether paint must not draw `node_id`: a backdrop is being painted and
/// this is its element (from here on nothing is drawn), or the element was
/// already reached.
#[inline]
pub(super) fn stop_here(node_id: RawNodeId) -> bool {
    if STOPPED.with(Cell::get) {
        return true;
    }
    if STOP.with(Cell::get) == Some(node_id) {
        STOPPED.with(|s| s.set(true));
        return true;
    }
    false
}

/// Whether a backdrop's paint has reached its element: what a box draws after
/// its children (its scrollbars, its filter overlays) is past it.
#[inline]
pub(super) fn stopped() -> bool {
    STOPPED.with(Cell::get)
}

/// Whether `node_id` is the backdrop root being painted for a backdrop:
/// without its own opacity, filter, mask and backdrop.
#[inline]
pub(super) fn is_bare(node_id: RawNodeId) -> bool {
    BARE.with(|b| b.get() == Some(node_id))
}

/// Draw `node_id`'s filtered backdrop: its border box `rect` (device px,
/// before `node_transform`), clipped to `shape` (its rounded border box).
#[cfg(feature = "filter-raster")]
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    tree: &NodeTree,
    node_id: RawNodeId,
    painter: &mut dyn super::Painter,
    scale: f64,
    rect: Rect,
    shape: &super::PaintShape,
    node_transform: Affine,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<super::Brush>,
) {
    use super::filter::{Edge, apply, device_ops};
    use super::skia_painter::TinySkiaPainter;

    let Some(node) = tree.get(node_id) else {
        return;
    };
    // The innermost root around the element: the element is a backdrop root
    // itself (for its descendants), pushed before it got here.
    let Some(root) = ROOTS.with(|r| r.borrow().iter().rev().find(|f| f.node != node_id).copied())
    else {
        return;
    };
    // The element's box on the device, on whole pixels: the backdrop is cut
    // to it.
    let bbox = node_transform.transform_rect_bbox(rect).expand();
    let ops = device_ops(&node.computed_style.backdrop_filter, scale, node_transform);
    let [l, t, r, b] = super::filter::device_outsets(&ops);
    let m = l.max(t).max(r).max(b).max(0) as f64;
    // What of it shows (clips and window), and of that what a partial
    // repaint's damage asks for.
    let empty = |r: Rect| !(r.width() > 0.0 && r.height() > 0.0);
    let shows = match super::filter::visible_now(false) {
        Some(v) => v.intersect(bbox),
        None => bbox,
    };
    let shows_now = match super::filter::visible_now(true) {
        Some(v) => v.intersect(bbox),
        None => bbox,
    };
    if empty(shows) || empty(shows_now) {
        return;
    }
    let key = super::raster_cache::CacheKey {
        canvas: [shows.x0, shows.y0, shows.x1, shows.y1],
        origin: (root.offset_x, root.offset_y),
        transform: node_transform.as_coeffs(),
        scale,
        size: (node.layout.width, node.layout.height),
        list: node.computed_style.backdrop_filter.clone(),
        shadows_only: false,
        tag: root.node,
    };
    // Kept from an earlier paint, and nothing behind it changed.
    let hit = super::raster_cache::lookup(tree, node, super::raster_cache::Kind::Backdrop, &key);
    if let Some((image, x, y)) = hit {
        tree.perf.bump(crate::perf::Counter::BackdropCacheHits);
        painter.push_clip(peniko::Fill::NonZero, node_transform, shape);
        painter.draw_raster(&image, x, y, 1.0);
        painter.pop_layer();
        return;
    }
    if DEPTH.with(Cell::get) >= MAX_DEPTH {
        CUT_SHORT.with(|c| c.set(true));
        return;
    }
    // All that shows is painted again, and kept, unless a partial repaint
    // shows only a small part of it.
    let region_of = |r: Rect| r.inflate(m, m).intersect(bbox).expand();
    let whole = region_of(shows);
    let part = region_of(shows_now);
    let keep_it = super::raster_cache::keeps_whole(whole.area(), part.area());
    let (region, wanted) = if keep_it {
        (whole, shows)
    } else {
        (part, shows_now)
    };
    let (rx0, ry0) = (region.x0 as i32, region.y0 as i32);
    let (rw, rh) = (region.width() as u32, region.height() as u32);
    if rw == 0 || rh == 0 || rw as u64 * rh as u64 > super::filter::MAX_RASTER_PIXELS {
        return;
    }
    tree.perf.bump(crate::perf::Counter::BackdropRasters);
    tree.perf.add(
        crate::perf::Counter::BackdropRasterPixels,
        rw as u64 * rh as u64,
    );

    let mut raster = TinySkiaPainter::new(rw, rh);
    raster.set_subpixel_text(false);
    let cut_short = CutShort::watch();
    {
        // What is painted again behind the element is seen through what of
        // it shows; the repaint opens no clip cull of the frame's.
        let cut = super::drawn_text::cut_now(scale).map_or(wanted, |c| c.intersect(wanted));
        let _cut = super::drawn_text::FrameCut::enter(Some(cut));
        let _state = Repaint::enter(node_id, root, region);
        let mut shifted = super::filter::Shifted {
            inner: &mut raster,
            shift: Affine::translate((-(rx0 as f64), -(ry0 as f64))),
        };
        // The raster's layers go on the stack above the outer painter's: a
        // fixed box painted into it lifts none of those (#549).
        let _floor = super::FixedFloor::here();
        let mut tracking =
            super::ClipTrackingPainter::new(&mut shifted, super::INK_MARGIN_CSS_PX * scale);
        super::paint_node(
            tree,
            root.node,
            &mut tracking,
            scale,
            root.offset_x,
            root.offset_y,
            font_cx,
            layout_cx,
            root.parent_transform,
        );
    }
    let keep_it = !cut_short.finish() && keep_it;
    let mut pixels = raster.take_pixels();
    // A side the region was cut at (not the box's own edge) is read as
    // mirrored too; the pixels it changes are within the reach of that side,
    // outside what shows, and are cut away below.
    apply(&mut pixels, rw as usize, rh as usize, &ops, Edge::Mirror);

    // Only what shows is drawn.
    let crop = wanted.expand().intersect(region);
    let (kx0, ky0) = (crop.x0 as i32, crop.y0 as i32);
    let (kw, kh) = (crop.width() as u32, crop.height() as u32);
    if kw == 0 || kh == 0 {
        return;
    }
    let pixels = if (kx0, ky0, kw, kh) == (rx0, ry0, rw, rh) {
        pixels
    } else {
        let mut out = Vec::with_capacity((kw * kh * 4) as usize);
        for y in 0..kh {
            let row = ((ky0 - ry0) as u32 + y) * rw + (kx0 - rx0) as u32;
            let start = (row * 4) as usize;
            out.extend_from_slice(&pixels[start..start + (kw * 4) as usize]);
        }
        out
    };
    let image = super::painter::RasterImage {
        pixels: pixels.into(),
        width: kw,
        height: kh,
    };
    painter.push_clip(peniko::Fill::NonZero, node_transform, shape);
    painter.draw_raster(&image, kx0, ky0, 1.0);
    painter.pop_layer();
    if keep_it {
        // No text with it: what is behind the element, the frame paints
        // itself, beneath it, whether or not this raster is reused.
        let kept = super::raster_cache::Kept {
            image,
            x: kx0,
            y: ky0,
            texts: Box::default(),
            has_viewport: false,
        };
        super::raster_cache::store(
            tree,
            node_id,
            node,
            super::raster_cache::Kind::Backdrop,
            key,
            kept,
        );
    }
}

/// The paint state of one backdrop's second paint, restored on drop: paint
/// stops at the element, the root is the innermost one and bare, the damage is
/// the region, and the clip-cull stack is a fresh one.
struct Repaint {
    stop: Option<RawNodeId>,
    stopped: bool,
    bare: Option<RawNodeId>,
    dirty: Option<Vec<Rect>>,
    clips: Vec<Option<Rect>>,
    roots: usize,
    _copy: super::viewport_frames::SecondPaint,
}

impl Repaint {
    fn enter(element: RawNodeId, root: RootFrame, region: Rect) -> Self {
        DEPTH.with(|d| d.set(d.get() + 1));
        let state = Self {
            stop: STOP.with(|s| s.replace(Some(element))),
            stopped: STOPPED.with(|s| s.replace(false)),
            bare: BARE.with(|b| b.replace(Some(root.node))),
            dirty: super::DIRTY_REGION.with(|d| d.replace(Some(vec![region]))),
            clips: super::CLIP_CULL.with(|c| std::mem::take(&mut *c.borrow_mut())),
            roots: ROOTS.with(|r| r.borrow().len()),
            _copy: super::viewport_frames::SecondPaint::enter(),
        };
        // `element` is on the stack above its root. Without the root on top, a
        // backdrop element painted again behind it took `element` for its own
        // root, and drew it, with what is over it, into its backdrop.
        ROOTS.with(|r| r.borrow_mut().push(root));
        state
    }
}

impl Drop for Repaint {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get() - 1));
        STOP.with(|s| s.set(self.stop));
        STOPPED.with(|s| s.set(self.stopped));
        BARE.with(|b| b.set(self.bare));
        super::DIRTY_REGION.with(|d| *d.borrow_mut() = self.dirty.take());
        super::CLIP_CULL.with(|c| *c.borrow_mut() = std::mem::take(&mut self.clips));
        ROOTS.with(|r| r.borrow_mut().truncate(self.roots));
    }
}
