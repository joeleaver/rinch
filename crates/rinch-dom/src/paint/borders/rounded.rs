//! Rounded borders: per-side arcs, the ring split by corners, the per-side
//! arc paths, and the ring and inner-edge geometry the border paths share.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, BezPath, Cap, Point, Rect, Shape, Vec2};

use super::bevel;
use super::outline::make_border_stroke;
use super::punched;
use super::ring_split::{side_quad, side_region, split_ring, stairs};
use super::straight::{DASH_SIDES, blink_cuts};
use crate::computed_style::BorderStyleValue;
use crate::paint::border_dashes::{self, Dash};
use crate::paint::painter::Painter;
use crate::paint::radii::BorderRadii;

/// Paint per-side borders as arcs along a rounded rect.
///
/// Each CSS side owns the straight segment plus half of each adjacent corner arc.
/// This correctly renders spinners (border-radius: 50% with only one side colored).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_borders_arc_per_side(
    painter: &mut dyn Painter,
    sides: &[(f32, Option<AlphaColor<Srgb>>, BorderStyleValue); 4],
    _scale: f64,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radii: BorderRadii,
    bw: f64,
    transform: Affine,
) {
    let half = bw * 0.5;
    // Stroke centerline rect
    let ix = x + half;
    let iy = y + half;
    let iw = w - bw;
    let ih = h - bw;

    // Inset radii for stroke centerline (can't go negative), per axis (#977).
    let centre = radii.inner(half, half, half, half);

    // Build arc paths for each side
    let paths = build_per_side_arc_paths(
        ix,
        iy,
        iw,
        ih,
        centre.top_left,
        centre.top_right,
        centre.bottom_right,
        centre.bottom_left,
    );

    // sides: [top, right, bottom, left]. The caller never routes a
    // groove/ridge side here (it falls back to the straight-line path, which
    // can express a two-tone split and this arc path cannot); inset/outset
    // resolve to their one whole-side shade.
    const SIDE_ORDER: [bevel::Side; 4] = [
        bevel::Side::Top,
        bevel::Side::Right,
        bevel::Side::Bottom,
        bevel::Side::Left,
    ];
    // Where the transform only translates, the solid and 3D sides fill the
    // border ring, each under the part of the box that is its side (#2375),
    // one clip per colour. The parts tile the box and meet on each corner's
    // diagonal, a staircase on the device grid as Blink's aliased side clip
    // is: each pixel there is one side's whole, so its coverage is the
    // ring's and the side's colour. Under any other transform (a spinning
    // loader, every frame) no staircase can follow the device grid, so those
    // sides are the cheaper butt-capped strokes of their half-arcs below,
    // which meet on the diagonal with a light anti-aliased seam. Round caps
    // there covered the diagonal's edge pixels twice.
    let [ta, tb, tc, td, ..] = transform.as_coeffs();
    let translates = (ta, tb, tc, td) == (1.0, 0.0, 0.0, 1.0);
    let filled = |style| {
        translates
            && matches!(
                style,
                BorderStyleValue::Solid | BorderStyleValue::Inset | BorderStyleValue::Outset
            )
    };
    let outer = Rect::new(x, y, x + w, y + h);
    // Each filled side's colour, `None` for a side drawn below, absent, or
    // fully transparent (which paints nothing, so costs nothing).
    let colours: [Option<AlphaColor<Srgb>>; 4] = std::array::from_fn(|i| {
        let (_, color, style) = sides[i];
        let bc = color.filter(|c| filled(style) && c.components[3] > 0.0)?;
        Some(match style {
            BorderStyleValue::Inset | BorderStyleValue::Outset => {
                bevel::inset_or_outset(matches!(style, BorderStyleValue::Inset), SIDE_ORDER[i], bc)
            }
            _ => bc,
        })
    });
    if colours.iter().any(Option::is_some)
        && !paint_ring_by_corners(painter, colours, outer, radii, bw, transform)
    {
        // The corners overlap (a circle, a pill): each colour fills the ring
        // under its sides' whole parts of the box.
        let mut fills: Vec<(AlphaColor<Srgb>, BezPath, usize)> = Vec::new();
        for (i, colour) in colours.iter().enumerate() {
            let Some(resolved) = *colour else { continue };
            let part = side_region(outer, SIDE_ORDER[i], radii, bw, transform);
            match fills.iter_mut().find(|f| f.0 == resolved) {
                Some(f) => {
                    f.1.extend(part);
                    f.2 += 1;
                }
                None => fills.push((resolved, part, 1)),
            }
        }
        let ring = border_ring(outer, radii, [bw; 4]);
        for (color, part, count) in fills {
            // A colour on all four sides needs no clip.
            let clipped = count < 4;
            if clipped {
                painter.push_clip(Fill::NonZero, transform, &part.into());
            }
            painter.fill_color(Fill::NonZero, transform, color, &ring.clone().into());
            if clipped {
                painter.pop_layer();
            }
        }
    }

    for (i, path) in paths.iter().enumerate() {
        let (_, color, style) = sides[i];
        if matches!(style, BorderStyleValue::None | BorderStyleValue::Hidden) || filled(style) {
            continue;
        }
        if let Some(bc) = color {
            let resolved = match style {
                BorderStyleValue::Inset | BorderStyleValue::Outset => bevel::inset_or_outset(
                    matches!(style, BorderStyleValue::Inset),
                    SIDE_ORDER[i],
                    bc,
                ),
                _ => bc,
            };
            if let Some(dash) = Dash::of(style) {
                // Chrome strokes the whole dashed centre line for each such
                // side, clipped to that side's part of the ring.
                let outer = Rect::new(x, y, x + w, y + h);
                let centre_line =
                    border_dashes::centre_line(Rect::new(ix, iy, ix + iw, iy + ih), centre);
                let ring = border_ring(outer, radii, [bw; 4]);
                if !inner_edge_arcs(radii, [bw; 4])[i] {
                    // No arc on this side's inner edge: straight, under the
                    // outer clip, cut where its neighbours differ.
                    let edges = border_dashes::BoxEdges {
                        rect: outer,
                        widths: [bw; 4],
                    };
                    let cuts = blink_cuts(sides, &[bw; 4], &[true; 4], &edges, i);
                    let mut path = BezPath::new();
                    border_dashes::straight_side(&mut path, &edges, DASH_SIDES[i], dash, &cuts);
                    painter.push_clip(Fill::NonZero, transform, &ring.into());
                    painter.fill_color(Fill::NonZero, transform, resolved, &path.into());
                    painter.pop_layer();
                    continue;
                }
                let clip = side_quad(outer, SIDE_ORDER[i]);
                border_dashes::paint_rounded(
                    painter,
                    transform,
                    resolved,
                    &centre_line,
                    &ring,
                    Some(&clip),
                    bw,
                    bw,
                    dash,
                );
                continue;
            }
            let stroke = make_border_stroke(bw, style).with_caps(Cap::Butt);
            painter.stroke_color(&stroke, transform, resolved, &path.clone().into());
        }
    }
}

