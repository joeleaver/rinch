//! `filter` lists that move pixels — `blur()` and `drop-shadow()` — drawn
//! through an offscreen raster (#2719).
//!
//! A box whose `filter` list holds a `blur()` or a `drop-shadow()`
//! ([`FilterOp::moves_pixels`]) is painted, with everything in its stacking
//! context, into a `TinySkiaPainter` (`paint::skia_painter`) the size of the part that can show
//! (grown by how far the list spreads ink), on whole device pixels at the
//! device scale and under the box's own transforms. The list is then applied
//! to that raster function by function, and the result is composited back
//! with [`Painter::draw_raster`] at the box's `opacity`. The same code runs
//! under both painters: the GPU painter receives the raster as an image.
//!
//! A list of `drop-shadow()`s alone, on a box at full opacity, draws only
//! the shadows from the raster and then paints the box itself again, in
//! place, with the painter it was given — so the content (text above all) is
//! the painter's own and only the shadows come from the raster.
//!
//! **The geometry.** Filter Effects 1 applies the list in the element's local
//! space and transforms the result. A Gaussian is isotropic, so blurring in
//! device space with each axis's deviation stretched by the transform's scale
//! on that axis is the same picture for a translation, a scale or a rotation;
//! a skew is approximated by the lengths of the transform's columns. A
//! `drop-shadow()` offset is carried through the transform's linear part and
//! rounded to whole device pixels.
//!
//! **The blur** is Skia's raster blur, which Chrome's software path draws
//! with: three box blurs whose window is `floor(σ · 3√(2π)/4 + ½)` — three of
//! that width when it is odd; when it is even, two of it (the second shifted
//! a pixel right) and one a pixel wider, centred. Measured against Chrome
//! 157's software raster (`blur(1.3px)`, `blur(5px)`, `blur(13px)`,
//! `drop-shadow` deviations 6 and 10): within 1 level everywhere. Each pass
//! rounds to 8 bits, as Skia's does. Pixels past the raster's edge are
//! transparent (Chrome's `decal`).
//!
//! **The colour functions** are the Filter Effects 1 matrices in gamma-encoded
//! sRGB, on straight alpha, each clamped to 0..=1: Chrome's results for
//! `brightness`, `contrast`, `saturate`, `hue-rotate`, `sepia`, `invert`,
//! `grayscale` and `opacity` on a solid colour, to the level.
//!
//! **The cull.** Everything drawn inside the raster is culled against the
//! damage, the window and the open clips **grown by the list's reach**
//! ([`CullScope`]): a pixel outside them can still be blurred into them.
//! Damage is grown the same way (`own_ink_outsets` for the box itself,
//! [`ancestor_reach`] for a change inside it).
// Without the raster (no `filter-raster`), only the reach is used: a box is
// painted unfiltered, and its damage still covers the reach.
#![cfg_attr(not(feature = "filter-raster"), allow(dead_code))]

use std::cell::Cell;

use peniko::kurbo::{Affine, Rect};

use crate::computed_style::FilterOp;
use crate::node::{NodeTree, RawNodeId};

#[cfg(feature = "filter-raster")]
use super::painter::{Painter, RasterImage};
#[cfg(feature = "filter-raster")]
use super::raster_cache::Kind;

mod kernels;
mod shifted;

use kernels::blur_reach;
#[cfg(feature = "filter-raster")]
use kernels::shadow_layer;
#[cfg(feature = "filter-raster")]
pub(super) use kernels::{Edge, apply};
#[cfg(feature = "filter-raster")]
pub(super) use shifted::Shifted;

thread_local! {
    /// The box whose filter is being drawn right now, and whether its
    /// `opacity` is left out: [`super::paint_node`] paints it the ordinary
    /// way instead of starting its filter again, without its `opacity` when
    /// the raster is composited at it.
    static FILTERING: Cell<Option<(RawNodeId, bool)>> = const { Cell::new(None) };
}

/// Whether `node_id`'s filter is being drawn: paint it without its filter.
#[inline]
pub(super) fn is_filtering(node_id: RawNodeId) -> bool {
    FILTERING.with(|f| f.get().is_some_and(|(id, _)| id == node_id))
}

/// The `opacity` paint gives `node_id`: none while its filter's raster,
/// composited at it, is being drawn.
#[inline]
pub(super) fn own_opacity(node_id: RawNodeId, opacity: f32) -> f32 {
    if opacity < 1.0
        && (FILTERING.with(|f| f.get() == Some((node_id, true)))
            || super::backdrop::is_bare(node_id))
    {
        1.0
    } else {
        opacity
    }
}

