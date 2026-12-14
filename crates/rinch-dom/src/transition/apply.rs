//! Apply interpolated transition values back to ComputedStyle.

use crate::computed_style::{BackgroundValue, ComputedStyle};

use super::types::{AnimatableValue, TransitionProperty};

/// Write an interpolated AnimatableValue into the correct ComputedStyle field.
pub fn apply_value_to_style(
    style: &mut ComputedStyle,
    prop: TransitionProperty,
    value: &AnimatableValue,
) {
    match (prop, value) {
        (TransitionProperty::Opacity, AnimatableValue::Float(v)) => {
            style.opacity = *v;
        }
        (TransitionProperty::BackgroundColor, AnimatableValue::Color(c)) => {
            style.background = BackgroundValue::Color(*c);
        }
        (TransitionProperty::Color, AnimatableValue::Color(c)) => {
            style.color = Some(*c);
        }
        (TransitionProperty::BorderTopColor, AnimatableValue::Color(c)) => {
            style.border_top_color = Some(*c);
        }
        (TransitionProperty::BorderRightColor, AnimatableValue::Color(c)) => {
            style.border_right_color = Some(*c);
        }
        (TransitionProperty::BorderBottomColor, AnimatableValue::Color(c)) => {
            style.border_bottom_color = Some(*c);
        }
        (TransitionProperty::BorderLeftColor, AnimatableValue::Color(c)) => {
            style.border_left_color = Some(*c);
        }
        (TransitionProperty::Width, AnimatableValue::Dimension(d)) => {
            style.width = *d;
        }
        (TransitionProperty::Height, AnimatableValue::Dimension(d)) => {
            style.height = *d;
        }
        (TransitionProperty::PaddingTop, AnimatableValue::LengthPercentage(lp)) => {
            style.padding_top = *lp;
        }
        (TransitionProperty::PaddingRight, AnimatableValue::LengthPercentage(lp)) => {
            style.padding_right = *lp;
        }
        (TransitionProperty::PaddingBottom, AnimatableValue::LengthPercentage(lp)) => {
            style.padding_bottom = *lp;
        }
        (TransitionProperty::PaddingLeft, AnimatableValue::LengthPercentage(lp)) => {
            style.padding_left = *lp;
        }
        (TransitionProperty::MarginTop, AnimatableValue::LengthPercentageAuto(lpa)) => {
            style.margin_top = *lpa;
        }
        (TransitionProperty::MarginRight, AnimatableValue::LengthPercentageAuto(lpa)) => {
            style.margin_right = *lpa;
        }
        (TransitionProperty::MarginBottom, AnimatableValue::LengthPercentageAuto(lpa)) => {
            style.margin_bottom = *lpa;
        }
        (TransitionProperty::MarginLeft, AnimatableValue::LengthPercentageAuto(lpa)) => {
            style.margin_left = *lpa;
        }
        (TransitionProperty::BorderTopWidth, AnimatableValue::LengthPercentage(lp)) => {
            style.border_top_width = *lp;
        }
        (TransitionProperty::BorderRightWidth, AnimatableValue::LengthPercentage(lp)) => {
            style.border_right_width = *lp;
        }
        (TransitionProperty::BorderBottomWidth, AnimatableValue::LengthPercentage(lp)) => {
            style.border_bottom_width = *lp;
        }
        (TransitionProperty::BorderLeftWidth, AnimatableValue::LengthPercentage(lp)) => {
            style.border_left_width = *lp;
        }
        (TransitionProperty::BorderRadiusTopLeft, AnimatableValue::CornerRadius(x, y)) => {
            style.border_radius_top_left = *x;
            style.border_radius_top_left_y = *y;
        }
        (TransitionProperty::BorderRadiusTopRight, AnimatableValue::CornerRadius(x, y)) => {
            style.border_radius_top_right = *x;
            style.border_radius_top_right_y = *y;
        }
        (TransitionProperty::BorderRadiusBottomRight, AnimatableValue::CornerRadius(x, y)) => {
            style.border_radius_bottom_right = *x;
            style.border_radius_bottom_right_y = *y;
        }
        (TransitionProperty::BorderRadiusBottomLeft, AnimatableValue::CornerRadius(x, y)) => {
            style.border_radius_bottom_left = *x;
            style.border_radius_bottom_left_y = *y;
        }
        (TransitionProperty::FontSize, AnimatableValue::Float(v)) => {
            style.font_size = *v;
        }
        (TransitionProperty::Transform, AnimatableValue::Transform(tf)) => {
            style.transform = tf.to_style(style.transform_origin_z as f64);
        }
        (TransitionProperty::Visibility, AnimatableValue::Visibility(v)) => {
            style.visibility = *v;
        }
        (TransitionProperty::BackgroundPositionX, AnimatableValue::LengthPercentage(lp)) => {
            style.background_position_x = *lp;
        }
        (TransitionProperty::BackgroundPositionY, AnimatableValue::LengthPercentage(lp)) => {
            style.background_position_y = *lp;
        }
        (prop, value) if prop.is_layout_sizing() => {
            super::layout_props::write(style, prop, value);
        }
        (prop, value) if prop.is_svg() => apply_svg(style, prop, value),
        (prop, value) if prop.is_svg_geometry() => apply_svg_geometry(style, prop, value),
        _ => {}
    }
}

