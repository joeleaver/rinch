//! The layout properties of #3399 — `min-width`/`min-height`,
//! `max-width`/`max-height`, the insets (`top`, `right`, `bottom`, `left`),
//! the gaps (`row-gap`, `column-gap`) and `flex-basis` — read from a style as
//! animatable values and written back to one.
//!
//! One table for every site that needs a value of them: the differ
//! ([`super::diff_animatable`]), the writer ([`super::apply_value_to_style`]),
//! an implicit `@keyframes` stop (`animation::keyframes::base_style_value`) and
//! the presented value an animation's next sample is judged against
//! (`animation::visible::presented`).
//!
//! Each property's keyword is carried as a keyword, so that it never
//! interpolates with a length — Chrome's rule, and css-values-4's: `auto` (the
//! sizes' minimum, `flex-basis`, the insets), `none` (the maximums, which
//! `ComputedStyle` holds as `DimensionValue::Auto`), `content` and the sizing
//! keywords (`flex-basis`, `DimensionValue::Intrinsic`), and a gap's `normal`.
//! A gap is a `LengthPercentageAuto` here, whose `Auto` is that `normal`:
//! `ComputedStyle::gap_row` holds `normal` as the `0` it lays out as, and
//! `gap_row_normal` keeps the keyword. A pair such as `auto` → `40px` is then
//! not transitionable, and the value applies at once
//! (`AnimatableValue::transitionable`), as for `width: auto` (#3398).

use crate::computed_style::{
    ComputedStyle, DimensionValue, LengthPercentageAutoValue as Lpa, LengthPercentageValue as Lp,
};

use super::types::{AnimatableValue, TransitionProperty as P};

/// `style`'s value of `property`, or `None` for a property that is not one of
/// this module's ([`P::is_layout_sizing`]).
pub(crate) fn read(style: &ComputedStyle, property: P) -> Option<AnimatableValue> {
    use AnimatableValue as V;
    Some(match property {
        P::MinWidth => V::Dimension(style.min_width),
        P::MinHeight => V::Dimension(style.min_height),
        P::MaxWidth => V::Dimension(style.max_width),
        P::MaxHeight => V::Dimension(style.max_height),
        P::FlexBasis => V::Dimension(style.flex_basis),
        P::Top => V::LengthPercentageAuto(style.top),
        P::Right => V::LengthPercentageAuto(style.right),
        P::Bottom => V::LengthPercentageAuto(style.bottom),
        P::Left => V::LengthPercentageAuto(style.left),
        P::RowGap => V::LengthPercentageAuto(gap(style.gap_row, style.gap_row_normal)),
        P::ColumnGap => V::LengthPercentageAuto(gap(style.gap_column, style.gap_column_normal)),
        _ => return None,
    })
}

/// Writes `value` into `style`'s field for `property`. A value of another kind
/// than the property's is not written.
///
/// The sizes and the gaps cannot be negative, so a value an overshooting
/// easing takes below zero is clamped to `0`, as CSS clamps an interpolated
/// value to the property's range (css-values-4 §3.4.3). A `calc()`'s parts
/// are written as they are: its consumer floors the resolved length. The
/// insets may be negative and are never clamped.
pub(crate) fn write(style: &mut ComputedStyle, property: P, value: &AnimatableValue) {
    match (property, value) {
        (P::MinWidth, AnimatableValue::Dimension(d)) => style.min_width = non_negative(*d),
        (P::MinHeight, AnimatableValue::Dimension(d)) => style.min_height = non_negative(*d),
        (P::MaxWidth, AnimatableValue::Dimension(d)) => style.max_width = non_negative(*d),
        (P::MaxHeight, AnimatableValue::Dimension(d)) => style.max_height = non_negative(*d),
        (P::FlexBasis, AnimatableValue::Dimension(d)) => style.flex_basis = non_negative(*d),
        (P::Top, AnimatableValue::LengthPercentageAuto(v)) => style.top = *v,
        (P::Right, AnimatableValue::LengthPercentageAuto(v)) => style.right = *v,
        (P::Bottom, AnimatableValue::LengthPercentageAuto(v)) => style.bottom = *v,
        (P::Left, AnimatableValue::LengthPercentageAuto(v)) => style.left = *v,
        (P::RowGap, AnimatableValue::LengthPercentageAuto(v)) => {
            (style.gap_row, style.gap_row_normal) = from_gap(*v);
        }
        (P::ColumnGap, AnimatableValue::LengthPercentageAuto(v)) => {
            (style.gap_column, style.gap_column_normal) = from_gap(*v);
        }
        _ => {}
    }
}

