//! Style diffing — detect which animatable properties changed.

use peniko::Color;

use crate::computed_style::svg::{SvgGeometry, SvgStyle};
use crate::computed_style::{
    BackgroundValue, ComputedStyle, DimensionValue, LengthPercentageAutoValue,
    LengthPercentageValue, TransformValue,
};

use super::types::{AnimatableTransform, AnimatableValue, PropertyChange, TransitionProperty};

/// Compare two ComputedStyles and return changes in animatable properties.
pub fn diff_animatable(old: &ComputedStyle, new: &ComputedStyle) -> Vec<PropertyChange> {
    let mut changes = Vec::new();

    // Opacity
    if !approx_eq(old.opacity, new.opacity) {
        changes.push(PropertyChange {
            property: TransitionProperty::Opacity,
            old_value: AnimatableValue::Float(old.opacity),
            new_value: AnimatableValue::Float(new.opacity),
        });
    }

    // Visibility (#759) — discrete, interpolated by `interpolate_visibility`.
    if old.visibility != new.visibility {
        changes.push(PropertyChange {
            property: TransitionProperty::Visibility,
            old_value: AnimatableValue::Visibility(old.visibility),
            new_value: AnimatableValue::Visibility(new.visibility),
        });
    }

    // Background color
    if let (BackgroundValue::Color(old_c), BackgroundValue::Color(new_c)) =
        (&old.background, &new.background)
        && !colors_equal(*old_c, *new_c)
    {
        changes.push(PropertyChange {
            property: TransitionProperty::BackgroundColor,
            old_value: AnimatableValue::Color(*old_c),
            new_value: AnimatableValue::Color(*new_c),
        });
    }

    // Text color
    if let (Some(old_c), Some(new_c)) = (old.color, new.color)
        && !colors_equal(old_c, new_c)
    {
        changes.push(PropertyChange {
            property: TransitionProperty::Color,
            old_value: AnimatableValue::Color(old_c),
            new_value: AnimatableValue::Color(new_c),
        });
    }

    // Border colors
    diff_option_color(
        &mut changes,
        TransitionProperty::BorderTopColor,
        old.border_top_color,
        new.border_top_color,
    );
    diff_option_color(
        &mut changes,
        TransitionProperty::BorderRightColor,
        old.border_right_color,
        new.border_right_color,
    );
    diff_option_color(
        &mut changes,
        TransitionProperty::BorderBottomColor,
        old.border_bottom_color,
        new.border_bottom_color,
    );
    diff_option_color(
        &mut changes,
        TransitionProperty::BorderLeftColor,
        old.border_left_color,
        new.border_left_color,
    );

    // Width, Height
    diff_dimension(
        &mut changes,
        TransitionProperty::Width,
        &old.width,
        &new.width,
    );
    diff_dimension(
        &mut changes,
        TransitionProperty::Height,
        &old.height,
        &new.height,
    );

    // Background position (#468)
    diff_lp(
        &mut changes,
        TransitionProperty::BackgroundPositionX,
        &old.background_position_x,
        &new.background_position_x,
    );
    diff_lp(
        &mut changes,
        TransitionProperty::BackgroundPositionY,
        &old.background_position_y,
        &new.background_position_y,
    );

    // Padding
    diff_lp(
        &mut changes,
        TransitionProperty::PaddingTop,
        &old.padding_top,
        &new.padding_top,
    );
    diff_lp(
        &mut changes,
        TransitionProperty::PaddingRight,
        &old.padding_right,
        &new.padding_right,
    );
    diff_lp(
        &mut changes,
        TransitionProperty::PaddingBottom,
        &old.padding_bottom,
        &new.padding_bottom,
    );
    diff_lp(
        &mut changes,
        TransitionProperty::PaddingLeft,
        &old.padding_left,
        &new.padding_left,
    );

    // Margin
    diff_lpa(
        &mut changes,
        TransitionProperty::MarginTop,
        &old.margin_top,
        &new.margin_top,
    );
    diff_lpa(
        &mut changes,
        TransitionProperty::MarginRight,
        &old.margin_right,
        &new.margin_right,
    );
    diff_lpa(
        &mut changes,
        TransitionProperty::MarginBottom,
        &old.margin_bottom,
        &new.margin_bottom,
    );
    diff_lpa(
        &mut changes,
        TransitionProperty::MarginLeft,
        &old.margin_left,
        &new.margin_left,
    );

    // Border widths
    diff_lp(
        &mut changes,
        TransitionProperty::BorderTopWidth,
        &old.border_top_width,
        &new.border_top_width,
    );
    diff_lp(
        &mut changes,
        TransitionProperty::BorderRightWidth,
        &old.border_right_width,
        &new.border_right_width,
    );
    diff_lp(
        &mut changes,
        TransitionProperty::BorderBottomWidth,
        &old.border_bottom_width,
        &new.border_bottom_width,
    );
    diff_lp(
        &mut changes,
        TransitionProperty::BorderLeftWidth,
        &old.border_left_width,
        &new.border_left_width,
    );

    // Border radius: each corner is its horizontal and vertical radius
    // together (#977).
    for (prop, (ox, oy), (nx, ny)) in [
        (
            TransitionProperty::BorderRadiusTopLeft,
            (&old.border_radius_top_left, &old.border_radius_top_left_y),
            (&new.border_radius_top_left, &new.border_radius_top_left_y),
        ),
        (
            TransitionProperty::BorderRadiusTopRight,
            (&old.border_radius_top_right, &old.border_radius_top_right_y),
            (&new.border_radius_top_right, &new.border_radius_top_right_y),
        ),
        (
            TransitionProperty::BorderRadiusBottomRight,
            (
                &old.border_radius_bottom_right,
                &old.border_radius_bottom_right_y,
            ),
            (
                &new.border_radius_bottom_right,
                &new.border_radius_bottom_right_y,
            ),
        ),
        (
            TransitionProperty::BorderRadiusBottomLeft,
            (
                &old.border_radius_bottom_left,
                &old.border_radius_bottom_left_y,
            ),
            (
                &new.border_radius_bottom_left,
                &new.border_radius_bottom_left_y,
            ),
        ),
    ] {
        diff_corner_radius(&mut changes, prop, (ox, oy), (nx, ny));
    }

    // `min-*`, `max-*`, the insets, the gaps and `flex-basis` (#3399).
    for property in LAYOUT_SIZING {
        if let (Some(old_value), Some(new_value)) = (
            super::layout_props::read(old, property),
            super::layout_props::read(new, property),
        ) {
            diff_exact(&mut changes, property, old_value, new_value);
        }
    }

    // Font size
    if !approx_eq(old.font_size, new.font_size) {
        changes.push(PropertyChange {
            property: TransitionProperty::FontSize,
            old_value: AnimatableValue::Float(old.font_size),
            new_value: AnimatableValue::Float(new.font_size),
        });
    }

    // Transform
    if !transforms_equal(&old.transform, &new.transform) {
        changes.push(PropertyChange {
            property: TransitionProperty::Transform,
            old_value: AnimatableValue::Transform(AnimatableTransform::from_style(&old.transform)),
            new_value: AnimatableValue::Transform(AnimatableTransform::from_style(&new.transform)),
        });
    }

    // SVG's paint properties (#3308), between two styles of an SVG element.
    if let (Some(old), Some(new)) = (&old.svg, &new.svg)
        && !std::sync::Arc::ptr_eq(old, new)
    {
        diff_svg(old, new, &mut changes);
    }
    if let (Some(old), Some(new)) = (&old.svg_geometry, &new.svg_geometry)
        && !std::sync::Arc::ptr_eq(old, new)
    {
        diff_svg_geometry(old, new, &mut changes);
    }

    changes
}

