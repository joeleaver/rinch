//! Device-space bookkeeping: [`DeviceRect`], the conservative rects of
//! *where pixels may have been written*, and [`Touched`], the part of an
//! open layer anything was drawn into.

#[cfg(debug_assertions)]
use tiny_skia::Mask;
use tiny_skia::Transform;

use crate::paint::painter::PaintShape;

use super::TinySkiaPainter;

/// A half-open rectangle of whole device pixels, `[x0, x1) x [y0, y1)`.
///
/// The painter's bookkeeping unit for *where pixels may have been written*:
/// a clip mask's non-zero area, the part of a layer anything was drawn into.
/// It is always a conservative over-estimate — every rule that uses one is
/// "outside this rect nothing changed", never the converse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DeviceRect {
    pub(super) x0: u32,
    pub(super) y0: u32,
    pub(super) x1: u32,
    pub(super) y1: u32,
}

impl DeviceRect {
    pub(super) const EMPTY: DeviceRect = DeviceRect {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    };

    pub(super) fn full(w: u32, h: u32) -> Self {
        DeviceRect {
            x0: 0,
            y0: 0,
            x1: w,
            y1: h,
        }
    }

    pub(super) fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub(super) fn area(self) -> u64 {
        if self.is_empty() {
            0
        } else {
            (self.x1 - self.x0) as u64 * (self.y1 - self.y0) as u64
        }
    }

    pub(super) fn intersect(self, o: DeviceRect) -> DeviceRect {
        let r = DeviceRect {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        };
        if r.is_empty() { Self::EMPTY } else { r }
    }

    pub(super) fn union(self, o: DeviceRect) -> DeviceRect {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return self;
        }
        DeviceRect {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    /// The device pixels a local-space rect can touch under `ts`, padded by
    /// `pad` device pixels and clamped to a `w x h` surface. The padding is
    /// what covers anti-aliasing and nearest-neighbour rounding at the edges;
    /// it is applied in floating point before the cast, because `as` on a
    /// float saturates and adding to the result of one can overflow.
    ///
    /// A transform that produces a non-finite corner answers the whole
    /// surface: a guess narrower than the truth is the one wrong answer.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn from_local(
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        ts: Transform,
        pad: f32,
        w: u32,
        h: u32,
    ) -> DeviceRect {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (px, py) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let dx = ts.sx * px + ts.kx * py + ts.tx;
            let dy = ts.ky * px + ts.sy * py + ts.ty;
            min_x = min_x.min(dx);
            min_y = min_y.min(dy);
            max_x = max_x.max(dx);
            max_y = max_y.max(dy);
        }
        if !(min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite()) {
            return DeviceRect::full(w, h);
        }
        let c = |v: f32, limit: u32| -> u32 { (v as f64).clamp(0.0, limit as f64) as u32 };
        let r = DeviceRect {
            x0: c((min_x - pad).floor(), w),
            y0: c((min_y - pad).floor(), h),
            x1: c((max_x + pad).ceil(), w),
            y1: c((max_y + pad).ceil(), h),
        };
        if r.is_empty() { DeviceRect::EMPTY } else { r }
    }
}