// ── Reach ───────────────────────────────────────────────────────────────────

/// How far a blur of CSS deviation `sigma` reaches, in CSS px: three
/// deviations, the most Skia's boxes reach (2.82σ + 1), with a pixel of
/// slack.
fn blur_reach_css(sigma: f32) -> f32 {
    if sigma <= 0.0 { 0.0 } else { 3.0 * sigma + 1.0 }
}

/// Outsets `[left, top, right, bottom]` a list spreads ink by, given how each
/// function maps: `sigma(s)` its blur deviations and `offset(dx, dy)` its
/// shadow offsets into the units the answer is in.
fn outsets_with(
    list: &[FilterOp],
    reach: impl Fn(f32) -> f32,
    offset: impl Fn(f32, f32) -> (f32, f32),
) -> [f32; 4] {
    let mut o = [0.0_f32; 4];
    for op in list {
        match *op {
            FilterOp::Blur(s) if s > 0.0 => {
                let r = reach(s);
                o.iter_mut().for_each(|side| *side += r);
            }
            FilterOp::DropShadow {
                offset_x,
                offset_y,
                std_dev,
                ..
            } => {
                // The shadow of everything the list has drawn so far, moved
                // and blurred, under it.
                let r = reach(std_dev);
                let (dx, dy) = offset(offset_x, offset_y);
                let shadow = [o[0] + r - dx, o[1] + r - dy, o[2] + r + dx, o[3] + r + dy];
                for (side, s) in o.iter_mut().zip(shadow) {
                    *side = side.max(s);
                }
            }
            _ => {}
        }
    }
    o
}

/// How far `list` carries a box's ink past the box, in CSS px
/// `[left, top, right, bottom]`, before any transform: its damage and paint
/// cull reach (`own_ink_outsets`). Zero for a list with nothing that moves
/// pixels.
pub(crate) fn list_outsets(list: &[FilterOp]) -> [f32; 4] {
    outsets_with(list, blur_reach_css, |dx, dy| (dx, dy))
}

/// The lengths of `t`'s columns: how far it stretches each axis.
pub(super) fn axis_scales(t: Affine) -> (f64, f64) {
    let c = t.as_coeffs();
    (c[0].hypot(c[1]), c[2].hypot(c[3]))
}

/// One function of a list as the raster applies it, in device px.
#[derive(Clone, Copy, Debug)]
pub(super) enum DeviceOp {
    Blur {
        sx: f64,
        sy: f64,
    },
    Shadow {
        dx: i32,
        dy: i32,
        sx: f64,
        sy: f64,
        /// Premultiplied `[r, g, b, a]`, 0..=1.
        color: [f32; 4],
    },
    Colour(FilterOp),
}

/// `list` in device px under `transform` at `scale`.
pub(super) fn device_ops(list: &[FilterOp], scale: f64, transform: Affine) -> Vec<DeviceOp> {
    let (ax, ay) = axis_scales(transform);
    let linear = Affine::new({
        let c = transform.as_coeffs();
        [c[0], c[1], c[2], c[3], 0.0, 0.0]
    });
    list.iter()
        .filter_map(|op| match *op {
            FilterOp::Blur(s) if s > 0.0 => Some(DeviceOp::Blur {
                sx: s as f64 * scale * ax,
                sy: s as f64 * scale * ay,
            }),
            FilterOp::Blur(_) => None,
            FilterOp::DropShadow {
                offset_x,
                offset_y,
                std_dev,
                color,
            } => {
                let v = linear
                    * peniko::kurbo::Point::new(offset_x as f64 * scale, offset_y as f64 * scale);
                let c = color
                    .unwrap_or(peniko::Color::BLACK)
                    .premultiply()
                    .components;
                Some(DeviceOp::Shadow {
                    dx: v.x.round() as i32,
                    dy: v.y.round() as i32,
                    sx: std_dev.max(0.0) as f64 * scale * ax,
                    sy: std_dev.max(0.0) as f64 * scale * ay,
                    color: c,
                })
            }
            other => Some(DeviceOp::Colour(other)),
        })
        .collect()
}

