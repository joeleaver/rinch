//! The geometry routing tests a draw by: rect overlap and containment,
//! whole-pixel rects and clips, a shape's coverage over a split region, and
//! an open entry's bounds and replay.

use peniko::kurbo::{Affine, Rect};
use peniko::{Color, Fill};
use vello::Scene;

use super::{Open, SliceCoverage};
use crate::paint::painter::{BlendMode, PaintShape};
use crate::paint::vello_painter::shape_bounds;

/// The coverage of `shape` (drawn with `transform`) over R: a rect when the
/// shape is a rect on whole device pixels, else a mask scene with the shape
/// filled white.
pub(super) fn shape_coverage(transform: Affine, shape: &PaintShape, r: Rect) -> SliceCoverage {
    let rect = match shape {
        PaintShape::Rect(rect) => whole_pixel_rect(transform, *rect),
        _ => None,
    };
    match rect {
        Some(a) => SliceCoverage::Rect(rect_u32(a.intersect(r))),
        None => {
            let mut mask = Scene::new();
            let white = peniko::Brush::Solid(Color::WHITE);
            crate::paint::vello_painter::fill_into(
                &mut mask,
                Fill::NonZero,
                transform,
                &white,
                shape,
            );
            SliceCoverage::Mask(Box::new(mask))
        }
    }
}

/// Whether two rects share any area.
pub(super) fn overlaps(a: Rect, b: Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

pub(super) fn contains(outer: Rect, inner: Rect) -> bool {
    inner.x0 >= outer.x0 && inner.y0 >= outer.y0 && inner.x1 <= outer.x1 && inner.y1 <= outer.y1
}

/// Rotation- and skew-free, with positive scales.
pub(super) fn axis_aligned(t: Affine) -> bool {
    let [a, b, c, d, e, f] = t.as_coeffs();
    b == 0.0 && c == 0.0 && a > 0.0 && d > 0.0 && e.is_finite() && f.is_finite()
}

pub(super) fn rect_u32(r: Rect) -> [u32; 4] {
    if r.width() > 0.0 && r.height() > 0.0 {
        [r.x0 as u32, r.y0 as u32, r.x1 as u32, r.y1 as u32]
    } else {
        [0; 4]
    }
}

/// A clip that is a rect on whole pixels: its device rect.
pub(super) fn whole_pixel_clip_rect(o: &Open) -> Option<Rect> {
    match o {
        Open::Clip {
            transform,
            shape: PaintShape::Rect(rect),
            ..
        } => whole_pixel_rect(*transform, *rect),
        _ => None,
    }
}

/// An open entry whose coverage is 0 or 1 everywhere: a whole-pixel rect
/// clip, or a layer that is not a clip at all (a normal layer at opacity 1,
/// the only kind a split allows open).
pub(super) fn whole_pixel_clip(o: &Open) -> bool {
    match o {
        Open::Clip { .. } => whole_pixel_clip_rect(o).is_some(),
        _ => true,
    }
}

fn whole(v: f64) -> bool {
    v.fract() == 0.0
}

/// `r` under an axis-aligned `t`, if all four edges land on whole pixels.
pub(super) fn whole_pixel_rect(t: Affine, r: Rect) -> Option<Rect> {
    if !axis_aligned(t) {
        return None;
    }
    let m = t.transform_rect_bbox(r);
    (whole(m.x0) && whole(m.y0) && whole(m.x1) && whole(m.y1)).then_some(m)
}

/// `b` grown one pixel left when its left edge is fractional: Vello's
/// antialiasing of such an edge may reach the pixel left of the shape's
/// bounds (#1894 review), so routing treats that pixel as touched. A
/// whole-pixel left edge is not grown: two surfaces side by side at whole
/// pixels then touch without overlapping (#1899 review: the growth refused
/// the second and made every frame a partial repaint).
pub(super) fn spill(b: Rect) -> Rect {
    if b.x0.fract() == 0.0 {
        b
    } else {
        Rect::new(b.x0 - 1.0, b.y0, b.x1, b.y1)
    }
}

/// The device bounds of an open entry.
pub(super) fn open_bounds(entry: &Open) -> Rect {
    match entry {
        Open::Clip {
            transform, shape, ..
        } => shape_bounds(*transform, shape),
        Open::Layer {
            transform, bounds, ..
        }
        | Open::Isolated {
            transform, bounds, ..
        } => shape_bounds(*transform, bounds),
    }
}

pub(crate) fn push_open(scene: &mut Scene, entry: &Open) {
    use crate::paint::vello_painter::{push_clip_into, push_layer_into};
    match entry {
        Open::Clip {
            fill,
            transform,
            shape,
            ..
        } => push_clip_into(scene, *fill, *transform, shape),
        Open::Layer {
            blend,
            opacity,
            transform,
            bounds,
        } => push_layer_into(scene, *blend, *opacity, *transform, bounds),
        Open::Isolated {
            opacity,
            transform,
            bounds,
        } => push_layer_into(scene, BlendMode::Normal, *opacity, *transform, bounds),
    }
}