/// The properties [`super::layout_props`] reads, in the order the differ
/// reports them.
const LAYOUT_SIZING: [TransitionProperty; 11] = [
    TransitionProperty::MinWidth,
    TransitionProperty::MinHeight,
    TransitionProperty::MaxWidth,
    TransitionProperty::MaxHeight,
    TransitionProperty::FlexBasis,
    TransitionProperty::Top,
    TransitionProperty::Right,
    TransitionProperty::Bottom,
    TransitionProperty::Left,
    TransitionProperty::RowGap,
    TransitionProperty::ColumnGap,
];

/// [`diff_animatable`] for SVG's paint properties.
fn diff_svg(old: &SvgStyle, new: &SvgStyle, changes: &mut Vec<PropertyChange>) {
    use AnimatableValue as V;
    let pairs = [
        (
            TransitionProperty::Fill,
            V::SvgPaint(old.fill),
            V::SvgPaint(new.fill),
        ),
        (
            TransitionProperty::Stroke,
            V::SvgPaint(old.stroke),
            V::SvgPaint(new.stroke),
        ),
        (
            TransitionProperty::FillOpacity,
            V::Float(old.fill_opacity),
            V::Float(new.fill_opacity),
        ),
        (
            TransitionProperty::StrokeOpacity,
            V::Float(old.stroke_opacity),
            V::Float(new.stroke_opacity),
        ),
        (
            TransitionProperty::StrokeWidth,
            V::LengthPercentage(old.stroke_width),
            V::LengthPercentage(new.stroke_width),
        ),
        (
            TransitionProperty::StrokeDasharray,
            V::DashArray(old.stroke_dasharray.clone()),
            V::DashArray(new.stroke_dasharray.clone()),
        ),
        (
            TransitionProperty::StrokeDashoffset,
            V::LengthPercentage(old.stroke_dashoffset),
            V::LengthPercentage(new.stroke_dashoffset),
        ),
    ];
    for (property, old_value, new_value) in pairs {
        if !old_value.same_computed_value(&new_value) {
            changes.push(PropertyChange {
                property,
                old_value,
                new_value,
            });
        }
    }
}

