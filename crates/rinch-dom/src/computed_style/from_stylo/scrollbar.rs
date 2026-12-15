//! `scrollbar-width` and `scrollbar-color`, from the real CSS properties and
//! rinch's custom ones (see `values::scrollbar` for how the two combine).

use super::color::color_from_computed;
use super::custom_props::{SCROLLBAR_COLOR, SCROLLBAR_WIDTH, custom_property};
use crate::computed_style::{ScrollbarColorValue, ScrollbarWidthValue};
use style::properties::ComputedValues;

/// The scrollbar values an element's real CSS properties give it, each `None`
/// where that property is `auto`: there the custom property decides
/// ([`scrollbar_style`]). `scrollbar-color`'s colours are resolved against the
/// element's own `color` (a `currentcolor` thumb is that colour).
pub(crate) fn declared_scrollbar(
    cv: &ComputedValues,
) -> (Option<ScrollbarWidthValue>, Option<ScrollbarColorValue>) {
    use style::computed_values::scrollbar_width::T as Width;
    use style::values::generics::ui::ScrollbarColor;
    let width = match cv.get_ui().scrollbar_width {
        Width::Auto => None,
        Width::Thin => Some(ScrollbarWidthValue::Thin),
        Width::None => Some(ScrollbarWidthValue::None),
    };
    let color = match &cv.get_inherited_ui().scrollbar_color {
        ScrollbarColor::Auto => None,
        ScrollbarColor::Colors { thumb, track } => {
            let current = &cv.get_inherited_text().color;
            Some(ScrollbarColorValue {
                thumb: color_from_computed(thumb, current),
                track: color_from_computed(track, current),
            })
        }
    };
    (width, color)
}

/// An element's scrollbar width and colour: each real property's value where
/// it is not `auto`, the custom property's otherwise.
pub(crate) fn scrollbar_style(cv: &ComputedValues) -> (ScrollbarWidthValue, ScrollbarColorValue) {
    combine(declared_scrollbar(cv), cv)
}

/// `declared` (real properties, `None` for `auto`) over `cv`'s custom
/// properties. The custom properties are read only for a value `declared`
/// leaves open.
pub(crate) fn combine(
    declared: (Option<ScrollbarWidthValue>, Option<ScrollbarColorValue>),
    cv: &ComputedValues,
) -> (ScrollbarWidthValue, ScrollbarColorValue) {
    let width = declared.0.unwrap_or_else(|| {
        custom_property(cv, &SCROLLBAR_WIDTH, ScrollbarWidthValue::parse).unwrap_or_default()
    });
    let color = declared.1.unwrap_or_else(|| {
        custom_property(cv, &SCROLLBAR_COLOR, ScrollbarColorValue::parse).unwrap_or_default()
    });
    (width, color)
}