/// The pixels `shape`, drawn through `ts` onto a `w` x `h` surface, covers
/// completely: anti-aliased coverage exactly 255 on each. `EMPTY` when there
/// is no such rect or the question cannot be answered cheaply.
///
/// Answers only for a `Rect` or `RoundedRect` under a transform that keeps it
/// axis-aligned (no rotation or skew); anything else is `EMPTY`, which only
/// costs the work it would have saved. A pixel `i` spans `[i, i + 1)`, so the
/// fully covered columns of an edge pair `a..b` are `ceil(a)..floor(b)`; one
/// more pixel is given up on each side as margin against the rasteriser's
/// fixed-point edges — except at an edge lying on or past the surface's own,
/// where there is no pixel beyond to be partly covered. A rounded rect
/// answers for its rect inset by its largest radius on every side, which lies
/// inside the rounded shape. Debug builds check every answer this is trusted
/// with against the rasteriser ([`debug_assert_full`]).
pub(super) fn full_coverage_rect(shape: &PaintShape, ts: Transform, w: u32, h: u32) -> DeviceRect {
    if ts.kx != 0.0 || ts.ky != 0.0 {
        return DeviceRect::EMPTY;
    }
    let (rect, inset) = match shape {
        PaintShape::Rect(rect) => (*rect, 0.0),
        PaintShape::RoundedRect(rr) => {
            let rad = rr.radii();
            let inset = rad
                .top_left
                .max(rad.top_right)
                .max(rad.bottom_right)
                .max(rad.bottom_left);
            (rr.rect(), inset)
        }
        _ => return DeviceRect::EMPTY,
    };
    let (x0, x1) = (rect.x0.min(rect.x1) + inset, rect.x0.max(rect.x1) - inset);
    let (y0, y1) = (rect.y0.min(rect.y1) + inset, rect.y0.max(rect.y1) - inset);
    let (sx, sy) = (ts.sx as f64, ts.sy as f64);
    let (tx, ty) = (ts.tx as f64, ts.ty as f64);
    let (dx0, dx1) = (sx * x0 + tx, sx * x1 + tx);
    let (dy0, dy1) = (sy * y0 + ty, sy * y1 + ty);
    let (dx0, dx1) = (dx0.min(dx1), dx0.max(dx1));
    let (dy0, dy1) = (dy0.min(dy1), dy0.max(dy1));
    if !(dx0.is_finite() && dx1.is_finite() && dy0.is_finite() && dy1.is_finite()) {
        return DeviceRect::EMPTY;
    }
    let lo = |v: f64| if v <= 0.0 { 0.0 } else { v.ceil() + 1.0 };
    let hi = |v: f64, limit: u32| {
        if v >= limit as f64 {
            limit as f64
        } else {
            v.floor() - 1.0
        }
    };
    let (ix0, ix1) = (lo(dx0), hi(dx1, w));
    let (iy0, iy1) = (lo(dy0), hi(dy1, h));
    if !(ix0 < ix1 && iy0 < iy1) {
        return DeviceRect::EMPTY;
    }
    DeviceRect {
        x0: ix0 as u32,
        y0: iy0 as u32,
        x1: ix1 as u32,
        y1: iy1 as u32,
    }
}