/// How far the device-px list spreads ink, `[left, top, right, bottom]`, in
/// whole pixels.
pub(super) fn device_outsets(ops: &[DeviceOp]) -> [i32; 4] {
    let mut o = [0_i32; 4];
    for op in ops {
        match *op {
            DeviceOp::Blur { sx, sy } => {
                let (rx, ry) = (blur_reach(sx) as i32, blur_reach(sy) as i32);
                o[0] += rx;
                o[2] += rx;
                o[1] += ry;
                o[3] += ry;
            }
            DeviceOp::Shadow { dx, dy, sx, sy, .. } => {
                let (rx, ry) = (blur_reach(sx) as i32, blur_reach(sy) as i32);
                let shadow = [
                    o[0] + rx - dx,
                    o[1] + ry - dy,
                    o[2] + rx + dx,
                    o[3] + ry + dy,
                ];
                for (side, s) in o.iter_mut().zip(shadow) {
                    *side = (*side).max(s);
                }
            }
            DeviceOp::Colour(_) => {}
        }
    }
    o
}

/// How far the raster filters of `node_id`'s ancestors spread a change made
/// inside them, in device px (the largest side, summed over every ancestor
/// with one): what a damage rect for a change in their subtree is grown by.
/// `0.0` while no element has ever had such a filter
/// ([`PaintFeatures::raster_filters`](crate::PaintFeatures::raster_filters)), without a walk.
pub(crate) fn ancestor_reach(tree: &NodeTree, node_id: RawNodeId, scale: f64) -> f64 {
    chain_reach(tree, tree.get(node_id).and_then(|n| n.parent), scale)
}

/// [`ancestor_reach`] with `node_id`'s own filter counted: for a change of
/// what the box itself draws inside it, as its backdrop is.
pub(super) fn own_and_ancestor_reach(tree: &NodeTree, node_id: RawNodeId, scale: f64) -> f64 {
    chain_reach(tree, Some(node_id), scale)
}

/// The summed reach of the raster filters from `cur` up to the body.
fn chain_reach(tree: &NodeTree, mut cur: Option<RawNodeId>, scale: f64) -> f64 {
    if !tree.paint_features.raster_filters {
        return 0.0;
    }
    let mut total = 0.0;
    while let Some(id) = cur {
        let Some(n) = tree.get_live(id) else { break };
        if n.computed_style.has_raster_filter() {
            let (_, _, t) = super::compute_absolute_position_and_transform(tree, id, scale);
            let (ax, ay) = axis_scales(t);
            let o = list_outsets(&n.computed_style.filter);
            let side = o.iter().copied().fold(0.0_f32, f32::max) as f64;
            total += side * scale * ax.max(ay);
        }
        if id == tree.body_id {
            break;
        }
        cur = n.parent;
    }
    total
}

// ── The cull, grown ─────────────────────────────────────────────────────────

/// While alive, the window and the open clips paint culls against are grown
/// by `m` device px — what may be drawn outside them and still be blurred into
/// them — the clip-cull stack is a fresh one seeded with the grown top, and
/// the damage is the raster's own rect (which holds the damage grown by `m`).
/// Text drawn into the raster is still seen only where the frame's window
/// and clips let it be (`drawn_text::FrameCut`). Restored on drop.
struct CullScope {
    dirty: Option<Vec<Rect>>,
    viewport: Option<super::Viewport>,
    clips: Vec<Option<Rect>>,
    _cut: super::drawn_text::FrameCut,
}

impl CullScope {
    /// Grown by `m`, and the damage replaced by `canvas`: everything the
    /// raster covers is painted into it.
    fn enter(m: f64, canvas: Rect, scale: f64) -> Self {
        let cut = super::drawn_text::FrameCut::enter(super::drawn_text::cut_now(scale));
        let dirty = super::DIRTY_REGION.with(|d| d.replace(Some(vec![canvas])));
        let viewport = super::VIEWPORT.with(|v| {
            let saved = v.get();
            v.set(saved.map(|vp| super::Viewport {
                target: vp.target.inflate(m, m),
                cull: vp.cull.inflate(m, m),
            }));
            saved
        });
        let clips = super::CLIP_CULL.with(|c| {
            let mut c = c.borrow_mut();
            let saved = std::mem::take(&mut *c);
            if let Some(top) = saved.last().copied().flatten() {
                c.push(Some(top.inflate(m, m)));
            }
            saved
        });
        Self {
            dirty,
            viewport,
            clips,
            _cut: cut,
        }
    }
}

impl Drop for CullScope {
    fn drop(&mut self) {
        super::DIRTY_REGION.with(|d| *d.borrow_mut() = self.dirty.take());
        super::VIEWPORT.with(|v| v.set(self.viewport));
        super::CLIP_CULL.with(|c| *c.borrow_mut() = std::mem::take(&mut self.clips));
    }
}

