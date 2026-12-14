//! `diff_animatable` reports a change between two length-like values of any
//! kinds (#2051), and none between two equal ones. The end-to-end pins (the
//! transitions these changes start, against Chrome) are
//! `crates/rinch/tests/it/transition_percentages_2051.rs`.

use rinch_dom::computed_style::*;
use rinch_dom::transition::*;

fn changed(old: &ComputedStyle, new: &ComputedStyle) -> Vec<TransitionProperty> {
    diff_animatable(old, new)
        .into_iter()
        .map(|c| c.property)
        .collect()
}

/// Percentage → percentage, length ↔ percentage and `0` → a percentage are
/// changes on every length-like property. The differ used to see a change
/// on `width`/`height`/`margin` only between two lengths, and compared the
/// rest by their pixel part (a percentage read as 0).
#[test]
fn a_change_of_any_value_kinds_is_reported() {
    let mut old = ComputedStyle::default();
    let mut new = ComputedStyle::default();
    old.width = DimensionValue::Percent(0.2);
    new.width = DimensionValue::Percent(1.0);
    old.height = DimensionValue::Length(40.0);
    new.height = DimensionValue::Percent(0.5);
    old.padding_top = LengthPercentageValue::Zero;
    new.padding_top = LengthPercentageValue::Percent(0.1);
    old.margin_left = LengthPercentageAutoValue::Percent(0.1);
    new.margin_left = LengthPercentageAutoValue::Calc { px: 4.0, pct: 0.1 };
    old.border_radius_top_left = LengthPercentageValue::Length(0.0);
    new.border_radius_top_left = LengthPercentageValue::Percent(0.5);
    assert_eq!(
        changed(&old, &new),
        [
            TransitionProperty::Width,
            TransitionProperty::Height,
            TransitionProperty::PaddingTop,
            TransitionProperty::MarginLeft,
            TransitionProperty::BorderRadiusTopLeft,
        ]
    );
}

/// `auto` against a length is a change: `start_transitions` then starts
/// nothing (the pair is not transitionable) and cancels a running
/// transition, which it could not do while the differ saw no change.
#[test]
fn auto_against_a_length_is_a_change() {
    let mut old = ComputedStyle::default();
    let mut new = ComputedStyle::default();
    old.width = DimensionValue::Length(50.0);
    new.width = DimensionValue::Auto;
    old.margin_top = LengthPercentageAutoValue::Auto;
    new.margin_top = LengthPercentageAutoValue::Length(8.0);
    assert_eq!(
        changed(&old, &new),
        [TransitionProperty::Width, TransitionProperty::MarginTop]
    );
}

/// Equal values are no change: the same sizing keyword, the same
/// percentage, and the unitless `0` against `0px`.
#[test]
fn equal_values_are_no_change() {
    let mut old = ComputedStyle::default();
    let mut new = ComputedStyle::default();
    old.width = DimensionValue::Intrinsic(IntrinsicSize::MaxContent);
    new.width = DimensionValue::Intrinsic(IntrinsicSize::MaxContent);
    old.height = DimensionValue::Percent(0.5);
    new.height = DimensionValue::Percent(0.5);
    old.padding_left = LengthPercentageValue::Zero;
    new.padding_left = LengthPercentageValue::Length(0.0);
    assert!(changed(&old, &new).is_empty());
}
