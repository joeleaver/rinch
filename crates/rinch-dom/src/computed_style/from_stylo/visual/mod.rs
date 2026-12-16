//! Visual property Stylo conversion functions: visibility, cursor, pointer-events,
//! z-index, transforms, text-shadow, background/gradients, filters.

use crate::computed_style::values::*;

use super::color::color_from_computed;

mod background;
mod filter;
mod transform;

pub(super) use background::*;
pub(super) use filter::*;
pub(super) use transform::*;

pub(super) fn visibility_from_stylo(
    vis: &style::properties::longhands::visibility::computed_value::T,
) -> VisibilityValue {
    use style::properties::longhands::visibility::computed_value::T as Vis;
    match *vis {
        Vis::Visible => VisibilityValue::Visible,
        Vis::Hidden => VisibilityValue::Hidden,
        Vis::Collapse => VisibilityValue::Collapse,
    }
}

pub(super) fn object_fit_from_stylo(
    fit: &style::properties::longhands::object_fit::computed_value::T,
) -> ObjectFitValue {
    use style::properties::longhands::object_fit::computed_value::T as ObjFit;
    match *fit {
        ObjFit::Fill => ObjectFitValue::Fill,
        ObjFit::Contain => ObjectFitValue::Contain,
        ObjFit::Cover => ObjectFitValue::Cover,
        ObjFit::None => ObjectFitValue::None,
        ObjFit::ScaleDown => ObjectFitValue::ScaleDown,
    }
}

/// `image-rendering` (#2098). Stylo's servo build has three keywords.
pub(super) fn image_rendering_from_stylo(
    v: &style::properties::longhands::image_rendering::computed_value::T,
) -> ImageRenderingValue {
    use style::properties::longhands::image_rendering::computed_value::T as R;
    match *v {
        R::Auto => ImageRenderingValue::Auto,
        R::CrispEdges => ImageRenderingValue::CrispEdges,
        R::Pixelated => ImageRenderingValue::Pixelated,
    }
}

pub(super) fn aspect_ratio_from_stylo(
    ar: &style::values::computed::position::AspectRatio,
) -> AspectRatioValue {
    use style::values::generics::position::PreferredRatio;
    let ratio = match &ar.ratio {
        PreferredRatio::None => None,
        PreferredRatio::Ratio(r) => {
            let (w, h) = ((r.0).0, (r.1).0);
            let v = w / h;
            // A degenerate ratio behaves as `auto` (css-sizing-4 §2).
            (w > 0.0 && h > 0.0 && v.is_finite() && v > 0.0).then_some(v)
        }
    };
    AspectRatioValue {
        auto: ar.auto,
        ratio,
    }
}

pub(super) fn cursor_from_stylo(cursor: &style::values::specified::ui::CursorKind) -> CursorValue {
    use style::values::specified::ui::CursorKind;
    match *cursor {
        CursorKind::Auto => CursorValue::Auto,
        CursorKind::Default => CursorValue::Default,
        CursorKind::Pointer => CursorValue::Pointer,
        CursorKind::Text => CursorValue::Text,
        CursorKind::Move => CursorValue::Move,
        CursorKind::NotAllowed => CursorValue::NotAllowed,
        CursorKind::Crosshair => CursorValue::Crosshair,
        CursorKind::Grab => CursorValue::Grab,
        CursorKind::Grabbing => CursorValue::Grabbing,
        CursorKind::ColResize => CursorValue::ColResize,
        CursorKind::RowResize => CursorValue::RowResize,
        CursorKind::NResize => CursorValue::NResize,
        CursorKind::SResize => CursorValue::SResize,
        CursorKind::EResize => CursorValue::EResize,
        CursorKind::WResize => CursorValue::WResize,
        CursorKind::NeResize => CursorValue::NeResize,
        CursorKind::NwResize => CursorValue::NwResize,
        CursorKind::SeResize => CursorValue::SeResize,
        CursorKind::SwResize => CursorValue::SwResize,
        CursorKind::EwResize => CursorValue::EwResize,
        CursorKind::NsResize => CursorValue::NsResize,
        CursorKind::Wait => CursorValue::Wait,
        CursorKind::Progress => CursorValue::Progress,
        CursorKind::Help => CursorValue::Help,
        CursorKind::ZoomIn => CursorValue::ZoomIn,
        CursorKind::ZoomOut => CursorValue::ZoomOut,
        CursorKind::None => CursorValue::None,
        _ => CursorValue::Auto,
    }
}

pub(super) fn pointer_events_from_stylo(
    pe: &style::values::specified::ui::PointerEvents,
) -> PointerEventsValue {
    use style::values::specified::ui::PointerEvents;
    match *pe {
        PointerEvents::None => PointerEventsValue::None,
        _ => PointerEventsValue::Auto,
    }
}

/// `user-select` (#2231). Stylo's servo build parses all five keywords (and
/// `-moz-none` as `none`), with the `-webkit-` and `-moz-` spellings as
/// aliases of the one longhand.
///
/// `contain` is read as `auto`. Chrome 156 does not support it
/// (`CSS.supports("user-select", "contain")` is false), so it drops the
/// declaration, and a lone `user-select: contain` computes as if nothing were
/// declared. Stylo has already accepted the declaration by the time it gets
/// here, so where Chrome would let an earlier or less specific declaration win
/// (`user-select: none; user-select: contain` is `none` there) rinch computes
/// `auto`.
pub(super) fn user_select_from_stylo(
    us: style::values::specified::ui::UserSelect,
) -> UserSelectValue {
    use style::values::specified::ui::UserSelect;
    match us {
        UserSelect::Text => UserSelectValue::Text,
        UserSelect::None => UserSelectValue::None,
        UserSelect::Auto | UserSelect::Contain => UserSelectValue::Auto,
        UserSelect::All => UserSelectValue::All,
    }
}

pub(super) fn z_index_from_stylo(z: &style::values::computed::ZIndex) -> Option<i32> {
    use style::values::generics::position::ZIndex;
    match z {
        ZIndex::Integer(val) => Some(*val),
        ZIndex::Auto => None,
    }
}

pub(super) fn text_shadow_from_stylo(
    shadows: &style::properties::longhands::text_shadow::computed_value::T,
    text_color: &style::color::AbsoluteColor,
) -> Vec<TextShadowValue> {
    shadows
        .0
        .iter()
        .map(|s| {
            let color = color_from_computed(&s.color, text_color);
            TextShadowValue {
                offset_x: s.horizontal.px(),
                offset_y: s.vertical.px(),
                blur_radius: s.blur.0.px(),
                color,
            }
        })
        .collect()
}

pub(super) fn box_shadow_from_stylo(
    shadows: &style::properties::longhands::box_shadow::computed_value::T,
    text_color: &style::color::AbsoluteColor,
) -> Vec<BoxShadowValue> {
    shadows
        .0
        .iter()
        .map(|s| {
            let color = color_from_computed(&s.base.color, text_color);
            BoxShadowValue {
                offset_x: s.base.horizontal.px(),
                offset_y: s.base.vertical.px(),
                blur_radius: s.base.blur.0.px(),
                spread_radius: s.spread.px(),
                color,
                inset: s.inset,
            }
        })
        .collect()
}
