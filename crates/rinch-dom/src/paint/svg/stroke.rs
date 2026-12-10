//! A shape's stroke, from its computed SVG properties (#3308): width, caps,
//! joins, the dash pattern, and `pathLength`, which rescales the pattern.

use peniko::kurbo::{Cap, Join, ParamCurveArclen, Shape, Stroke};

use super::geometry::num_attr;
use crate::computed_style::svg::SvgStyle;
use crate::node::Node;
use crate::paint::painter::PaintShape;

/// How far `stroke` can reach past its path, in the path's space: half its
/// width, times the miter limit where a miter join can spike, times `√2`
/// where a square cap's corner sticks out diagonally.
pub(in crate::paint) fn stroke_outset(stroke: &Stroke) -> f64 {
    let mut factor: f64 = 1.0;
    if stroke.join == Join::Miter {
        factor = factor.max(stroke.miter_limit);
    }
    if stroke.start_cap == Cap::Square || stroke.end_cap == Cap::Square {
        factor = factor.max(std::f64::consts::SQRT_2);
    }
    stroke.width * 0.5 * factor
}

/// [`stroke_outset`] for a stroke of `shape`, tighter where the shape's
/// corners are known (#3308: the damage a transitioning stroke names). A
/// line, a circle or a rounded rect has no corner for a miter to spike from;
/// a rect's corners are right angles, whose miter reaches `√2` half-widths
/// (less once the limit bevels it). Only a general path can spike to the
/// miter limit.
pub(super) fn shape_stroke_outset(stroke: &Stroke, shape: &PaintShape) -> f64 {
    let cornered = match shape {
        PaintShape::BezPath(_) => return stroke_outset(stroke),
        PaintShape::Rect(_) => true,
        PaintShape::RoundedRect(r) => {
            let r = r.radii();
            [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
                .iter()
                .any(|&v| v <= 0.0)
        }
        PaintShape::Line(_) | PaintShape::Circle(_) => false,
    };
    let square_cap = stroke.start_cap == Cap::Square || stroke.end_cap == Cap::Square;
    // A dash's ends are capped too, at any point of the path.
    let factor = if (cornered && stroke.join == Join::Miter) || square_cap {
        std::f64::consts::SQRT_2
    } else {
        1.0
    };
    stroke.width * 0.5 * factor
}

/// How a shape's stroke is drawn, in its user units: its computed values
/// with the percentages resolved and `pathLength` applied.
pub(super) struct ShapeStroke {
    pub width: f64,
    cap: Cap,
    join: Join,
    miter_limit: f64,
    /// `None` draws solid. Otherwise even in length (an odd list is
    /// repeated), no value negative and their sum positive, with the offset
    /// brought into the first period, so a negative one means the same to
    /// both painters.
    dashes: Option<(f64, Vec<f64>)>,
}

impl ShapeStroke {
    /// `svg`'s stroke for the shape `el` drawn as `shape`. `diagonal` is the
    /// SVG viewport's normalized diagonal, `sqrt((w² + h²) / 2)` in user
    /// units, which a percentage stroke length is of.
    pub(super) fn new(svg: &SvgStyle, el: &Node, shape: &PaintShape, diagonal: f64) -> Self {
        let len =
            |lp: &crate::computed_style::LengthPercentageValue| lp.resolve(diagonal as f32) as f64;
        let dashes = if svg.stroke_dasharray.is_empty() {
            None
        } else {
            let scale = path_length_scale(el, shape);
            let mut d: Vec<f64> = svg
                .stroke_dasharray
                .iter()
                .map(|lp| len(lp).max(0.0) * scale)
                .collect();
            let sum: f64 = d.iter().sum();
            // All zeros (or a pattern scaled to nothing) draws solid.
            if sum > 0.0 && sum.is_finite() {
                if d.len() % 2 == 1 {
                    d.extend_from_within(..);
                }
                let period: f64 = d.iter().sum();
                let offset = (len(&svg.stroke_dashoffset) * scale).rem_euclid(period);
                Some((offset, d))
            } else {
                None
            }
        };
        Self {
            width: len(&svg.stroke_width).max(0.0),
            cap: svg.stroke_linecap,
            join: svg.stroke_linejoin,
            // A limit under 1 cannot be met: every join bevels, as at 1.
            miter_limit: (svg.stroke_miterlimit as f64).max(1.0),
            dashes,
        }
    }

    /// The `kurbo::Stroke` to draw with, its lengths times `unit` (`1` in
    /// user space, the device scale for a non-scaling stroke).
    pub(super) fn kurbo(&self, unit: f64) -> Stroke {
        let stroke = Stroke::new(self.width * unit)
            .with_caps(self.cap)
            .with_join(self.join)
            .with_miter_limit(self.miter_limit);
        match &self.dashes {
            Some((offset, d)) => stroke.with_dashes(offset * unit, d.iter().map(|v| v * unit)),
            None => stroke,
        }
    }
}

/// What `pathLength` multiplies the dash pattern and offset by: the shape's
/// real length over the author's (SVG 2 §9.5, which every basic shape
/// takes). `1` with no attribute or a negative one (an error, ignored). A
/// zero `pathLength` is an infinite scale, clamped as Chrome clamps it to the
/// largest `f32`, so the first dash covers the whole path; a shape of no
/// length scales the pattern to nothing, which draws solid (there is
/// nothing to draw anyway).
pub(super) fn path_length_scale(el: &Node, shape: &PaintShape) -> f64 {
    let Some(author) = num_attr(el, "pathLength").filter(|l| *l >= 0.0) else {
        return 1.0;
    };
    let real = shape_length(shape);
    if real <= 0.0 {
        return 0.0;
    }
    (real / author).min(f32::MAX as f64)
}

/// The length of `shape`'s outline in its user units.
pub(super) fn shape_length(shape: &PaintShape) -> f64 {
    const ACCURACY: f64 = 1e-4;
    match shape {
        PaintShape::Circle(c) => std::f64::consts::TAU * c.radius,
        PaintShape::Line(l) => l.p0.distance(l.p1),
        PaintShape::Rect(r) => r.perimeter(ACCURACY),
        PaintShape::RoundedRect(r) => r.perimeter(ACCURACY),
        PaintShape::BezPath(p) => p.segments().map(|s| s.arclen(ACCURACY)).sum(),
    }
}
