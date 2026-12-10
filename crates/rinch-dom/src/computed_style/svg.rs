//! SVG's paint properties as the cascade computed them (#3308).
//!
//! `fill`, `stroke` and the stroke's geometry are inherited CSS properties
//! that Stylo's servo build cascades (struct `inherited_svg`): a stylesheet
//! rule, the `style` attribute and the presentation attributes
//! (`crate::svg_hints`) all reach an SVG element through it, with CSS
//! precedence, and a transition or animation moves them as it moves any
//! other property. [`ComputedStyle::svg`](super::ComputedStyle::svg) carries
//! them for SVG elements only; every other element has `None`.
//!
//! Lengths are kept as `<length-percentage>`: a percentage is of the SVG
//! viewport's normalized diagonal, which only the painter knows.
//!
//! The geometry properties (`cx`, `cy`, `r`, `rx`, `ry`, `x`, `y`, `d`;
//! Stylo's `svg` struct) are [`SvgGeometry`], beside the paint ones: they do
//! not inherit, so a shape's differ from its group's, and keeping them apart
//! lets a shape still share its paint with its parent. A `<rect>`'s `width`
//! and `height` are the ordinary CSS properties (`ComputedStyle::width`).

use super::svg_path::SvgPath;
use super::values::{LengthPercentageAutoValue, LengthPercentageValue};
use peniko::kurbo::{Cap, Join};
use std::sync::Arc;

/// A computed `fill` or `stroke`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SvgPaintValue {
    /// `none`, a `context-fill`/`context-stroke` (rinch has no context
    /// element) or a paint server with no fallback colour.
    None,
    /// `currentcolor`: the element's own `color`, read at paint so a
    /// transition of `color` moves it.
    CurrentColor,
    /// A colour (a paint server's fallback colour included).
    Color(peniko::Color),
}

/// An SVG element's computed paint properties.
#[derive(Debug, Clone, PartialEq)]
pub struct SvgStyle {
    pub fill: SvgPaintValue,
    /// `fill-opacity`, clamped to `0..=1`.
    pub fill_opacity: f32,
    /// `fill-rule: evenodd`.
    pub fill_rule_evenodd: bool,
    pub stroke: SvgPaintValue,
    /// `stroke-opacity`, clamped to `0..=1`.
    pub stroke_opacity: f32,
    pub stroke_width: LengthPercentageValue,
    /// `stroke-dasharray` as written (an odd list is repeated at paint);
    /// empty for `none`. No value is negative: Stylo rejects one.
    pub stroke_dasharray: Arc<[LengthPercentageValue]>,
    pub stroke_dashoffset: LengthPercentageValue,
    pub stroke_linecap: Cap,
    pub stroke_linejoin: Join,
    pub stroke_miterlimit: f32,
}

impl Default for SvgStyle {
    /// Every property's initial value.
    fn default() -> Self {
        Self {
            fill: SvgPaintValue::Color(peniko::Color::BLACK),
            fill_opacity: 1.0,
            fill_rule_evenodd: false,
            stroke: SvgPaintValue::None,
            stroke_opacity: 1.0,
            stroke_width: LengthPercentageValue::Length(1.0),
            stroke_dasharray: Arc::from([]),
            stroke_dashoffset: LengthPercentageValue::Length(0.0),
            stroke_linecap: Cap::Butt,
            stroke_linejoin: Join::Miter,
            stroke_miterlimit: 4.0,
        }
    }
}

impl SvgPaintValue {
    /// The colour this paints in, `current` being the element's `color`.
    pub fn resolve(self, current: Option<peniko::Color>) -> Option<peniko::Color> {
        match self {
            Self::None => None,
            Self::CurrentColor => Some(current.unwrap_or(peniko::Color::BLACK)),
            Self::Color(c) => Some(c),
        }
    }
}

/// An SVG element's computed geometry properties (#3308), each read by the
/// shapes it applies to: `cx`/`cy` by `<circle>` and `<ellipse>`, `r` by
/// `<circle>`, `rx`/`ry` by `<ellipse>` and `<rect>`, `x`/`y` by `<rect>`,
/// `d` by `<path>`. A percentage is of the SVG viewport (`x`, `cx`, `rx`
/// of its width, `y`, `cy`, `ry` of its height, `r` of its normalized
/// diagonal), which only the painter knows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SvgGeometry {
    pub cx: LengthPercentageValue,
    pub cy: LengthPercentageValue,
    /// Never negative: Stylo rejects a negative `r`.
    pub r: LengthPercentageValue,
    /// `Auto` takes the other radius (SVG 2). Never negative.
    pub rx: LengthPercentageAutoValue,
    /// As [`Self::rx`].
    pub ry: LengthPercentageAutoValue,
    pub x: LengthPercentageValue,
    pub y: LengthPercentageValue,
    /// `None` for `d: none`.
    pub d: Option<SvgPath>,
}

/// A computed `transform-box` (CSS Transforms 1 §6): the reference box of an
/// SVG element's `transform-origin` and percentage `translate`s. SVG content
/// has no CSS box, so `content-box` computes as `fill-box` and `border-box`
/// as `stroke-box` there, as the spec maps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransformBox {
    /// The object bounding box: the geometry, without the stroke.
    FillBox,
    /// The stroke bounding box: the geometry with its stroke.
    StrokeBox,
    /// The nearest SVG viewport: its viewBox's size, at the user space's
    /// origin.
    #[default]
    ViewBox,
}

impl TransformBox {
    /// A `transform-box` keyword; `None` for anything else.
    pub fn parse(v: &str) -> Option<Self> {
        let is = |k: &str| v.eq_ignore_ascii_case(k);
        if is("fill-box") || is("content-box") {
            Some(Self::FillBox)
        } else if is("stroke-box") || is("border-box") {
            Some(Self::StrokeBox)
        } else if is("view-box") {
            Some(Self::ViewBox)
        } else {
            None
        }
    }
}