/// A gap as this module carries it: `normal` as `Auto`, a length or a
/// percentage as itself.
fn gap(value: Lp, normal: bool) -> Lpa {
    if normal {
        return Lpa::Auto;
    }
    match value {
        Lp::Zero => Lpa::Length(0.0),
        Lp::Length(v) => Lpa::Length(v),
        Lp::Percent(v) => Lpa::Percent(v),
        Lp::Calc { px, pct } => Lpa::Calc { px, pct },
    }
}

/// [`gap`] undone, clamped to the gap's range: the value and whether it is
/// `normal`.
fn from_gap(value: Lpa) -> (Lp, bool) {
    match value {
        Lpa::Auto => (Lp::Zero, true),
        Lpa::Length(v) => (Lp::Length(v.max(0.0)), false),
        Lpa::Percent(v) => (Lp::Percent(v.max(0.0)), false),
        Lpa::Calc { px, pct } => (Lp::Calc { px, pct }, false),
    }
}

/// A size clamped to its range, `0` and up.
fn non_negative(d: DimensionValue) -> DimensionValue {
    match d {
        DimensionValue::Length(v) => DimensionValue::Length(v.max(0.0)),
        DimensionValue::Percent(v) => DimensionValue::Percent(v.max(0.0)),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every property this module claims reads a value and writes it back
    /// unchanged, its keyword included.
    #[test]
    fn every_property_round_trips() {
        let mut style = ComputedStyle {
            min_width: DimensionValue::Length(10.0),
            max_height: DimensionValue::Percent(0.5),
            flex_basis: DimensionValue::Calc { px: 4.0, pct: 0.25 },
            top: Lpa::Length(-3.0),
            left: Lpa::Percent(0.1),
            gap_row: Lp::Length(8.0),
            gap_row_normal: false,
            ..ComputedStyle::default()
        };
        let all = [
            P::MinWidth,
            P::MinHeight,
            P::MaxWidth,
            P::MaxHeight,
            P::Top,
            P::Right,
            P::Bottom,
            P::Left,
            P::RowGap,
            P::ColumnGap,
            P::FlexBasis,
        ];
        for p in all {
            assert!(p.is_layout_sizing(), "{p:?}");
            let before = read(&style, p).unwrap_or_else(|| panic!("{p:?} reads"));
            write(&mut style, p, &before);
            let after = read(&style, p).unwrap();
            assert!(
                before.same_computed_value(&after),
                "{p:?}: {before:?} → {after:?}"
            );
        }
        assert!(read(&style, P::Width).is_none());
    }

    /// `normal` is not the `0px` it lays out as: the two do not interpolate.
    #[test]
    fn a_normal_gap_is_a_keyword_and_a_zero_gap_a_length() {
        let normal = ComputedStyle::default();
        let zero = ComputedStyle {
            gap_column: Lp::Length(0.0),
            gap_column_normal: false,
            ..ComputedStyle::default()
        };
        let to = AnimatableValue::LengthPercentageAuto(Lpa::Length(20.0));
        let from_normal = read(&normal, P::ColumnGap).unwrap();
        let from_zero = read(&zero, P::ColumnGap).unwrap();
        assert!(!from_normal.transitionable(&to));
        assert!(from_zero.transitionable(&to));
        assert!(!from_normal.same_computed_value(&from_zero));
    }

    /// An overshooting easing never writes a negative size or gap; an inset
    /// may go negative.
    #[test]
    fn sizes_and_gaps_clamp_at_zero_and_insets_do_not() {
        let mut style = ComputedStyle::default();
        write(
            &mut style,
            P::MinWidth,
            &AnimatableValue::Dimension(DimensionValue::Length(-4.0)),
        );
        write(
            &mut style,
            P::RowGap,
            &AnimatableValue::LengthPercentageAuto(Lpa::Percent(-0.1)),
        );
        write(
            &mut style,
            P::Top,
            &AnimatableValue::LengthPercentageAuto(Lpa::Length(-4.0)),
        );
        assert_eq!(style.min_width, DimensionValue::Length(0.0));
        assert_eq!(style.gap_row, Lp::Percent(0.0));
        assert!(!style.gap_row_normal);
        assert_eq!(style.top, Lpa::Length(-4.0));
    }
}
