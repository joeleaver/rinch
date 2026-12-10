//! Stylo's `inherited_svg` struct as an [`SvgStyle`] (#3308).

use super::box_model::lp_value_from_stylo;
use super::color::color_from_computed;
use crate::computed_style::svg::{SvgPaintValue, SvgStyle};
use peniko::kurbo::{Cap, Join};
use style::properties::ComputedValues;
use style::values::computed;
use style::values::generics::svg::{SVGLength, SVGOpacity, SVGPaintFallback, SVGPaintKind};

/// `cv`'s SVG paint properties.
pub(crate) fn svg_style_from_stylo(cv: &ComputedValues) -> SvgStyle {
    let svg = cv.get_inherited_svg();
    let current = &cv.get_inherited_text().color;
    let length = |l: &computed::SVGLength| match l {
        SVGLength::LengthPercentage(lp) => lp_value_from_stylo(lp),
        // A context value has no context element in rinch: the initial `0`.
        SVGLength::ContextValue => crate::computed_style::LengthPercentageValue::Length(0.0),
    };
    use style::computed_values::{stroke_linecap, stroke_linejoin};
    SvgStyle {
        fill: paint(&svg.fill, current),
        fill_opacity: opacity(&svg.fill_opacity),
        fill_rule_evenodd: matches!(
            svg.fill_rule,
            style::values::generics::basic_shape::FillRule::Evenodd
        ),
        stroke: paint(&svg.stroke, current),
        stroke_opacity: opacity(&svg.stroke_opacity),
        stroke_width: match &svg.stroke_width {
            SVGLength::LengthPercentage(lp) => lp_value_from_stylo(&lp.0),
            SVGLength::ContextValue => crate::computed_style::LengthPercentageValue::Length(1.0),
        },
        stroke_dasharray: match &svg.stroke_dasharray {
            computed::SVGStrokeDashArray::Values(v) => {
                v.iter().map(|lp| lp_value_from_stylo(&lp.0)).collect()
            }
            computed::SVGStrokeDashArray::ContextValue => std::sync::Arc::from([]),
        },
        stroke_dashoffset: length(&svg.stroke_dashoffset),
        stroke_linecap: match svg.stroke_linecap {
            stroke_linecap::T::Butt => Cap::Butt,
            stroke_linecap::T::Round => Cap::Round,
            stroke_linecap::T::Square => Cap::Square,
        },
        stroke_linejoin: match svg.stroke_linejoin {
            stroke_linejoin::T::Miter => Join::Miter,
            stroke_linejoin::T::Round => Join::Round,
            stroke_linejoin::T::Bevel => Join::Bevel,
        },
        stroke_miterlimit: svg.stroke_miterlimit.0,
    }
}

/// A computed `fill` or `stroke`. A paint server (`url(#gradient)`) is not
/// drawn: its fallback colour paints, else nothing, as in a browser whose
/// reference does not resolve.
fn paint(p: &computed::SVGPaint, current: &style::color::AbsoluteColor) -> SvgPaintValue {
    let color = |c: &computed::Color| {
        if c.is_currentcolor() {
            SvgPaintValue::CurrentColor
        } else {
            color_from_computed(c, current).map_or(SvgPaintValue::None, SvgPaintValue::Color)
        }
    };
    match &p.kind {
        SVGPaintKind::None | SVGPaintKind::ContextFill | SVGPaintKind::ContextStroke => {
            SvgPaintValue::None
        }
        SVGPaintKind::Color(c) => color(c),
        SVGPaintKind::PaintServer(_) => match &p.fallback {
            SVGPaintFallback::Color(c) => color(c),
            SVGPaintFallback::None | SVGPaintFallback::Unset => SvgPaintValue::None,
        },
    }
}

/// A computed `fill-opacity` or `stroke-opacity`; a context value is `1`.
fn opacity(o: &computed::SVGOpacity) -> f32 {
    match o {
        SVGOpacity::Opacity(v) => v.clamp(0.0, 1.0),
        _ => 1.0,
    }
}
