//! SVG's computed properties in the computed style's JSON (#3333): what the
//! MCP `get_computed_styles` tool and `TestApp::computed_style` read.
//!
//! [`ComputedStyle::svg`](super::ComputedStyle::svg) and
//! [`ComputedStyle::svg_geometry`](super::ComputedStyle::svg_geometry) are
//! flattened into the style's own object, one key per property, named as the
//! style's other fields are (the CSS name with `_` for `-`:
//! `stroke_dashoffset`). Each value is its CSS spelling, as
//! `getComputedStyle` gives it: a length in `px` (`"40px"`), a percentage in
//! `%`, a mixed `calc()` as `calc(50% + 4px)`, a colour as the style's other
//! colours are (`#rrggbb`, `#rrggbbaa` when not opaque), a number bare
//! (`"0.5"`), a keyword as itself, and `d` as `path("M 0 5 H 10")`. An
//! element that is not SVG has none of the keys. A running transition's
//! value is the one read, as for every other property.

use super::svg::{SvgGeometry, SvgPaintValue, SvgStyle};
use super::values::{LengthPercentageAutoValue, LengthPercentageValue};
use peniko::kurbo::{Cap, Join};
use serde::ser::{SerializeMap, Serializer};
use std::sync::Arc;

/// `serialize_with` for the flattened `ComputedStyle::svg`.
pub(crate) fn paint<S: Serializer>(svg: &Option<Arc<SvgStyle>>, s: S) -> Result<S::Ok, S::Error> {
    let mut map = s.serialize_map(None)?;
    if let Some(svg) = svg {
        map.serialize_entry("fill", &paint_css(svg.fill))?;
        map.serialize_entry("fill_opacity", &number(svg.fill_opacity))?;
        let rule = if svg.fill_rule_evenodd {
            "evenodd"
        } else {
            "nonzero"
        };
        map.serialize_entry("fill_rule", rule)?;
        map.serialize_entry("stroke", &paint_css(svg.stroke))?;
        map.serialize_entry("stroke_opacity", &number(svg.stroke_opacity))?;
        map.serialize_entry("stroke_width", &lp(svg.stroke_width))?;
        map.serialize_entry("stroke_dasharray", &dasharray(&svg.stroke_dasharray))?;
        map.serialize_entry("stroke_dashoffset", &lp(svg.stroke_dashoffset))?;
        map.serialize_entry("stroke_linecap", cap(svg.stroke_linecap))?;
        map.serialize_entry("stroke_linejoin", join(svg.stroke_linejoin))?;
        map.serialize_entry("stroke_miterlimit", &number(svg.stroke_miterlimit))?;
    }
    map.end()
}

/// `serialize_with` for the flattened `ComputedStyle::svg_geometry`.
pub(crate) fn geometry<S: Serializer>(
    geometry: &Option<Arc<SvgGeometry>>,
    s: S,
) -> Result<S::Ok, S::Error> {
    let mut map = s.serialize_map(None)?;
    if let Some(g) = geometry {
        map.serialize_entry("cx", &lp(g.cx))?;
        map.serialize_entry("cy", &lp(g.cy))?;
        map.serialize_entry("r", &lp(g.r))?;
        map.serialize_entry("rx", &lpa(g.rx))?;
        map.serialize_entry("ry", &lpa(g.ry))?;
        map.serialize_entry("x", &lp(g.x))?;
        map.serialize_entry("y", &lp(g.y))?;
        let d = match &g.d {
            Some(path) => path.to_css(),
            None => "none".to_owned(),
        };
        map.serialize_entry("d", &d)?;
    }
    map.end()
}

/// A number as CSS writes it: `40`, `0.5`, to four decimals, so a
/// fraction scaled to a percentage reads `7%` and not `7.0000005%`.
fn number(v: f32) -> String {
    let rounded = (f64::from(v) * 1e4).round() / 1e4;
    format!("{rounded}")
}

fn paint_css(paint: SvgPaintValue) -> String {
    match paint {
        SvgPaintValue::None => "none".to_owned(),
        SvgPaintValue::CurrentColor => "currentcolor".to_owned(),
        // As the style's other colours are (`color_serde`).
        SvgPaintValue::Color(c) => {
            super::values::color_serde::serialize_direct(&c, serde_json::value::Serializer)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .expect("a colour serializes as a string")
        }
    }
}

/// A `calc()` of a length and a percentage (a fraction, `0.5` is `50%`).
fn calc(px: f32, pct: f32) -> String {
    let pct = number(pct * 100.0);
    if px < 0.0 {
        format!("calc({pct}% - {}px)", number(-px))
    } else {
        format!("calc({pct}% + {}px)", number(px))
    }
}

pub(crate) fn lp(v: LengthPercentageValue) -> String {
    match v {
        LengthPercentageValue::Zero => "0px".to_owned(),
        LengthPercentageValue::Length(px) => format!("{}px", number(px)),
        LengthPercentageValue::Percent(f) => format!("{}%", number(f * 100.0)),
        LengthPercentageValue::Calc { px, pct } => calc(px, pct),
    }
}

fn lpa(v: LengthPercentageAutoValue) -> String {
    match v {
        LengthPercentageAutoValue::Auto => "auto".to_owned(),
        LengthPercentageAutoValue::Length(px) => format!("{}px", number(px)),
        LengthPercentageAutoValue::Percent(f) => format!("{}%", number(f * 100.0)),
        LengthPercentageAutoValue::Calc { px, pct } => calc(px, pct),
    }
}

fn dasharray(items: &[LengthPercentageValue]) -> String {
    if items.is_empty() {
        return "none".to_owned();
    }
    items.iter().map(|v| lp(*v)).collect::<Vec<_>>().join(", ")
}

fn cap(c: Cap) -> &'static str {
    match c {
        Cap::Butt => "butt",
        Cap::Round => "round",
        Cap::Square => "square",
    }
}

fn join(j: Join) -> &'static str {
    match j {
        Join::Bevel => "bevel",
        Join::Miter => "miter",
        Join::Round => "round",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_spell_as_css() {
        assert_eq!(lp(LengthPercentageValue::Zero), "0px");
        assert_eq!(lp(LengthPercentageValue::Length(40.0)), "40px");
        assert_eq!(lp(LengthPercentageValue::Percent(0.5)), "50%");
        assert_eq!(lp(LengthPercentageValue::Percent(0.07)), "7%");
        assert_eq!(paint_css(SvgPaintValue::None), "none");
        assert_eq!(paint_css(SvgPaintValue::CurrentColor), "currentcolor");
        assert_eq!(
            paint_css(SvgPaintValue::Color(peniko::Color::from_rgba8(
                0, 128, 0, 128
            ))),
            "#00800080"
        );
        assert_eq!(
            lp(LengthPercentageValue::Calc {
                px: -4.0,
                pct: 0.25
            }),
            "calc(25% - 4px)"
        );
        assert_eq!(lpa(LengthPercentageAutoValue::Auto), "auto");
        assert_eq!(dasharray(&[]), "none");
        assert_eq!(
            dasharray(&[
                LengthPercentageValue::Length(100.0),
                LengthPercentageValue::Length(200.0)
            ]),
            "100px, 200px"
        );
    }
}