/// The part of the device anything drawn now can show on: the open clips
/// and the window's cull rect, and the damage's bounds when `with_damage`,
/// intersected. `None` when none of them bounds it.
pub(super) fn visible_now(with_damage: bool) -> Option<Rect> {
    let mut v: Option<Rect> = None;
    let mut meet = |r: Rect| v = Some(v.map_or(r, |a| a.intersect(r)));
    if with_damage
        && let Some(u) = super::DIRTY_REGION.with(|d| {
            d.borrow().as_ref().map(|rects| {
                rects
                    .iter()
                    .copied()
                    .reduce(|a, b| a.union(b))
                    .unwrap_or(Rect::ZERO)
            })
        })
    {
        meet(u);
    }
    if let Some(c) = super::open_clip_cull() {
        meet(c);
    }
    if let Some(vp) = super::VIEWPORT.with(|vp| vp.get()) {
        meet(vp.cull);
    }
    v
}

/// The most pixels a filter raster may have; past it the box is painted
/// unfiltered (64 MB of RGBA).
pub(super) const MAX_RASTER_PIXELS: u64 = 16 * 1024 * 1024;

// ── Paint ───────────────────────────────────────────────────────────────────

/// Paint `node_id`, whose `filter` moves pixels, through its offscreen raster
/// (the module doc). Arguments as [`super::paint_node`]'s.
#[cfg(feature = "filter-raster")]
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_filtered(
    tree: &NodeTree,
    node_id: RawNodeId,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<super::Brush>,
    parent_transform: Affine,
) {
    use super::skia_painter::TinySkiaPainter;

    let Some(node) = tree.get(node_id) else {
        return;
    };
    let cs = &node.computed_style;
    let opacity = cs.opacity;
    if opacity <= 0.0 {
        tree.perf.bump(crate::perf::Counter::PaintNodesVisited);
        return;
    }
    // The box painted the ordinary way, without its filter; without its
    // `opacity` too when `drop_opacity`.
    let paint_plain = |painter: &mut dyn Painter,
                       font_cx: &mut parley::FontContext,
                       layout_cx: &mut parley::LayoutContext<super::Brush>,
                       drop_opacity: bool| {
        let prev = FILTERING.with(|f| f.replace(Some((node_id, drop_opacity))));
        super::paint_node(
            tree,
            node_id,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            parent_transform,
        );
        FILTERING.with(|f| f.set(prev));
    };

    let layout = &node.layout;
    let x = offset_x + layout.x as f64 * scale;
    let y = super::sticky_y(
        tree,
        node,
        offset_y + layout.y as f64 * scale,
        offset_y,
        scale,
    );
    let node_transform = super::compose_node_transform(node, x, y, scale, parent_transform);
    let ops = device_ops(&cs.filter, scale, node_transform);
    let [ol, ot, or, ob] = device_outsets(&ops);
    let m = ol.max(ot).max(or).max(ob).max(0) as f64;

    // What the box and its stacking context draw, filter reach included
    // (`layer_bounds` grows a filtered box by it), on the device.
    let local = super::opacity_layer_bounds(tree, node_id, scale, x, y);
    let content = (local != super::UNBOUNDED).then(|| node_transform.transform_rect_bbox(local));
    // What can show: the content where the clips and the window let it, and
    // within that what a partial repaint's damage asks for.
    let fallback = || {
        let (w, h) = (layout.width as f64 * scale, layout.height as f64 * scale);
        node_transform
            .transform_rect_bbox(Rect::new(x, y, x + w, y + h))
            .inflate(m, m)
    };
    let meet = |a: Option<Rect>, b: Option<Rect>| match (a, b) {
        (Some(a), Some(b)) => Some(a.intersect(b)),
        (a, b) => a.or(b),
    };
    let shows = meet(content, visible_now(false)).unwrap_or_else(fallback);
    let damage = super::DIRTY_REGION.with(|d| {
        d.borrow().as_ref().map(|rects| {
            rects
                .iter()
                .copied()
                .reduce(|a, b| a.union(b))
                .unwrap_or(Rect::ZERO)
        })
    });
    let shows_now = meet(Some(shows), damage).unwrap_or(shows);
    let empty = |r: Rect| !(r.width() > 0.0 && r.height() > 0.0);
    if empty(shows) || empty(shows_now) {
        tree.perf.bump(crate::perf::Counter::PaintNodesVisited);
        return;
    }
    // A raster: what shows, grown by what can be spread into it, on whole
    // pixels, and no larger than the content.
    let canvas_of = |r: Rect| {
        let mut c = r.inflate(m, m);
        if let Some(content) = content {
            c = c.intersect(content.inflate(1.0, 1.0));
        }
        c.expand()
    };
    let whole = canvas_of(shows);
    let shadows_only = opacity >= 1.0 && ops.iter().all(|op| matches!(op, DeviceOp::Shadow { .. }));
    let key = super::raster_cache::CacheKey {
        canvas: [whole.x0, whole.y0, whole.x1, whole.y1],
        origin: (x, y),
        transform: node_transform.as_coeffs(),
        scale,
        size: (layout.width, layout.height),
        list: cs.filter.clone(),
        shadows_only,
        tag: 0,
    };

    // Kept from an earlier paint, and nothing it was drawn from changed. The
    // text in it is shown again where it was drawn (`drawn_text`): the
    // subtree is not walked.
    let hit = super::raster_cache::lookup(tree, node, Kind::Filter, &key);
    if let Some((image, ix, iy)) = hit {
        tree.perf.bump(crate::perf::Counter::FilterCacheHits);
        if shadows_only {
            painter.draw_raster(&image, ix, iy, 1.0);
            paint_plain(painter, font_cx, layout_cx, false);
        } else {
            painter.draw_raster(&image, ix, iy, opacity.min(1.0));
        }
        return;
    }

    // The whole visible box is rasterised, and kept, unless a partial
    // repaint shows only a small part of it: then only that part, not kept
    // (a change inside a large blurred panel, a caret blinking in it).
    let part = canvas_of(shows_now);
    let keep = super::raster_cache::keeps_whole(whole.area(), part.area());
    let canvas = if keep { whole } else { part };
    let (cx0, cy0) = (canvas.x0 as i32, canvas.y0 as i32);
    let (cw, ch) = (
        canvas.width().max(0.0) as u32,
        canvas.height().max(0.0) as u32,
    );
    if cw == 0 || ch == 0 {
        tree.perf.bump(crate::perf::Counter::PaintNodesVisited);
        return;
    }
    if cw as u64 * ch as u64 > MAX_RASTER_PIXELS {
        paint_plain(painter, font_cx, layout_cx, false);
        return;
    }
    tree.perf.bump(crate::perf::Counter::FilterRasters);
    tree.perf.add(
        crate::perf::Counter::FilterRasterPixels,
        cw as u64 * ch as u64,
    );

    let mut raster = TinySkiaPainter::new(cw, ch);
    // Composited, as a layer is: grey text, as on the GPU (#2286 stage 3).
    raster.set_subpixel_text(false);
    // The text a kept raster shows, read again by each frame that reuses it.
    // Not for shadows alone: the box itself is painted again over them.
    let recording = (keep && !shadows_only).then(super::drawn_text::Recording::start);
    let cut_short = super::backdrop::CutShort::watch();
    let viewports = super::viewport_frames::ViewportInRaster::watch();
    {
        // For shadows alone the frame paints the box itself as well.
        let _copy = shadows_only.then(super::viewport_frames::SecondPaint::enter);
        let _cull = CullScope::enter(m, canvas, scale);
        let mut shifted = Shifted {
            inner: &mut raster,
            shift: Affine::translate((-(cx0 as f64), -(cy0 as f64))),
        };
        // The raster's layers go on the stack above the outer painter's: a
        // fixed box painted into it lifts none of those (#549).
        let _floor = super::FixedFloor::here();
        let mut tracking =
            super::ClipTrackingPainter::new(&mut shifted, super::INK_MARGIN_CSS_PX * scale);
        paint_plain(&mut tracking, font_cx, layout_cx, true);
    }
    // Not kept with a backdrop inside it left out (`backdrop::MAX_DEPTH`).
    let keep = !cut_short.finish() && keep;
    let has_viewport = viewports.finish();
    let texts = recording.map(super::drawn_text::Recording::finish);
    let mut pixels = raster.take_pixels();

    let image = if shadows_only {
        RasterImage {
            pixels: shadow_layer(&pixels, cw as usize, ch as usize, &ops).into(),
            width: cw,
            height: ch,
        }
    } else {
        apply(&mut pixels, cw as usize, ch as usize, &ops, Edge::Decal);
        RasterImage {
            pixels: pixels.into(),
            width: cw,
            height: ch,
        }
    };
    if shadows_only {
        painter.draw_raster(&image, cx0, cy0, 1.0);
        paint_plain(painter, font_cx, layout_cx, false);
    } else {
        painter.draw_raster(&image, cx0, cy0, opacity.min(1.0));
    }
    if keep {
        let kept = super::raster_cache::Kept {
            image,
            x: cx0,
            y: cy0,
            texts: texts.unwrap_or_default(),
            has_viewport,
        };
        super::raster_cache::store(tree, node_id, node, Kind::Filter, key, kept);
    }
}

