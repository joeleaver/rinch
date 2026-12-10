//! SVG shape geometry and the attributes it is read from: shapes, `viewBox`
//! and `preserveAspectRatio`. The `transform` attribute is a presentational
//! hint (`crate::svg_hints`), read from the cascade (`super::transform`).

use peniko::kurbo::{BezPath, Circle, Ellipse, Line, Rect, RoundedRect, Shape};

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