/// The device rect a clip of `shape` drawn through `ts` covers *exactly*
/// (#3660): coverage 255 on every pixel of it and 0 on every pixel outside,
/// clamped to the `w` x `h` surface. `None` unless `shape` is a `Rect` that
/// `ts` keeps axis-aligned and whose device edges all fall on whole pixels,
/// or when nothing of it is on the surface.
///
/// Such a rect has no anti-aliased fringe: tiny-skia's rasteriser covers a
/// pixel whose span lies inside the edges whole and one outside them not at
/// all. The edges are read off `path` transformed by `ts`, which is exactly
/// what tiny-skia rasterises (it transforms a path and fills it under
/// identity), so a rect that only rounds to whole pixels is not one. A
/// layout box at scale 1 is whole pixels; a fractional scale usually is not,
/// and gets a mask of bytes as before. Debug builds check every answer the
/// painter uses against the rasteriser ([`debug_assert_exact`]).
pub(super) fn whole_pixel_rect(
    shape: &PaintShape,
    path: &tiny_skia::Path,
    ts: Transform,
    w: u32,
    h: u32,
) -> Option<DeviceRect> {
    if !matches!(shape, PaintShape::Rect(_)) || ts.kx != 0.0 || ts.ky != 0.0 {
        return None;
    }
    let b = path.clone().transform(ts)?.bounds();
    let edges = [b.left(), b.top(), b.right(), b.bottom()];
    if edges.iter().any(|e| !e.is_finite() || e.fract() != 0.0) {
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

/// Debug builds check a [`whole_pixel_rect`] answer `r` against the
/// rasteriser: `path` filled (by `fill_rule`) through `ts` onto a `w` x `h`
/// surface must be 255 just inside `r` and 0 just outside it. An axis-aligned
/// rect's coverage changes only across its edges, so it is sampled in a 4x4
/// window at each corner and at the middle of each edge: small scratch masks
/// at an origin, so a debug build's heap does not grow with the clip (the heap
/// tests run in debug, `text_paint_memory_1066_tests`).
#[cfg(debug_assertions)]
pub(super) fn debug_assert_exact(
    path: &tiny_skia::Path,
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

/// Debug builds check a [`full_coverage_rect`] answer the painter is about to
/// rely on against the mask itself: every byte of `r` must be 255. Called with
/// a scratch fill of the path for a clip that is skipped, and with the
/// enclosing mask for an intersection that is skipped — so every debug test
/// in the workspace is an oracle for the claim. Nothing pooled or counted is
/// touched.
#[cfg(debug_assertions)]
pub(super) fn debug_assert_full(mask: &Mask, r: DeviceRect, what: &str) {
    let view = super::mask_view::MaskView::new(mask);
    for y in r.y0..r.y1 {
        if let Some((i, c)) = view.row(y, r.x0, r.x1).enumerate().find(|&(_, c)| c != 255) {
            panic!(
                "push_clip: {what} is not fully covered over {r:?}: coverage {c} at ({}, {y})",
                r.x0 as usize + i
            );
        }
    }
}

/// Whether `inner` lies inside `outer` (an empty `inner` lies inside anything).
pub(super) fn device_rect_within(inner: DeviceRect, outer: DeviceRect) -> bool {
    inner.is_empty()
        || (outer.x0 <= inner.x0
            && inner.x1 <= outer.x1
            && outer.y0 <= inner.y0
            && inner.y1 <= outer.y1)
}

/// Anti-aliased coverage can reach the pixel past a geometric edge, and a
/// nearest-sampled pixmap can round one pixel either way; two pixels covers
/// both with a pixel to spare. Bookkeeping only — no pixel depends on it.
pub(super) const DEVICE_PAD: f32 = 2.0;

/// How many separate rects [`Touched`] keeps.
pub(super) const TOUCHED_RECTS: usize = 4;

/// The device pixels drawn into an open layer so far: up to
/// [`TOUCHED_RECTS`] disjoint rects, each a conservative over-estimate, as
/// [`DeviceRect`] is.
///
/// One bounding rect is what the layer's pop composites and clears, and the
/// cost of both is its area. A layer whose content is in two places far apart
/// — a stacking context's group holding a `position: fixed` box drawn at the
/// other end of the window (#549) — had its whole bounding rect composited,
/// nearly all of it transparent. So a rect is kept apart from the others
/// while joining it to any of them would cover more new pixels than the
/// smaller of the two has; and joined to the one it grows least once all of
/// them are taken. Rects that overlap are always joined: each is composited
/// on its own, and an overlap composited twice would draw twice.
#[derive(Clone, Copy, Debug)]
pub(super) struct Touched {
    pub(super) rects: [DeviceRect; TOUCHED_RECTS],
    pub(super) len: usize,
}

impl Touched {
    pub(super) const EMPTY: Touched = Touched {
        rects: [DeviceRect::EMPTY; TOUCHED_RECTS],
        len: 0,
    };

    pub(super) fn one(r: DeviceRect) -> Self {
        let mut t = Self::EMPTY;
        if !r.is_empty() {
            t.rects[0] = r;
            t.len = 1;
        }
        t
    }

    pub(super) fn rects(&self) -> &[DeviceRect] {
        &self.rects[..self.len]
    }

    pub(super) fn bounds(&self) -> DeviceRect {
        self.rects()
            .iter()
            .fold(DeviceRect::EMPTY, |b, r| b.union(*r))
    }

    /// The pixels covered: the rects are disjoint.
    pub(super) fn area(&self) -> u64 {
        self.rects().iter().map(|r| r.area()).sum()
    }

    pub(super) fn remove(&mut self, i: usize) {
        self.len -= 1;
        self.rects[i] = self.rects[self.len];
    }

    /// Record that `r` may have been written.
    #[inline]
    pub(super) fn add(&mut self, r: DeviceRect) {
        self.add_at(r, 0);
    }

    pub(super) fn add_at(&mut self, r: DeviceRect, depth: u32) {
        if r.is_empty() || self.rects().iter().any(|e| device_rect_within(r, *e)) {
            return;
        }
        // A rect that overlaps one already kept, where joining the two would
        // cover more new pixels than the smaller has: only its parts outside
        // that one are added, while there is room for them. A fixed box drawn
        // just past its card's edge is the shape (#549), and the padding that
        // makes every rect conservative makes such neighbours overlap. Twice
        // at most, so a rect is cut a bounded number of times.
        if depth < 2
            && let Some(e) = self
                .rects()
                .iter()
                .copied()
                .find(|e| !e.intersect(r).is_empty())
        {
            let grown = e.union(r).area() - e.area();
            let own = r.area() - e.intersect(r).area();
            let pieces = outside(r, e);
            if grown - own > e.area().min(r.area())
                && self.len + pieces.iter().filter(|p| !p.is_empty()).count() <= TOUCHED_RECTS
            {
                for p in pieces {
                    self.add_at(p, depth + 1);
                }
                return;
            }
        }
        let mut r = r;
        loop {
            let mut joined = false;
            let mut i = 0;
            while i < self.len {
                let e = self.rects[i];
                let u = e.union(r);
                let waste = u.area().saturating_sub(e.area() + r.area());
                if !e.intersect(r).is_empty() || waste <= e.area().min(r.area()) {
                    r = u;
                    self.remove(i);
                    joined = true;
                } else {
                    i += 1;
                }
            }
            if joined {
                // `r` grew, and may now reach a rect it did not.
                continue;
            }
            if self.len < TOUCHED_RECTS {
                self.rects[self.len] = r;
                self.len += 1;
                return;
            }
            let cheapest = (0..self.len)
                .min_by_key(|&i| self.rects[i].union(r).area() - self.rects[i].area())
                .unwrap_or(0);
            r = r.union(self.rects[cheapest]);
            self.remove(cheapest);
        }
    }
}

/// The parts of `r` outside `e`, which it overlaps: the bands above and below
/// `e` across `r`'s width, and those left and right of it across their
/// shared rows. Disjoint, and each may be empty.
pub(super) fn outside(r: DeviceRect, e: DeviceRect) -> [DeviceRect; 4] {
    let (y0, y1) = (r.y0.max(e.y0), r.y1.min(e.y1));
    [
        DeviceRect { y1: e.y0, ..r },
        DeviceRect { y0: e.y1, ..r },
        DeviceRect {
            y0,
            y1,
            x1: e.x0,
            ..r
        },
        DeviceRect {
            y0,
            y1,
            x0: e.x1,
            ..r
        },
    ]
}

/// The `[a, b)` columns of row `y` of `dst` that lie inside `inner` (a
/// clip's fully covered rect, already intersected with `dst`); `(dst.x0,
/// dst.x0)` when the row misses it.
pub(super) fn inner_span(inner: DeviceRect, y: u32, dst: DeviceRect) -> (u32, u32) {
    if inner.is_empty() || y < inner.y0 || y >= inner.y1 {
        (dst.x0, dst.x0)
    } else {
        (inner.x0, inner.x1)
    }
}

impl TinySkiaPainter {
    // ── Bookkeeping ────────────────────────────────────────────────────

    pub(super) fn surface_rect(&self) -> DeviceRect {
        DeviceRect::full(self.pixmap.width(), self.pixmap.height())
    }

    /// Record that `r` may have been written, if a layer is open. Narrowed to
    /// the clip in force, since a masked draw writes nothing outside it.
    #[inline]
    pub(super) fn touch(&mut self, r: DeviceRect) {
        if let Some(t) = self.touched.as_mut() {
            let r = match &self.clip_mask {
                Some(m) => r.intersect(m.bounds),
                None => r,
            };
            t.add(r);
        }
    }

    pub(super) fn touch_all(&mut self) {
        let full = self.surface_rect();
        if let Some(t) = self.touched.as_mut() {
            *t = Touched::one(full);
        }
    }

    pub(super) fn touch_local(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, ts: Transform) {
        if self.touched.is_none() {
            return;
        }
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        let r = DeviceRect::from_local(x0, y0, x1, y1, ts, DEVICE_PAD, w, h);
        self.touch(r);
    }
}
