//! `Judge::differs`, one property family at a time (#3318).
//!
//! Each pair sits on both sides of the threshold it pins, off the fixed
//! points: a box that is not at the origin of anything, a transform origin
//! at its centre, a scale of 1 and of 2.

use peniko::Color;

use super::*;
use crate::transition::TransformOp;

/// A 40×30 box at device scale `scale`, with the default tolerance, the
/// origin at its centre and a 1000×800 viewport.
fn judge(scale: f64) -> Judge {
    Judge {
        size: (40.0, 30.0),
        percent_basis: 200.0,
        origin: (20.0, 15.0),
        reach: 1000f64.hypot(800.0),
        scale,
        tolerance_px: f64::from(DEFAULT_TOLERANCE_PX),
        in_svg: false,
        svg_units: None,
    }
}

fn translate_x(px: f64) -> AnimatableTransform {
    AnimatableTransform {
        functions: vec![TransformOp::Translate {
            px: [px, 0.0],
            pct: [0.0, 0.0],
            z: 0.0,
        }],
    }
}

fn rotate(deg: f64) -> AnimatableTransform {
    AnimatableTransform {
        functions: vec![TransformOp::Rotate(deg.to_radians())],
    }
}

/// A style presenting `tf` as its transform.
fn presenting(tf: &AnimatableTransform) -> ComputedStyle {
    ComputedStyle {
        transform: tf.to_style(0.0),
        ..ComputedStyle::default()
    }
}

fn moves(j: &Judge, from: &AnimatableTransform, to: &AnimatableTransform) -> bool {
    j.differs(
        &presenting(from),
        TransitionProperty::Transform,
        &AnimatableValue::Transform(to.clone()),
    )
}

#[test]
fn a_translate_below_a_quarter_device_pixel_is_the_same_frame() {
    let j = judge(1.0);
    assert!(!moves(&j, &translate_x(13.0), &translate_x(13.2)));
    assert!(!moves(&j, &translate_x(13.0), &translate_x(12.8)));
}

#[test]
fn a_translate_of_a_quarter_device_pixel_or_more_is_drawn() {
    let j = judge(1.0);
    assert!(moves(&j, &translate_x(13.0), &translate_x(13.3)));
    assert!(moves(&j, &translate_x(13.0), &translate_x(12.7)));
}

#[test]
fn the_display_scale_magnifies_a_translate() {
    // 0.2 CSS px is 0.4 device px at scale 2.
    assert!(moves(&judge(2.0), &translate_x(13.0), &translate_x(13.2)));
    // 0.1 CSS px is 0.2 device px: still under.
    assert!(!moves(&judge(2.0), &translate_x(13.0), &translate_x(13.1)));
}

#[test]
fn a_tolerance_of_zero_draws_every_change() {
    let mut j = judge(1.0);
    j.tolerance_px = 0.0;
    assert!(moves(&j, &translate_x(13.0), &translate_x(13.001)));
    assert!(!moves(&j, &translate_x(13.0), &translate_x(13.0)));
}

#[test]
fn a_rotation_is_judged_by_how_far_it_moves_the_content_it_can_reach() {
    let j = judge(1.0);
    // 0.001° moves a point a viewport's diagonal (≈1281 px) from the origin
    // by about 0.022 px: the same frame.
    assert!(!moves(&j, &rotate(10.0), &rotate(10.001)));
    // 0.02° moves it by about 0.45 px, though the 40×30 box's own corners
    // move by under 0.01 px: drawn, as a descendant overflowing the box
    // would show it.
    assert!(moves(&j, &rotate(10.0), &rotate(10.02)));
}

#[test]
fn a_transform_inside_an_svg_is_exact() {
    let mut j = judge(1.0);
    j.in_svg = true;
    assert!(moves(&j, &translate_x(13.0), &translate_x(13.01)));
}