/// The ring of a rounded border whose sides share a width `bw`, in each
/// side's colour (`colours`, top, right, bottom, left; `None` paints
/// nothing), where `transform` only translates (#2375, review of #2606).
///
/// Each corner gets a square on the device grid, the corner's larger radius
/// or the width plus 2 px: inside it is the corner's piece of the ring (the
/// border box's corner less the padding box's), outside it the ring is four
/// straight bands. A corner whose two sides share a colour is its piece; one
/// where they differ is split on the diagonal by a staircase on the device
/// grid ([`stairs`]), so each pixel there is one side's whole, as Blink's
/// aliased side clip splits it. The split is geometry, not a clip: each half
/// is one path of the piece's two outlines, their curves split where the
/// staircase crosses them ([`split_ring`]). Every cut is on the device grid,
/// so the pieces and bands tile the ring, and each colour is one fill. Clipping each colour by its sides' whole parts of the box cost
/// 400 clips and 0.9M mask px a frame for 200 cards with one coloured side
/// (review of #2606).
///
/// `false`, painting nothing, when the squares of two corners would overlap
/// (a circle or a pill).
fn paint_ring_by_corners(
    painter: &mut dyn Painter,
    colours: [Option<AlphaColor<Srgb>>; 4],
    outer: Rect,
    radii: BorderRadii,
    bw: f64,
    transform: Affine,
) -> bool {
    let [.., tx, ty] = transform.as_coeffs();
    let Rect { x0, y0, x1, y1 } = outer;
    let inner_radii = radii.inner(bw, bw, bw, bw);
    // top-left, top-right, bottom-right, bottom-left: the box's corner, the
    // way in on each axis, the outer and inner radii, and the two sides
    // (the horizontal one, the vertical one).
    let corners = [
        (
            Point::new(x0, y0),
            (1.0, 1.0),
            radii.top_left,
            inner_radii.top_left,
            (0, 3),
        ),
        (
            Point::new(x1, y0),
            (-1.0, 1.0),
            radii.top_right,
            inner_radii.top_right,
            (0, 1),
        ),
        (
            Point::new(x1, y1),
            (-1.0, -1.0),
            radii.bottom_right,
            inner_radii.bottom_right,
            (2, 1),
        ),
        (
            Point::new(x0, y1),
            (1.0, -1.0),
            radii.bottom_left,
            inner_radii.bottom_left,
            (2, 3),
        ),
    ];
    // Each square's inner corner, on the device grid.
    let ends: [Point; 4] = std::array::from_fn(|k| {
        let (p, (sx, sy), r, ..) = corners[k];
        let c = r.x.max(r.y).max(bw) + 2.0;
        let snap = |v: f64, t: f64, s: f64| {
            if s > 0.0 {
                (v + t + c).ceil() - t
            } else {
                (v + t - c).floor() - t
            }
        };
        Point::new(snap(p.x, tx, sx), snap(p.y, ty, sy))
    });
    let [tl, tr, br, bl] = ends;
    if tl.x > tr.x || bl.x > br.x || tl.y > bl.y || tr.y > br.y {
        return false;
    }
    // One path per colour.
    let mut paths: Vec<(AlphaColor<Srgb>, BezPath)> = Vec::new();
    let mut add = |side: usize, els: &mut dyn Iterator<Item = peniko::kurbo::PathEl>| {
        let Some(c) = colours[side] else { return };
        let i = match paths.iter().position(|p| p.0 == c) {
            Some(i) => i,
            None => {
                paths.push((c, BezPath::new()));
                paths.len() - 1
            }
        };
        paths[i].1.extend(els);
    };
    // The straight runs.
    let bands = [
        Rect::new(tl.x, y0, tr.x, y0 + bw),
        Rect::new(x1 - bw, tr.y, x1, br.y),
        Rect::new(bl.x, y1 - bw, br.x, y1),
        Rect::new(x0, tl.y, x0 + bw, bl.y),
    ];
    for (side, band) in bands.into_iter().enumerate() {
        if band.width() > 0.0 && band.height() > 0.0 {
            add(side, &mut band.path_elements(0.1));
        }
    }
    let offset = Vec2::new(tx, ty);
    for (k, &(p, (sx, sy), r, ir, (hs, vs))) in corners.iter().enumerate() {
        let (h, v) = (colours[hs], colours[vs]);
        if h.is_none() && v.is_none() {
            continue;
        }
        let end = ends[k];
        // The corner's piece of the ring: the square with the corner's outer
        // radius, less its part inside the padding box.
        let only = |c: Vec2| {
            let mut z = [Vec2::ZERO; 4];
            z[k] = c;
            BorderRadii::new(z[0], z[1], z[2], z[3])
        };
        let square = Rect::from_points(p, end);
        let outline = only(r).path(square);
        let hole = Rect::from_points(p + Vec2::new(sx * bw, sy * bw), end);
        let hole = (hole.width() > 0.0 && hole.height() > 0.0).then(|| only(ir).path(hole));
        if h == v {
            let piece = match &hole {
                Some(hole) => punched(outline, hole),
                None => outline,
            };
            add(hs, &mut piece.into_iter());
            continue;
        }
        // The square split on its diagonal, in the corner's own frame
        // (`u` across, `v` down, from the corner): the horizontal side is
        // above the staircase, the vertical side below it.
        let (du, dv) = ((end.x - p.x).abs(), (end.y - p.y).abs());
        let d = du.min(dv);
        let at = |u: f64, v: f64| Point::new(p.x + sx * u, p.y + sy * v);
        // Past the padding box's corner (its radius in from the width) the
        // diagonal is inside the hole, so the staircase stops there: its
        // steps cost the scan converter two edges each.
        let deep = if hole.is_some() {
            d.min((bw + ir.x.max(ir.y)).ceil() + 1.0)
        } else {
            d
        };
        let mut steps = stairs(p + offset, at(deep, deep) + offset);
        for q in &mut steps {
            *q -= offset;
        }
        // The divider: the staircase, then straight on to the square's far
        // edge. It crosses each convex outline once on the way in and ends
        // on its edge.
        let mut divider = steps;
        divider.push(at(d, dv));
        // Whether `q` is inside the outline whose corner is `inset` in and
        // rounded by `rad`: past the inset, and inside the corner's ellipse
        // where it is round.
        let inside = |inset: f64, rad: Vec2| {
            move |q: Point| {
                let (u, v) = (sx * (q.x - p.x) - inset, sy * (q.y - p.y) - inset);
                if u < 0.0 || v < 0.0 {
                    return false;
                }
                if rad.x <= 0.0 || rad.y <= 0.0 || u >= rad.x || v >= rad.y {
                    return true;
                }
                let (a, b) = ((u - rad.x) / rad.x, (v - rad.y) / rad.y);
                a * a + b * b <= 1.0
            }
        };
        let keep = at(du - 0.5, if hole.is_some() { bw * 0.5 } else { 0.5 });
        if let Some((upper, lower)) = split_ring(
            (&outline, inside(0.0, r)),
            hole.as_ref().map(|h| (h, inside(bw, ir))),
            &divider,
            keep,
        ) {
            add(hs, &mut upper.into_iter());
            add(vs, &mut lower.into_iter());
        }
    }
    for (c, path) in paths {
        painter.fill_color(Fill::NonZero, transform, c, &path.into());
    }
    true
}

