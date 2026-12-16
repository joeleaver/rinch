//! Clips whose coverage is exactly a rect of whole device pixels: 255 on it,
//! 0 outside it, with no anti-aliased fringe. The painter holds such a clip
//! as a full mask, with no bytes (#3660).
//!
//! The question is asked of the path tiny-skia rasterises, not of the shape
//! it came from (#3737): a `RoundedRect` whose radii are all 0, a `BezPath`
//! tracing four corners, and a rect turned by a right angle or flipped all
//! cover exactly what a `Rect` would.

#[cfg(debug_assertions)]
use tiny_skia::Mask;
use tiny_skia::{Path, PathSegment, Transform};

use super::device_rect::DeviceRect;

/// The most points a clip path may have and still be asked whether it is a
/// rect: more than a zero-radius rounded rect's (kurbo writes 17), few
/// enough that transforming a copy costs nothing next to a mask. A longer
/// path is a curve or an outline, never four corners, and gets a mask of
/// bytes without the copy.
const MAX_RECT_POINTS: usize = 32;

/// Past this tiny-skia fills nothing (`is_too_big_for_math`: a quarter of
/// `f32::MAX`), so a path reaching it covers no pixel at all, rect or not:
/// a mask of bytes, all 0, as the reference paints.
const TOO_BIG_TO_FILL: f32 = f32::MAX * 0.25;

/// The device rect a clip `path` drawn through `ts` covers *exactly*:
/// coverage 255 on every pixel of it and 0 on every pixel outside, clamped
/// to the `w` x `h` surface. `None` unless the transformed path is one
/// contour tracing the four corners of an axis-aligned rect
/// ([`traces_rect`]) whose edges all fall on whole pixels, or when nothing
/// of it is on the surface.
///
/// Such a rect has no anti-aliased fringe: tiny-skia's rasteriser covers a
/// pixel whose span lies inside the edges whole and one outside them not at
/// all, under either fill rule (a rect's boundary winds once around its
/// inside). The corners are read off `path` transformed by `ts`, which is
/// exactly what tiny-skia rasterises (it transforms a path and fills it
/// under identity), so a rect that only rounds to whole pixels is not one,
/// and neither is a rotation whose `cos` leaves a corner a hair off the
/// grid. A layout box at scale 1 is whole pixels; a fractional scale usually
/// is not, and gets a mask of bytes as before. Debug builds check every
/// answer the painter uses against the rasteriser ([`debug_assert_exact`]).
pub(super) fn whole_pixel_rect(path: &Path, ts: Transform, w: u32, h: u32) -> Option<DeviceRect> {
    if path.points().len() > MAX_RECT_POINTS {
        return None;
    }
    let device = path.clone().transform(ts)?;
    let b = device.bounds();
    let edges = [b.left(), b.top(), b.right(), b.bottom()];
    if edges
        .iter()
        .any(|e| !e.is_finite() || e.fract() != 0.0 || e.abs() > TOO_BIG_TO_FILL)
    {
        return None;
    }
    if !traces_rect(&device, edges) {
        return None;
    }
    let c = |v: f32, limit: u32| v.clamp(0.0, limit as f32) as u32;
    let r = DeviceRect {
        x0: c(b.left(), w),
        y0: c(b.top(), h),
        x1: c(b.right(), w),
        y1: c(b.bottom(), h),
    };
    (!r.is_empty()).then_some(r)
}

