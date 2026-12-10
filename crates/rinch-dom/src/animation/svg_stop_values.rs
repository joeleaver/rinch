//! An authored keyframe's SVG declaration as an animatable value (#3308):
//! the paint properties (`fill`, `stroke`, the opacities and the stroke's
//! lengths) and the geometry ones (`cx`, `cy`, `r`, `rx`, `ry`, `x`, `y`,
//! `d`). A `<rect>`'s `width` and `height` are the CSS ones, converted with
//! the box properties.

use style::properties::PropertyDeclaration;
use style::values::specified::Color as SpecifiedColor;

use super::keyframes::StopBasis;
use super::stop_values::{SpecLengthPercentage, StopLength};
use crate::computed_style::LengthPercentageAutoValue;
use crate::computed_style::color_from_specified;
use crate::computed_style::svg::SvgPaintValue;
use crate::computed_style::svg_path::SvgPath;
use crate::transition::types::{AnimatableValue, TransitionProperty};

/// [`convert_declaration`](super::stop_values::convert_declaration) for SVG's
/// paint and geometry properties (#3308). The context
/// values (`context-fill`, `context-value`, …) have no value outside a
/// `<marker>` or `<use>`, which rinch does not draw, so their stop is dropped.
pub(super) fn svg_declaration(
    declaration: &PropertyDeclaration,
    basis: &StopBasis,
) -> Option<(TransitionProperty, AnimatableValue)> {
    use style::values::generics::svg::{
        SVGLength, SVGOpacity, SVGPaint, SVGPaintFallback, SVGPaintKind, SVGStrokeDashArray,
    };
    let len = |lp: &SpecLengthPercentage| {
        StopLength::resolve(lp, basis).map(StopLength::length_percentage)
    };
    let paint = |p: &SVGPaint<SpecifiedColor, _>| -> Option<AnimatableValue> {
        let colour = |c: &SpecifiedColor| match c {
            SpecifiedColor::CurrentColor => Some(SvgPaintValue::CurrentColor),
            other => color_from_specified(other).map(SvgPaintValue::Color),
        };
        let value = match &p.kind {
            SVGPaintKind::None => SvgPaintValue::None,
            SVGPaintKind::Color(c) => colour(c)?,
            // A paint server rinch does not draw falls back as the computed
            // style does (`from_stylo/svg.rs`).
            SVGPaintKind::PaintServer(_) => match &p.fallback {
                SVGPaintFallback::Color(c) => colour(c)?,
                _ => SvgPaintValue::None,
            },
            SVGPaintKind::ContextFill | SVGPaintKind::ContextStroke => return None,
        };
        Some(AnimatableValue::SvgPaint(value))
    };
    // `fill-opacity` and `stroke-opacity` hold stylo's `Opacity`, whose field
    // is private; it serialises as a bare number, as `opacity` does above.
    let opacity = |o: &SVGOpacity<_>| -> Option<AnimatableValue> {
        if !matches!(o, SVGOpacity::Opacity(_)) {
            return None;
        }
        let mut css = String::new();
        declaration.to_css(&mut css).ok()?;
        let v: f32 = css.trim().parse().ok()?;
        Some(AnimatableValue::Float(v.clamp(0.0, 1.0)))
    };
    Some(match declaration {
        PropertyDeclaration::Fill(p) => (TransitionProperty::Fill, paint(p)?),
        PropertyDeclaration::Stroke(p) => (TransitionProperty::Stroke, paint(p)?),
        PropertyDeclaration::FillOpacity(o) => (TransitionProperty::FillOpacity, opacity(o)?),
        PropertyDeclaration::StrokeOpacity(o) => (TransitionProperty::StrokeOpacity, opacity(o)?),
        PropertyDeclaration::StrokeWidth(w) => match w {
            SVGLength::LengthPercentage(lp) => (
                TransitionProperty::StrokeWidth,
                AnimatableValue::LengthPercentage(len(&lp.0)?),
            ),
            SVGLength::ContextValue => return None,
        },
        PropertyDeclaration::StrokeDashoffset(o) => match o {
            SVGLength::LengthPercentage(lp) => (
                TransitionProperty::StrokeDashoffset,
                AnimatableValue::LengthPercentage(len(lp)?),
            ),
            SVGLength::ContextValue => return None,
        },
        PropertyDeclaration::StrokeDasharray(d) => match d {
            SVGStrokeDashArray::Values(items) => (
                TransitionProperty::StrokeDasharray,
                AnimatableValue::DashArray(
                    items
                        .iter()
                        .map(|lp| len(&lp.0))
                        .collect::<Option<std::sync::Arc<[_]>>>()?,
                ),
            ),
            SVGStrokeDashArray::ContextValue => return None,
        },
        _ => return geometry_declaration(declaration, basis),
    })
}

/// [`svg_declaration`] for the geometry properties. A path's data is the
/// typed value Stylo parsed; a length is resolved as every stop's is.
fn geometry_declaration(
    declaration: &PropertyDeclaration,
    basis: &StopBasis,
) -> Option<(TransitionProperty, AnimatableValue)> {
    use style::values::generics::length::GenericLengthPercentageOrAuto as Lpa;
    use style::values::specified::DProperty;
    let lp = |lp: &SpecLengthPercentage| {
        StopLength::resolve(lp, basis)
            .map(StopLength::length_percentage)
            .map(AnimatableValue::LengthPercentage)
    };
    let radius = |r: &style::values::specified::NonNegativeLengthPercentageOrAuto| match r {
        Lpa::Auto => Some(AnimatableValue::LengthPercentageAuto(
            LengthPercentageAutoValue::Auto,
        )),
        Lpa::LengthPercentage(v) => StopLength::resolve(&v.0, basis)
            .map(StopLength::length_percentage_auto)
            .map(AnimatableValue::LengthPercentageAuto),
    };
    Some(match declaration {
        PropertyDeclaration::Cx(v) => (TransitionProperty::Cx, lp(v)?),
        PropertyDeclaration::Cy(v) => (TransitionProperty::Cy, lp(v)?),
        PropertyDeclaration::R(v) => (TransitionProperty::R, lp(&v.0)?),
        PropertyDeclaration::Rx(v) => (TransitionProperty::Rx, radius(v)?),
        PropertyDeclaration::Ry(v) => (TransitionProperty::Ry, radius(v)?),
        PropertyDeclaration::X(v) => (TransitionProperty::X, lp(v)?),
        PropertyDeclaration::Y(v) => (TransitionProperty::Y, lp(v)?),
        PropertyDeclaration::D(d) => (
            TransitionProperty::D,
            AnimatableValue::Path(match d {
                DProperty::Path(data) => Some(SvgPath::new(data.clone())),
                DProperty::None => None,
            }),
        ),
        _ => return None,
    })
}