/// [`diff_animatable`] for SVG's geometry properties (#3308).
fn diff_svg_geometry(old: &SvgGeometry, new: &SvgGeometry, changes: &mut Vec<PropertyChange>) {
    use AnimatableValue as V;
    use TransitionProperty as P;
    let pairs = [
        (
            P::Cx,
            V::LengthPercentage(old.cx),
            V::LengthPercentage(new.cx),
        ),
        (
            P::Cy,
            V::LengthPercentage(old.cy),
            V::LengthPercentage(new.cy),
        ),
        (P::R, V::LengthPercentage(old.r), V::LengthPercentage(new.r)),
        (
            P::Rx,
            V::LengthPercentageAuto(old.rx),
            V::LengthPercentageAuto(new.rx),
        ),
        (
            P::Ry,
            V::LengthPercentageAuto(old.ry),
            V::LengthPercentageAuto(new.ry),
        ),
        (P::X, V::LengthPercentage(old.x), V::LengthPercentage(new.x)),
        (P::Y, V::LengthPercentage(old.y), V::LengthPercentage(new.y)),
        (P::D, V::Path(old.d.clone()), V::Path(new.d.clone())),
    ];
    for (property, old_value, new_value) in pairs {
        if !old_value.same_computed_value(&new_value) {
            changes.push(PropertyChange {
                property,
                old_value,
                new_value,
            });
        }
    }
}

