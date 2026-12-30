//! CSS value type enums used by ComputedStyle.

mod alignment;
mod control;
mod effects;
mod image;
mod interaction;
mod layout;
mod scroll_snap;
mod scroll_spacing;
mod scrollbar;
mod text;
pub use alignment::{
    AlignKeyword, AlignValue, FlexDirectionValue, FlexWrapValue, JustifyContentValue,
    JustifyKeyword, JustifyValue,
};
pub use control::ControlStyle;
pub use effects::{BorderStyleValue, BoxShadowValue, FilterOp, TransformValue};
pub use image::{
    BackgroundLayer, BackgroundLayerGeometry, BackgroundOriginValue, BackgroundRepeatValue,
    BackgroundSizeValue, BackgroundValue, BlendModeValue, GradientStop, ImageRenderingValue,
    ObjectFitValue, RadialExtent, RadialShape,
};
pub use interaction::{CursorValue, PointerEventsValue, UserSelectValue, VisibilityValue};
pub use layout::{
    AspectRatioValue, DimensionValue, DisplayValue, IntrinsicSize, LengthPercentageAutoValue,
    LengthPercentageValue, OverflowValue, PositionValue, TablePart, UsedRatio,
};
pub use scroll_snap::{ScrollSnapAlignValue, ScrollSnapTypeValue, SnapAlign, SnapStrictness};
pub use scroll_spacing::{ScrollMarginValue, ScrollPaddingValue, ScrollSidesPx};
pub use scrollbar::{ScrollbarColorValue, ScrollbarWidthValue};
pub(crate) use text::EffectiveFontSize;
pub use text::{
    FontStyleValue, LineBreakValue, LineHeightValue, NormalLine, OverflowWrapValue, TabSizeValue,
    TextAlignValue, TextDecorationStyleValue, TextDecorationValue, TextIndentValue,
    TextOverflowValue, TextPaintValue, TextShadowValue, TextTransformValue, VerticalAlignValue,
    WhiteSpaceValue, WordBreakValue,
};

/// Custom serialization for Option<peniko::Color> as hex string
pub(crate) mod color_serde {
    use peniko::Color;
    use serde::Serializer;

    pub fn serialize<S>(color: &Option<Color>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match color {
            Some(c) => {
                // Convert to RGBA8 struct
                let rgba = c.to_rgba8();
                if rgba.a == 255 {
                    serializer
                        .serialize_str(&format!("#{:02x}{:02x}{:02x}", rgba.r, rgba.g, rgba.b))
                } else {
                    serializer.serialize_str(&format!(
                        "#{:02x}{:02x}{:02x}{:02x}",
                        rgba.r, rgba.g, rgba.b, rgba.a
                    ))
                }
            }
            None => serializer.serialize_none(),
        }
    }

    pub fn serialize_direct<S>(color: &Color, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let rgba = color.to_rgba8();
        if rgba.a == 255 {
            serializer.serialize_str(&format!("#{:02x}{:02x}{:02x}", rgba.r, rgba.g, rgba.b))
        } else {
            serializer.serialize_str(&format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                rgba.r, rgba.g, rgba.b, rgba.a
            ))
        }
    }
}
