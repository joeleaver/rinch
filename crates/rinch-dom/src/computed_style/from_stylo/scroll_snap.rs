//! `scroll-snap-type`, `scroll-snap-align` and `scroll-snap-stop` (see
//! `values::scroll_snap`).

use crate::computed_style::{ScrollSnapAlignValue, ScrollSnapTypeValue, SnapAlign, SnapStrictness};
use style::properties::ComputedValues;
use style::values::specified::box_::{
    ScrollSnapAlignKeyword, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness,
};

/// A box's computed `scroll-snap-type`, `None` for `none`.
pub(super) fn scroll_snap_type_from_stylo(cv: &ComputedValues) -> Option<ScrollSnapTypeValue> {
    let t = &cv.get_box().scroll_snap_type;
    let strictness = match t.strictness() {
        ScrollSnapStrictness::None => return None,
        ScrollSnapStrictness::Mandatory => SnapStrictness::Mandatory,
        ScrollSnapStrictness::Proximity => SnapStrictness::Proximity,
    };
    let (x, y) = match t.axis() {
        ScrollSnapAxis::X | ScrollSnapAxis::Inline => (true, false),
        ScrollSnapAxis::Y | ScrollSnapAxis::Block => (false, true),
        ScrollSnapAxis::Both => (true, true),
    };
    Some(ScrollSnapTypeValue { x, y, strictness })
}

/// A box's computed `scroll-snap-align`.
pub(super) fn scroll_snap_align_from_stylo(cv: &ComputedValues) -> ScrollSnapAlignValue {
    let a = &cv.get_box().scroll_snap_align;
    let k = |k: ScrollSnapAlignKeyword| match k {
        ScrollSnapAlignKeyword::None => SnapAlign::None,
        ScrollSnapAlignKeyword::Start => SnapAlign::Start,
        ScrollSnapAlignKeyword::End => SnapAlign::End,
        ScrollSnapAlignKeyword::Center => SnapAlign::Center,
    };
    ScrollSnapAlignValue {
        block: k(a.block()),
        inline: k(a.inline()),
    }
}

/// Whether a box's computed `scroll-snap-stop` is `always`.
pub(super) fn scroll_snap_stop_always_from_stylo(cv: &ComputedValues) -> bool {
    matches!(cv.get_box().scroll_snap_stop, ScrollSnapStop::Always)
}