/// Paint layered inline span `span_id` (#2869, `paints_in_own_entry`), whose
/// `filter` is not `none`, through an offscreen raster, as [`paint_filtered`]
/// paints a box: everything its entry draws, every line's fragment, is drawn
/// once into the raster by `plain` (its entry, painted again with
/// [`is_filtering`] answering `true`), the list applied to it, and the
/// result composited at the span's `opacity`. A list of `drop-shadow()`s
/// alone at full opacity draws only the shadows from the raster and the span
/// again over them with `painter`.
///
/// Unlike a box's, every function of the list is applied in the raster,
/// the colour ones too: a span has no box for the colour overlays to cover.
/// `extent` is what the span draws ([`super::text::layered_span_extent`]),
/// in the device space before `transform`. Nothing is cached: a span is in
/// no raster cache.
#[cfg(feature = "filter-raster")]
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_filtered_span(
    tree: &NodeTree,
    span_id: RawNodeId,
    list: &[FilterOp],
    opacity: f32,
    painter: &mut dyn Painter,
    scale: f64,
    transform: Affine,
    extent: Rect,
    plain: &mut dyn FnMut(&mut dyn Painter),
) {
    use super::skia_painter::TinySkiaPainter;

    // `plain` with the span's filter off, and its opacity too when `drop`.
    let mut plain_as = |painter: &mut dyn Painter, drop: bool| {
        let prev = FILTERING.with(|f| f.replace(Some((span_id, drop))));
        plain(painter);
        FILTERING.with(|f| f.set(prev));
    };
    let ops = device_ops(list, scale, transform);
    let [ol, ot, or, ob] = device_outsets(&ops);
    let m = ol.max(ot).max(or).max(ob).max(0) as f64;
    // What the span and its filter can draw, and of that what can show now.
    let content = transform.transform_rect_bbox(extent).inflate(m, m);
    let shows = visible_now(true).map_or(content, |v| v.intersect(content));
    if !(shows.width() > 0.0 && shows.height() > 0.0) {
        return;
    }
    let canvas = shows
        .inflate(m, m)
        .intersect(content.inflate(1.0, 1.0))
        .expand();
    let (cx0, cy0) = (canvas.x0 as i32, canvas.y0 as i32);
    let (cw, ch) = (
        canvas.width().max(0.0) as u32,
        canvas.height().max(0.0) as u32,
    );
    if cw == 0 || ch == 0 {
        return;
    }
    if cw as u64 * ch as u64 > MAX_RASTER_PIXELS {
        plain_as(painter, false);
        return;
    }
    tree.perf.bump(crate::perf::Counter::FilterRasters);
    tree.perf.add(
        crate::perf::Counter::FilterRasterPixels,
        cw as u64 * ch as u64,
    );
    let mut raster = TinySkiaPainter::new(cw, ch);
    // Composited, as a layer is: grey text, as on the GPU (#2286 stage 3).
    raster.set_subpixel_text(false);
    {
        let _cull = CullScope::enter(m, canvas, scale);
        let mut shifted = Shifted {
            inner: &mut raster,
            shift: Affine::translate((-(cx0 as f64), -(cy0 as f64))),
        };
        let _floor = super::FixedFloor::here();
        let mut tracking =
            super::ClipTrackingPainter::new(&mut shifted, super::INK_MARGIN_CSS_PX * scale);
        plain_as(&mut tracking, true);
    }
    let mut pixels = raster.take_pixels();
    let shadows_only = opacity >= 1.0 && ops.iter().all(|op| matches!(op, DeviceOp::Shadow { .. }));
    if shadows_only {
        let image = RasterImage {
            pixels: shadow_layer(&pixels, cw as usize, ch as usize, &ops).into(),
            width: cw,
            height: ch,
        };
        painter.draw_raster(&image, cx0, cy0, 1.0);
        plain_as(painter, false);
    } else {
        apply(&mut pixels, cw as usize, ch as usize, &ops, Edge::Decal);
        let image = RasterImage {
            pixels: pixels.into(),
            width: cw,
            height: ch,
        };
        painter.draw_raster(&image, cx0, cy0, opacity.min(1.0));
    }
}