#[test]
fn a_length_inside_an_svg_with_no_known_map_is_exact_and_an_opacity_keeps_its_eight_bits() {
    let mut j = judge(1.0);
    j.in_svg = true;
    let style = ComputedStyle {
        width: DimensionValue::Length(100.0),
        opacity: 0.5,
        ..ComputedStyle::default()
    };
    let w = AnimatableValue::Dimension(DimensionValue::Length(100.01));
    assert!(j.differs(&style, TransitionProperty::Width, &w));
    let op = AnimatableValue::Float(0.501);
    assert!(!j.differs(&style, TransitionProperty::Opacity, &op));
}

#[test]
fn colours_one_rgba8_level_apart_are_drawn_and_equal_ones_are_not() {
    let j = judge(1.0);
    let style = ComputedStyle {
        color: Some(Color::from_rgba8(10, 120, 200, 255)),
        ..ComputedStyle::default()
    };
    let same = AnimatableValue::Color(Color::from_rgba8(10, 120, 200, 255));
    let next = AnimatableValue::Color(Color::from_rgba8(10, 121, 200, 255));
    assert!(!j.differs(&style, TransitionProperty::Color, &same));
    assert!(j.differs(&style, TransitionProperty::Color, &next));
}

#[test]
fn an_opacity_is_compared_at_eight_bits() {
    let j = judge(1.0);
    let style = ComputedStyle {
        opacity: 0.5,
        ..ComputedStyle::default()
    };
    let op = |v| AnimatableValue::Float(v);
    // 0.5 and 0.501 are both alpha 128.
    assert!(!j.differs(&style, TransitionProperty::Opacity, &op(0.501)));
    // 0.51 is 130.
    assert!(j.differs(&style, TransitionProperty::Opacity, &op(0.51)));
}

#[test]
fn a_font_size_is_exact() {
    let j = judge(1.0);
    let style = ComputedStyle {
        font_size: 16.0,
        ..ComputedStyle::default()
    };
    let v = AnimatableValue::Float(16.01);
    assert!(j.differs(&style, TransitionProperty::FontSize, &v));
    let v = AnimatableValue::Float(16.0);
    assert!(!j.differs(&style, TransitionProperty::FontSize, &v));
}

#[test]
fn a_width_moves_an_edge_by_the_device_pixel_tolerance() {
    let j = judge(1.0);
    let style = ComputedStyle {
        width: DimensionValue::Length(100.0),
        ..ComputedStyle::default()
    };
    let w = |px| AnimatableValue::Dimension(DimensionValue::Length(px));
    assert!(!j.differs(&style, TransitionProperty::Width, &w(100.2)));
    assert!(j.differs(&style, TransitionProperty::Width, &w(100.3)));
    // At scale 2 the 0.2 px move is 0.4 device px.
    assert!(judge(2.0).differs(&style, TransitionProperty::Width, &w(100.2)));
}

#[test]
fn a_percentage_width_is_resolved_against_the_basis() {
    let j = judge(1.0);
    let style = ComputedStyle {
        width: DimensionValue::Percent(0.5),
        ..ComputedStyle::default()
    };
    let w = |f| AnimatableValue::Dimension(DimensionValue::Percent(f));
    // 0.001 of the 200 px basis is 0.2 px; 0.002 is 0.4 px.
    assert!(!j.differs(&style, TransitionProperty::Width, &w(0.501)));
    assert!(j.differs(&style, TransitionProperty::Width, &w(0.502)));
}

#[test]
fn an_auto_width_against_a_length_is_drawn() {
    let j = judge(1.0);
    let style = ComputedStyle::default();
    let w = AnimatableValue::Dimension(DimensionValue::Length(100.0));
    assert!(j.differs(&style, TransitionProperty::Width, &w));
}

#[test]
fn max_stretch_is_the_largest_singular_value() {
    assert!((max_stretch(&[3.0, 0.0, 0.0, 0.5, 7.0, 9.0]) - 3.0).abs() < 1e-12);
    let (s, c) = 0.7f64.sin_cos();
    // A rotation stretches nothing.
    assert!((max_stretch(&[c, s, -s, c, 0.0, 0.0]) - 1.0).abs() < 1e-12);
    // A skew stretches by more than either axis' scale.
    assert!(max_stretch(&[1.0, 0.0, 1.0, 1.0, 0.0, 0.0]) > 1.6);
}

