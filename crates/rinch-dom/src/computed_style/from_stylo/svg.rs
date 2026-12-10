//! Stylo's `inherited_svg` struct as an [`SvgStyle`] and the geometry in
//! its `svg` struct as an [`SvgGeometry`] (#3308).

use super::box_model::lp_value_from_stylo;
use super::color::color_from_computed;
use crate::computed_style::LengthPercentageAutoValue;
use crate::computed_style::svg::{SvgGeometry, SvgPaintValue, SvgStyle};
use crate::computed_style::svg_path::SvgPath;
use peniko::kurbo::{Cap, Join};
use std::sync::{Arc, LazyLock};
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

/// The geometry of an element whose properties are all initial, shared:
/// as [`svg_geometry_from_stylo`] converts Stylo's initial values (a zero
/// length is `Length(0.0)` there, not `Zero`).
static INITIAL_GEOMETRY: LazyLock<Arc<SvgGeometry>> = LazyLock::new(|| {
    use crate::computed_style::LengthPercentageValue::Length;
    Arc::new(SvgGeometry {
        cx: Length(0.0),
        cy: Length(0.0),
        r: Length(0.0),
        rx: LengthPercentageAutoValue::Auto,
        ry: LengthPercentageAutoValue::Auto,
        x: Length(0.0),
        y: Length(0.0),
        d: None,
    })
});

/// `cv`'s SVG geometry properties: the shared initial value when every one
/// is initial (a group, a `<line>`, the `<svg>`), else its own.
pub(crate) fn svg_geometry_from_stylo(cv: &ComputedValues) -> Arc<SvgGeometry> {
    use style::values::generics::length::GenericLengthPercentageOrAuto as Lpa;
    let svg = cv.get_svg();
    let radius = |r: &computed::NonNegativeLengthPercentageOrAuto| match r {
        Lpa::Auto => LengthPercentageAutoValue::Auto,
        Lpa::LengthPercentage(lp) => match lp_value_from_stylo(&lp.0) {
            crate::computed_style::LengthPercentageValue::Zero => {
                LengthPercentageAutoValue::Length(0.0)
            }
            crate::computed_style::LengthPercentageValue::Length(v) => {
                LengthPercentageAutoValue::Length(v)
            }
            crate::computed_style::LengthPercentageValue::Percent(v) => {
                LengthPercentageAutoValue::Percent(v)
            }
            crate::computed_style::LengthPercentageValue::Calc { px, pct } => {
                LengthPercentageAutoValue::Calc { px, pct }
            }
        },
    };
    let geometry = SvgGeometry {
        cx: lp_value_from_stylo(&svg.cx),
        cy: lp_value_from_stylo(&svg.cy),
        r: lp_value_from_stylo(&svg.r.0),
        rx: radius(&svg.rx),
        ry: radius(&svg.ry),
        x: lp_value_from_stylo(&svg.x),
        y: lp_value_from_stylo(&svg.y),
        d: match &svg.d {
            computed::DProperty::Path(data) => Some(SvgPath::new(data.clone())),
            computed::DProperty::None => None,
        },
    };
    if geometry == **INITIAL_GEOMETRY {
        INITIAL_GEOMETRY.clone()
    } else {
        Arc::new(geometry)
    }
}