/// Build BezPath for each side of a rounded rect.
///
/// Each side includes: second half of the preceding corner arc + straight segment
/// + first half of the following corner arc. Corner arcs are split at t=0.5
///   using De Casteljau subdivision. Each corner is a quarter ellipse with its
///   own horizontal (`x`) and vertical (`y`) radius (#977).
#[allow(clippy::too_many_arguments)]
fn build_per_side_arc_paths(
    ix: f64,
    iy: f64,
    iw: f64,
    ih: f64,
    tl: Vec2,
    tr: Vec2,
    br: Vec2,
    bl: Vec2,
) -> [BezPath; 4] {
    // κ for quarter-ellipse cubic Bézier approximation
    const K: f64 = 0.5522847498;

    // Corner arc endpoints and control points.
    // TL: from (ix, iy+tl.y) to (ix+tl.x, iy)  [left→top, counterclockwise around corner]
    let tl_p0 = Point::new(ix, iy + tl.y);
    let tl_p1 = Point::new(ix, iy + tl.y - tl.y * K);
    let tl_p2 = Point::new(ix + tl.x - tl.x * K, iy);
    let tl_p3 = Point::new(ix + tl.x, iy);

    // TR: from (ix+iw-tr.x, iy) to (ix+iw, iy+tr.y)  [top→right]
    let tr_p0 = Point::new(ix + iw - tr.x, iy);
    let tr_p1 = Point::new(ix + iw - tr.x + tr.x * K, iy);
    let tr_p2 = Point::new(ix + iw, iy + tr.y - tr.y * K);
    let tr_p3 = Point::new(ix + iw, iy + tr.y);

    // BR: from (ix+iw, iy+ih-br.y) to (ix+iw-br.x, iy+ih)  [right→bottom]
    let br_p0 = Point::new(ix + iw, iy + ih - br.y);
    let br_p1 = Point::new(ix + iw, iy + ih - br.y + br.y * K);
    let br_p2 = Point::new(ix + iw - br.x + br.x * K, iy + ih);
    let br_p3 = Point::new(ix + iw - br.x, iy + ih);

    // BL: from (ix+bl.x, iy+ih) to (ix, iy+ih-bl.y)  [bottom→left]
    let bl_p0 = Point::new(ix + bl.x, iy + ih);
    let bl_p1 = Point::new(ix + bl.x - bl.x * K, iy + ih);
    let bl_p2 = Point::new(ix, iy + ih - bl.y + bl.y * K);
    let bl_p3 = Point::new(ix, iy + ih - bl.y);
    // A corner is drawn when it is rounded at all (a square one is `ZERO`).
    let (tl, tr, br, bl) = (
        tl.x.max(tl.y),
        tr.x.max(tr.y),
        br.x.max(br.y),
        bl.x.max(bl.y),
    );

    // Split each corner arc at t=0.5
    let (tl_first, tl_second) = split_cubic_half(tl_p0, tl_p1, tl_p2, tl_p3);
    let (tr_first, tr_second) = split_cubic_half(tr_p0, tr_p1, tr_p2, tr_p3);
    let (br_first, br_second) = split_cubic_half(br_p0, br_p1, br_p2, br_p3);
    let (bl_first, bl_second) = split_cubic_half(bl_p0, bl_p1, bl_p2, bl_p3);

    // Top: second half of TL arc + top straight + first half of TR arc
    let mut top = BezPath::new();
    top.move_to(tl_second.0);
    if tl > 0.01 {
        top.curve_to(tl_second.1, tl_second.2, tl_second.3);
    }
    top.line_to(tr_first.0);
    if tr > 0.01 {
        top.curve_to(tr_first.1, tr_first.2, tr_first.3);
    }

    // Right: second half of TR arc + right straight + first half of BR arc
    let mut right = BezPath::new();
    right.move_to(tr_second.0);
    if tr > 0.01 {
        right.curve_to(tr_second.1, tr_second.2, tr_second.3);
    }
    right.line_to(br_first.0);
    if br > 0.01 {
        right.curve_to(br_first.1, br_first.2, br_first.3);
    }

    // Bottom: second half of BR arc + bottom straight + first half of BL arc
    let mut bottom = BezPath::new();
    bottom.move_to(br_second.0);
    if br > 0.01 {
        bottom.curve_to(br_second.1, br_second.2, br_second.3);
    }
    bottom.line_to(bl_first.0);
    if bl > 0.01 {
        bottom.curve_to(bl_first.1, bl_first.2, bl_first.3);
    }

    // Left: second half of BL arc + left straight + first half of TL arc
    let mut left = BezPath::new();
    left.move_to(bl_second.0);
    if bl > 0.01 {
        left.curve_to(bl_second.1, bl_second.2, bl_second.3);
    }
    left.line_to(tl_first.0);
    if tl > 0.01 {
        left.curve_to(tl_first.1, tl_first.2, tl_first.3);
    }

    [top, right, bottom, left]
}