/// [`apply_value_to_style`] for SVG's paint properties (#3308). An element
/// with no SVG style is no SVG element, and nothing of it is written.
fn apply_svg(style: &mut ComputedStyle, prop: TransitionProperty, value: &AnimatableValue) {
    let Some(svg) = style.svg.as_mut() else {
        return;
    };
    let svg = std::sync::Arc::make_mut(svg);
    match (prop, value) {
        (TransitionProperty::Fill, AnimatableValue::SvgPaint(p)) => svg.fill = *p,
        (TransitionProperty::Stroke, AnimatableValue::SvgPaint(p)) => svg.stroke = *p,
        (TransitionProperty::FillOpacity, AnimatableValue::Float(v)) => {
            svg.fill_opacity = v.clamp(0.0, 1.0);
        }
        (TransitionProperty::StrokeOpacity, AnimatableValue::Float(v)) => {
            svg.stroke_opacity = v.clamp(0.0, 1.0);
        }
        (TransitionProperty::StrokeWidth, AnimatableValue::LengthPercentage(lp)) => {
            svg.stroke_width = *lp;
        }
        (TransitionProperty::StrokeDasharray, AnimatableValue::DashArray(d)) => {
            svg.stroke_dasharray = d.clone();
        }
        (TransitionProperty::StrokeDashoffset, AnimatableValue::LengthPercentage(lp)) => {
            svg.stroke_dashoffset = *lp;
        }
        _ => {}
    }
}

/// [`apply_value_to_style`] for SVG's geometry properties (#3308). An
/// element with no SVG geometry is no SVG element, and nothing of it is
/// written. A radius below zero (an overshooting easing) is clamped to `0`,
/// as CSS clamps an interpolated value to the property's range.
fn apply_svg_geometry(
    style: &mut ComputedStyle,
    prop: TransitionProperty,
    value: &AnimatableValue,
) {
    use crate::computed_style::{LengthPercentageAutoValue as Lpa, LengthPercentageValue as Lp};
    let Some(geometry) = style.svg_geometry.as_mut() else {
        return;
    };
    let g = std::sync::Arc::make_mut(geometry);
    let radius = |r: &Lp| match *r {
        Lp::Length(v) => Lp::Length(v.max(0.0)),
        Lp::Percent(v) => Lp::Percent(v.max(0.0)),
        other => other,
    };
    let radius_auto = |r: &Lpa| match *r {
        Lpa::Length(v) => Lpa::Length(v.max(0.0)),
        Lpa::Percent(v) => Lpa::Percent(v.max(0.0)),
        other => other,
    };
    match (prop, value) {
        (TransitionProperty::Cx, AnimatableValue::LengthPercentage(v)) => g.cx = *v,
        (TransitionProperty::Cy, AnimatableValue::LengthPercentage(v)) => g.cy = *v,
        (TransitionProperty::R, AnimatableValue::LengthPercentage(v)) => g.r = radius(v),
        (TransitionProperty::Rx, AnimatableValue::LengthPercentageAuto(v)) => {
            g.rx = radius_auto(v);
        }
        (TransitionProperty::Ry, AnimatableValue::LengthPercentageAuto(v)) => {
            g.ry = radius_auto(v);
        }
        (TransitionProperty::X, AnimatableValue::LengthPercentage(v)) => g.x = *v,
        (TransitionProperty::Y, AnimatableValue::LengthPercentage(v)) => g.y = *v,
        (TransitionProperty::D, AnimatableValue::Path(p)) => g.d = p.clone(),
        _ => {}
    }
}