/// A judge for an element inside an `<svg>` whose user unit covers
/// `stretch` CSS px, with `dash` for `pathLength` (#3344).
fn svg_judge(stretch: f64, dash: Option<f64>, non_scaling_stroke: bool) -> Judge {
    let mut j = judge(1.0);
    j.in_svg = true;
    j.svg_units = Some(SvgUserUnits {
        stretch,
        dash,
        non_scaling_stroke,
    });
    j
}

/// A style presenting `stroke-dashoffset: offset` and `stroke-width: width`.
fn stroked(offset: f32, width: f32) -> ComputedStyle {
    let mut style = ComputedStyle::default();
    let svg = style.svg.get_or_insert_with(Default::default);
    let svg = std::sync::Arc::make_mut(svg);
    svg.stroke_dashoffset = LengthPercentageValue::Length(offset);
    svg.stroke_width = LengthPercentageValue::Length(width);
    style
}

fn px(v: f32) -> AnimatableValue {
    AnimatableValue::LengthPercentage(LengthPercentageValue::Length(v))
}

#[test]
fn a_dash_offset_is_judged_along_the_path_in_device_pixels() {
    // A path unit is 2.5 user units, a user unit 2 CSS px: 0.04 → 0.2 px.
    let j = svg_judge(2.0, Some(2.5), false);
    let style = stroked(58.0, 8.0);
    assert!(!j.differs(&style, TransitionProperty::StrokeDashoffset, &px(57.96)));
    // 0.06 → 0.3 px.
    assert!(j.differs(&style, TransitionProperty::StrokeDashoffset, &px(57.94)));
}

#[test]
fn a_dash_offset_with_an_unmeasured_path_length_or_a_non_scaling_stroke_is_exact() {
    // 0.01 path units: a tenth of the quarter pixel a judged dash would
    // need, and well over the computed-value epsilon an exact judge uses.
    let style = stroked(58.0, 8.0);
    let v = px(57.99);
    assert!(svg_judge(1.0, None, false).differs(&style, TransitionProperty::StrokeDashoffset, &v));
    assert!(svg_judge(1.0, Some(1.0), true).differs(
        &style,
        TransitionProperty::StrokeDashoffset,
        &v
    ));
}

#[test]
fn a_stroke_width_counts_its_miter_tips() {
    // The default miter limit 4 moves a tip by twice the change: 0.1 → 0.2
    // px is under, 0.13 → 0.26 px is drawn.
    let j = svg_judge(1.0, Some(1.0), false);
    let style = stroked(0.0, 8.0);
    assert!(!j.differs(&style, TransitionProperty::StrokeWidth, &px(8.1)));
    assert!(j.differs(&style, TransitionProperty::StrokeWidth, &px(8.13)));
}

#[test]
fn a_circle_radius_is_judged_through_the_viewbox() {
    let j = svg_judge(4.0, Some(1.0), false);
    let mut style = ComputedStyle::default();
    let geometry = style.svg_geometry.get_or_insert_with(Default::default);
    std::sync::Arc::make_mut(geometry).r = LengthPercentageValue::Length(10.0);
    // 0.05 × 4 = 0.2 px; 0.07 × 4 = 0.28 px.
    assert!(!j.differs(&style, TransitionProperty::R, &px(10.05)));
    assert!(j.differs(&style, TransitionProperty::R, &px(10.07)));
}

#[test]
fn a_changing_svg_percentage_is_exact() {
    let j = svg_judge(1.0, Some(1.0), false);
    let style = stroked(0.0, 8.0);
    let pct = AnimatableValue::LengthPercentage(LengthPercentageValue::Calc {
        px: 8.0,
        pct: 0.0001,
    });
    assert!(j.differs(&style, TransitionProperty::StrokeWidth, &pct));
}