/// The tolerance every animatable comparison in this module uses: two computed
/// lengths within a thousandth of a pixel are the same value.
///
/// `types::AnimatableValue::same_computed_value` shares it, so that "the differ
/// saw a change" and "a running transition is already serving that change"
/// (css-transitions-1 §3) are decided on one notion of sameness.
pub(super) fn approx_eq(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

pub(super) fn colors_equal(a: Color, b: Color) -> bool {
    let a = a.to_rgba8();
    let b = b.to_rgba8();
    a.r == b.r && a.g == b.g && a.b == b.b && a.a == b.a
}

fn diff_option_color(
    changes: &mut Vec<PropertyChange>,
    prop: TransitionProperty,
    old: Option<Color>,
    new: Option<Color>,
) {
    if let (Some(a), Some(b)) = (old, new)
        && !colors_equal(a, b)
    {
        changes.push(PropertyChange {
            property: prop,
            old_value: AnimatableValue::Color(a),
            new_value: AnimatableValue::Color(b),
        });
    }
}

/// Pushes a change when `old` and `new` are not the same computed value
/// ([`AnimatableValue::same_computed_value`]).
///
/// Every length-like property is compared this way (#2051), whatever its two
/// values' kinds. The differ used to start a transition on width, height and
/// margin only between two lengths, and to compare padding, border widths and
/// corner radii by `to_px()`, which reads a percentage as 0. So a meter whose
/// fill moved `20%` → `100%` jumped to the end, and `padding: 0` → `10%` saw no
/// change at all, where Chrome eases both (a length against a percentage as a
/// `calc()`, #767).
///
/// Whether the change then *starts* a transition is not decided here:
/// `start_transitions` asks [`AnimatableValue::transitionable`], so a pair
/// such as `auto` against a length starts none, and cancels a running one so
/// the after-change value stands (css-transitions-1 §3, items 1 and 4.2).
fn diff_exact(
    changes: &mut Vec<PropertyChange>,
    property: TransitionProperty,
    old_value: AnimatableValue,
    new_value: AnimatableValue,
) {
    if !old_value.same_computed_value(&new_value) {
        changes.push(PropertyChange {
            property,
            old_value,
            new_value,
        });
    }
}

fn diff_dimension(
    changes: &mut Vec<PropertyChange>,
    prop: TransitionProperty,
    old: &DimensionValue,
    new: &DimensionValue,
) {
    diff_exact(
        changes,
        prop,
        AnimatableValue::Dimension(*old),
        AnimatableValue::Dimension(*new),
    );
}

/// A corner's two radii as one change, so the two halves of a corner start,
/// retarget and finish together.
fn diff_corner_radius(
    changes: &mut Vec<PropertyChange>,
    prop: TransitionProperty,
    old: (&LengthPercentageValue, &LengthPercentageValue),
    new: (&LengthPercentageValue, &LengthPercentageValue),
) {
    diff_exact(
        changes,
        prop,
        AnimatableValue::CornerRadius(*old.0, *old.1),
        AnimatableValue::CornerRadius(*new.0, *new.1),
    );
}

/// Padding, border widths and `background-position` (#468, which first
/// compared a position exactly, since one is as often a percentage as a
/// length).
fn diff_lp(
    changes: &mut Vec<PropertyChange>,
    prop: TransitionProperty,
    old: &LengthPercentageValue,
    new: &LengthPercentageValue,
) {
    diff_exact(
        changes,
        prop,
        AnimatableValue::LengthPercentage(*old),
        AnimatableValue::LengthPercentage(*new),
    );
}

fn diff_lpa(
    changes: &mut Vec<PropertyChange>,
    prop: TransitionProperty,
    old: &LengthPercentageAutoValue,
    new: &LengthPercentageAutoValue,
) {
    diff_exact(
        changes,
        prop,
        AnimatableValue::LengthPercentageAuto(*old),
        AnimatableValue::LengthPercentageAuto(*new),
    );
}

/// Whether a transform changed, by the rule a running transition's end value
/// is compared with: see [`lists_equivalent`](super::transform::lists_equivalent).
/// Comparing the composed matrices instead missed a full turn —
/// `rotate(0deg)` and `rotate(360deg)` compose to the same matrix (#414).
fn transforms_equal(a: &TransformValue, b: &TransformValue) -> bool {
    super::transform::lists_equivalent(&a.functions, &b.functions)
}