/// Whether `path` is the boundary of the rect `[left, top, right, bottom]`
/// (its bounds) and nothing else: one contour whose every point is one of the
/// four corners, visiting all four in turn along the rect's sides. A curve
/// counts only when it goes nowhere (every point of it where the contour
/// already is: kurbo's zero-radius corner arc). Anything else — a second
/// contour, a point on a side or inside, a diagonal, a side walked back on
/// itself — is not a rect, or not one this can vouch for. A point on a side
/// is refused on purpose, though the rect it traces is exact: no clip the
/// painter is given is drawn that way, and accepting it would mean walking
/// collinear runs for nothing.
fn traces_rect(path: &Path, [left, top, right, bottom]: [f32; 4]) -> bool {
    let corner = |(x, y): (f32, f32)| (x == left || x == right) && (y == top || y == bottom);
    // The contour's corners in order, each repeat of the one before dropped;
    // a fifth may be the first again, closing it.
    let mut verts = [(0.0f32, 0.0f32); 5];
    let mut n: usize = 0;
    let mut moved = false;
    for seg in path.segments() {
        let p = match seg {
            PathSegment::MoveTo(p) => {
                if moved {
                    return false; // a second contour
                }
                moved = true;
                p
            }
            PathSegment::LineTo(p) => p,
            PathSegment::QuadTo(c, p) => {
                let at = n.checked_sub(1).map(|i| verts[i]);
                if [c, p].iter().any(|q| Some((q.x, q.y)) != at) {
                    return false;
                }
                continue;
            }
            PathSegment::CubicTo(c1, c2, p) => {
                let at = n.checked_sub(1).map(|i| verts[i]);
                if [c1, c2, p].iter().any(|q| Some((q.x, q.y)) != at) {
                    return false;
                }
                continue;
            }
            PathSegment::Close => continue,
        };
        let p = (p.x, p.y);
        if !corner(p) {
            return false;
        }
        if n > 0 && verts[n - 1] == p {
            continue;
        }
        if n == verts.len() {
            return false;
        }
        verts[n] = p;
        n += 1;
    }
    if n == 5 && verts[4] == verts[0] {
        n = 4;
    }
    if n != 4 {
        return false;
    }
    let v = &verts[..4];
    let distinct = (0..4).all(|i| (i + 1..4).all(|j| v[i] != v[j]));
    // Each step moves along one axis: a side of the rect, never a diagonal.
    let along_sides = (0..4).all(|i| {
        let (a, b) = (v[i], v[(i + 1) % 4]);
        (a.0 != b.0) != (a.1 != b.1)
    });
    distinct && along_sides
}

/// Debug builds check a [`whole_pixel_rect`] answer `r` against the
/// rasteriser: `path` filled (by `fill_rule`) through `ts` onto a `w` x `h`
/// surface must be 255 just inside `r` and 0 just outside it. An axis-aligned
/// rect's coverage changes only across its edges, so it is sampled in a 4x4
/// window at each corner and at the middle of each edge: small scratch masks
/// at an origin, so a debug build's heap does not grow with the clip (the heap
/// tests run in debug, `text_paint_memory_1066_tests`).
#[cfg(debug_assertions)]
pub(super) fn debug_assert_exact(
    path: &Path,
    fill_rule: tiny_skia::FillRule,
    ts: Transform,
    r: DeviceRect,
    w: u32,
    h: u32,
) {
    let (mx, my) = ((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2);
    for cx in [r.x0, mx, r.x1] {
        for cy in [r.y0, my, r.y1] {
            if cx == mx && cy == my && r.x1 - r.x0 > 4 && r.y1 - r.y0 > 4 {
                continue; // the middle of the rect: no edge there
            }
            let window = DeviceRect {
                x0: cx.saturating_sub(2),
                y0: cy.saturating_sub(2),
                x1: (cx + 2).min(w),
                y1: (cy + 2).min(h),
            };
            if window.is_empty() {
                continue;
            }
            let (ww, wh) = (window.x1 - window.x0, window.y1 - window.y0);
            let mut m =
                Mask::new_at(window.x0 as i32, window.y0 as i32, ww, wh).expect("a scratch mask");
            m.set_pixmap_size(tiny_skia::IntSize::from_wh(w, h));
            m.fill_path(path, fill_rule, true, ts);
            let view = super::mask_view::MaskView::new(&m);
            for y in window.y0..window.y1 {
                for x in window.x0..window.x1 {
                    let inside = (r.x0..r.x1).contains(&x) && (r.y0..r.y1).contains(&y);
                    assert_eq!(
                        view.at(x as i64, y as i64),
                        if inside { 255 } else { 0 },
                        "push_clip: a whole-pixel rect clip {r:?} is not exact at ({x}, {y})"
                    );
                }
            }
        }
    }
}
