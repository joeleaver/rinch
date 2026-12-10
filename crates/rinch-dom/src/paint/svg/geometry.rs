//! SVG shape geometry and the attributes it is read from: shapes, `transform`,
//! `viewBox` and `preserveAspectRatio`.

use peniko::kurbo::{Affine, BezPath, Circle, Ellipse, Line, Rect, RoundedRect, Shape};

use crate::computed_style::{DimensionValue, LengthPercentageAutoValue, LengthPercentageValue};
use crate::node::Node;
use crate::paint::painter::PaintShape;

/// `shape` as a path, for transforming it into device space.
pub(super) fn shape_path(shape: &PaintShape) -> BezPath {
    const TOLERANCE: f64 = 0.01;
    match shape {
        PaintShape::BezPath(p) => p.clone(),
        PaintShape::Rect(r) => r.to_path(TOLERANCE),
        PaintShape::RoundedRect(r) => r.to_path(TOLERANCE),
        PaintShape::Circle(c) => c.to_path(TOLERANCE),
        PaintShape::Line(l) => l.to_path(TOLERANCE),
    }
}

/// A numeric attribute that is no property (`x1`, `pathLength`, …); `None`
/// when absent or not a number.
pub(super) fn num_attr(node: &Node, name: &str) -> Option<f64> {
    node.attributes()
        .get(name)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

/// SVG 2's `auto` rule for a pair of radii: an `auto` one takes the other's
/// value; both `auto` is `0`.
pub(super) fn resolve_radii(rx: Option<f64>, ry: Option<f64>) -> (f64, f64) {
    match (rx, ry) {
        (Some(rx), Some(ry)) => (rx, ry),
        (Some(r), None) | (None, Some(r)) => (r, r),
        (None, None) => (0.0, 0.0),
    }
}

/// The size of an `<svg>`'s viewport in its user units (its viewBox), which
/// a percentage geometry or stroke length is of.
#[derive(Clone, Copy, Debug)]
pub(in crate::paint) struct ViewportSize {
    pub width: f64,
    pub height: f64,
}

impl ViewportSize {
    /// The normalized diagonal, `sqrt((w² + h²) / 2)`, which a length of no
    /// direction (`r`, a stroke's width and dashes) is a percentage of.
    pub(super) fn diagonal(self) -> f64 {
        ((self.width * self.width + self.height * self.height) / 2.0).sqrt()
    }

    fn x(self, lp: &LengthPercentageValue) -> f64 {
        lp.resolve(self.width as f32) as f64
    }

    fn y(self, lp: &LengthPercentageValue) -> f64 {
        lp.resolve(self.height as f32) as f64
    }

    /// A `<rect>`'s `width` or `height` against `basis`: `auto` and a sizing
    /// keyword are `0` (SVG 2 §10.2).
    fn size(self, d: &DimensionValue, basis: f64) -> f64 {
        match *d {
            DimensionValue::Length(v) => v as f64,
            DimensionValue::Percent(p) => p as f64 * basis,
            DimensionValue::Calc { px, pct } => px as f64 + pct as f64 * basis,
            _ => 0.0,
        }
    }

    /// An `rx`/`ry` against `basis` (the width or the height): `None` for
    /// `auto`. A `calc()` that comes out negative is `0`.
    fn radius(self, r: &LengthPercentageAutoValue, basis: f64) -> Option<f64> {
        r.resolve(basis as f32).map(|v| (v as f64).max(0.0))
    }
}

/// A shape element's geometry in its user space, and whether it has an
/// interior to fill (a `<line>` has none). `None` when the element renders
/// nothing (a `d` of `none`, a zero size or radius). The geometry
/// properties are the cascade's (`ComputedStyle::svg_geometry`, #3308), a
/// `<rect>`'s size its CSS `width` and `height`; percentages are of
/// `viewport`. A `<line>`'s, a polyline's and a polygon's are attributes.
pub(super) fn shape_geometry(
    el: &Node,
    tag: &str,
    viewport: ViewportSize,
) -> Option<(PaintShape, bool)> {
    let g = super::svg_geometry(el);
    let n = |name| num_attr(el, name).unwrap_or(0.0);
    match tag {
        "path" => Some((PaintShape::BezPath(g.d.as_ref()?.outline().clone()), true)),
        "rect" => {
            let style = &el.computed_style;
            let (x, y) = (viewport.x(&g.x), viewport.y(&g.y));
            let w = viewport.size(&style.width, viewport.width);
            let h = viewport.size(&style.height, viewport.height);
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            let (rx, ry) = resolve_radii(
                viewport.radius(&g.rx, viewport.width),
                viewport.radius(&g.ry, viewport.height),
            );
            // Each radius is clamped to half its side, separately.
            let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
            let shape = if rx <= 0.0 || ry <= 0.0 {
                PaintShape::Rect(Rect::new(x, y, x + w, y + h))
            } else if rx == ry {
                PaintShape::RoundedRect(RoundedRect::new(x, y, x + w, y + h, rx))
            } else {
                PaintShape::BezPath(elliptical_rounded_rect(x, y, w, h, rx, ry))
            };
            Some((shape, true))
        }
        "circle" => {
            let r = g.r.resolve(viewport.diagonal() as f32) as f64;
            if r <= 0.0 {
                return None;
            }
            let center = (viewport.x(&g.cx), viewport.y(&g.cy));
            Some((Circle::new(center, r).into(), true))
        }
        "ellipse" => {
            let (rx, ry) = resolve_radii(
                viewport.radius(&g.rx, viewport.width),
                viewport.radius(&g.ry, viewport.height),
            );
            if rx <= 0.0 || ry <= 0.0 {
                return None;
            }
            let center = (viewport.x(&g.cx), viewport.y(&g.cy));
            let ellipse = Ellipse::new(center, (rx, ry), 0.0);
            Some((PaintShape::BezPath(ellipse.to_path(0.01)), true))
        }
        "line" => {
            let line = Line::new((n("x1"), n("y1")), (n("x2"), n("y2")));
            Some((line.into(), false))
        }
        "polyline" | "polygon" => {
            let path = parse_polyline_points(el.attributes().get("points")?, tag == "polygon")?;
            Some((PaintShape::BezPath(path), true))
        }
        _ => None,
    }
}

/// A rect whose corners are quarter ellipses of radii `rx` x `ry` (already
/// clamped), as SVG's `<rect>` path: clockwise from `(x + rx, y)`.
fn elliptical_rounded_rect(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> BezPath {
    // The cubic control-point distance that approximates a quarter circle.
    const K: f64 = 0.552_284_749_830_793_4;
    let (kx, ky) = (rx * K, ry * K);
    let (x1, y1) = (x + w, y + h);
    let mut p = BezPath::new();
    p.move_to((x + rx, y));
    p.line_to((x1 - rx, y));
    p.curve_to((x1 - rx + kx, y), (x1, y + ry - ky), (x1, y + ry));
    p.line_to((x1, y1 - ry));
    p.curve_to((x1, y1 - ry + ky), (x1 - rx + kx, y1), (x1 - rx, y1));
    p.line_to((x + rx, y1));
    p.curve_to((x + rx - kx, y1), (x, y1 - ry + ky), (x, y1 - ry));
    p.line_to((x, y + ry));
    p.curve_to((x, y + ry - ky), (x + rx - kx, y), (x + rx, y));
    p.close_path();
    p
}

/// Parse an SVG `transform` attribute: a list of `matrix(a b c d e f)`,
/// `translate(x [y])`, `scale(x [y])`, `rotate(a [cx cy])`, `skewX(a)` and
/// `skewY(a)` (angles in degrees), separated by whitespace and/or a comma,
/// applied right to left. Arguments are SVG numbers separated by whitespace
/// and/or one comma, or by nothing where the next one starts with a sign or a
/// second `.` (`translate(10-5)`). `None` when any of it does not parse,
/// which makes the whole attribute ignored, as in Chrome.
pub(super) fn parse_svg_transform(s: &str) -> Option<Affine> {
    let mut out = Affine::IDENTITY;
    let mut rest = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    while !rest.is_empty() {
        let name_len = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let name = &rest[..name_len];
        rest = rest[name_len..]
            .trim_start_matches(|c: char| c.is_ascii_whitespace())
            .strip_prefix('(')?;
        let mut args = [0.0f64; 6];
        let mut count = 0;
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
            if let Some(r) = rest.strip_prefix(')') {
                rest = r;
                break;
            }
            if count > 0
                && let Some(r) = rest.strip_prefix(',')
            {
                rest = r.trim_start_matches(|c: char| c.is_ascii_whitespace());
            }
            if count == args.len() {
                return None;
            }
            let (v, r) = parse_svg_number(rest)?;
            args[count] = v;
            count += 1;
            rest = r;
        }
        let a = &args[..count];
        let t = match (name, a) {
            ("matrix", &[a, b, c, d, e, f]) => Affine::new([a, b, c, d, e, f]),
            ("translate", &[tx]) => Affine::translate((tx, 0.0)),
            ("translate", &[tx, ty]) => Affine::translate((tx, ty)),
            ("scale", &[s]) => Affine::scale(s),
            ("scale", &[sx, sy]) => Affine::scale_non_uniform(sx, sy),
            ("rotate", &[deg]) => Affine::rotate(deg.to_radians()),
            ("rotate", &[deg, cx, cy]) => Affine::rotate_about(deg.to_radians(), (cx, cy)),
            ("skewX", &[deg]) => Affine::new([1.0, 0.0, tan_degrees(deg), 1.0, 0.0, 0.0]),
            ("skewY", &[deg]) => Affine::new([1.0, tan_degrees(deg), 0.0, 1.0, 0.0, 0.0]),
            _ => return None,
        };
        out *= t;
        // Between two functions: optional whitespace and one optional comma.
        let trimmed = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        rest = match trimmed.strip_prefix(',') {
            Some(r) => {
                let r = r.trim_start_matches(|c: char| c.is_ascii_whitespace());
                // A trailing comma is not a list.
                if r.is_empty() {
                    return None;
                }
                r
            }
            None => trimmed,
        };
    }
    Some(out)
}

/// `tan` of an angle in degrees, infinite at an odd multiple of 90° (where
/// `f64`'s radians land just off the pole and give about `1.6e16`): a skew of
/// 90° makes a transform no browser draws through (Chrome 156 draws nothing
/// for `skewX(90)`), and an infinite one is skipped by the walk.
fn tan_degrees(deg: f64) -> f64 {
    if (deg % 180.0).abs() == 90.0 {
        f64::INFINITY
    } else {
        deg.to_radians().tan()
    }
}

/// One SVG number at the start of `s` (`-1`, `.5`, `1e-3`, `+2.`), and the
/// rest of `s` after it. A second `.` or a sign ends it (`1.5.5` is `1.5`,
/// `.5`); an `e` not followed by digits is not part of it.
pub(super) fn parse_svg_number(s: &str) -> Option<(f64, &str)> {
    let b = s.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let int_start = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i - int_start;
    if b.get(i) == Some(&b'.') {
        let frac_start = i + 1;
        let mut j = frac_start;
        while b.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        digits += j - frac_start;
        if digits > 0 {
            i = j;
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp_start = j;
        while b.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    let v: f64 = s[..i].parse().ok()?;
    Some((v, &s[i..]))
}

/// Parse SVG viewBox attribute: "minX minY width height"
pub(super) fn parse_viewbox(s: &str) -> Option<(f64, f64, f64, f64)> {
    let parts: Vec<f64> = s
        .split_whitespace()
        .flat_map(|p| p.split(','))
        .filter_map(|p| p.parse().ok())
        .collect();
    if parts.len() == 4 {
        Some((parts[0], parts[1], parts[2], parts[3]))
    } else {
        None
    }
}

/// Compute the (sx, sy, tx, ty) affine coefficients that map a viewBox of
/// (vb_x, vb_y, vb_w, vb_h) into a layout box of (x, y, w, h), honoring the
/// `preserveAspectRatio` attribute.
///
/// The full SVG spec enumerates nine alignment modes plus `meet` / `slice`
/// fitting. We support the two cases that matter in practice:
///
/// - `"none"` — stretch x and y independently to fill the layout box exactly.
/// - anything else (including the SVG default `xMidYMid meet`) — uniform
///   scale by `min(sx, sy)`, content centered in the layout box.
pub(super) fn viewbox_to_box_transform(
    viewbox: (f64, f64, f64, f64),
    layout: (f64, f64, f64, f64),
    preserve_aspect: Option<&str>,
) -> (f64, f64, f64, f64) {
    let (vb_x, vb_y, vb_w, vb_h) = viewbox;
    let (x, y, w, h) = layout;
    let sx = w / vb_w;
    let sy = h / vb_h;
    if preserve_aspect == Some("none") {
        (sx, sy, x - vb_x * sx, y - vb_y * sy)
    } else {
        let s = sx.min(sy);
        (
            s,
            s,
            x + (w - vb_w * s) * 0.5 - vb_x * s,
            y + (h - vb_h * s) * 0.5 - vb_y * s,
        )
    }
}

/// Parse SVG polyline/polygon points attribute into a BezPath.
pub(super) fn parse_polyline_points(points_str: &str, close: bool) -> Option<BezPath> {
    let nums: Vec<f64> = points_str
        .split_whitespace()
        .flat_map(|p| p.split(','))
        .filter_map(|p| p.parse().ok())
        .collect();
    if nums.len() < 4 || !nums.len().is_multiple_of(2) {
        return None;
    }
    let mut path = BezPath::new();
    path.move_to((nums[0], nums[1]));
    for i in (2..nums.len()).step_by(2) {
        path.line_to((nums[i], nums[i + 1]));
    }
    if close {
        path.close_path();
    }
    Some(path)
}
