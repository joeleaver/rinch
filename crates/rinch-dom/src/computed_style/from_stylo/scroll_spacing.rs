//! `scroll-padding` and `scroll-margin` (see `values::scroll_spacing`).

use super::box_model::lp_auto_value_from_stylo;
use crate::computed_style::{LengthPercentageAutoValue, ScrollMarginValue, ScrollPaddingValue};
use style::properties::ComputedValues;

/// An element's computed `scroll-padding`.
pub(super) fn scroll_padding_from_stylo(cv: &ComputedValues) -> ScrollPaddingValue {
    use style::values::generics::length::LengthPercentageOrAuto;
    let side = |v: &style::values::computed::NonNegativeLengthPercentageOrAuto| match v {
        LengthPercentageOrAuto::Auto => LengthPercentageAutoValue::Auto,
        LengthPercentageOrAuto::LengthPercentage(lp) => lp_auto_value_from_stylo(&lp.0),
    };
    let p = cv.get_padding();
    ScrollPaddingValue {
        top: side(&p.scroll_padding_top),
        right: side(&p.scroll_padding_right),
        bottom: side(&p.scroll_padding_bottom),
        left: side(&p.scroll_padding_left),
    }
}

/// An element's computed `scroll-margin`.
pub(super) fn scroll_margin_from_stylo(cv: &ComputedValues) -> ScrollMarginValue {
    let m = cv.get_margin();
    ScrollMarginValue {
        top: m.scroll_margin_top.px(),
        right: m.scroll_margin_right.px(),
        bottom: m.scroll_margin_bottom.px(),
        left: m.scroll_margin_left.px(),
    }
}