type CubicPoints = (Point, Point, Point, Point);

/// Split a cubic Bézier at t=0.5 using De Casteljau's algorithm.
fn split_cubic_half(p0: Point, p1: Point, p2: Point, p3: Point) -> (CubicPoints, CubicPoints) {
    let m01 = midpt(p0, p1);
    let m12 = midpt(p1, p2);
    let m23 = midpt(p2, p3);
    let m012 = midpt(m01, m12);
    let m123 = midpt(m12, m23);
    let mid = midpt(m012, m123);
    ((p0, m01, m012, mid), (mid, m123, m23, p3))
}

fn midpt(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)
}

/// [`bevel::Side`] in `[top, right, bottom, left]` order.
pub(super) const ARC_SIDES: [bevel::Side; 4] = [
    bevel::Side::Top,
    bevel::Side::Right,
    bevel::Side::Bottom,
    bevel::Side::Left,
];

/// Per side, top, right, bottom, left: whether the padding box is rounded at
/// either of that side's corners (Blink's `BorderWillArcInnerEdge`). A
/// dashed or dotted side whose inner edge has no arc is drawn straight, as
/// Blink draws it, even when its outer corners are rounded (a radius no
/// larger than the border width).
pub(super) fn inner_edge_arcs(radii: BorderRadii, widths: [f64; 4]) -> [bool; 4] {
    let [t, r, b, l] = widths;
    let inner = radii.inner(t, r, b, l);
    let arcs = |c: Vec2| c.x > 0.0 && c.y > 0.0;
    let (tl, tr, br, bl) = (
        arcs(inner.top_left),
        arcs(inner.top_right),
        arcs(inner.bottom_right),
        arcs(inner.bottom_left),
    );
    [tl || tr, tr || br, br || bl, bl || tl]
}

/// The ring a border covers, the border box less the padding box, for a
/// clip: `widths` top, right, bottom, left.
pub(super) fn border_ring(outer: Rect, radii: BorderRadii, widths: [f64; 4]) -> BezPath {
    let [t, r, b, l] = widths;
    let ring = radii.path(outer);
    let inner = Rect::new(outer.x0 + l, outer.y0 + t, outer.x1 - r, outer.y1 - b);
    if inner.width() > 0.0 && inner.height() > 0.0 {
        punched(ring, &radii.inner(t, r, b, l).path(inner))
    } else {
        ring
    }
}
