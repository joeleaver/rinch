//! Background, mask and gradient Stylo conversion: `background-*` layers and
//! geometry, `mask-image`, and the linear, radial and conic gradients' stops.

use crate::computed_style::values::*;

use super::super::color::color_from_computed;

/// One `background-image` entry as rinch paints it: a linear, radial or
/// conic gradient, or a `url()`. `None` for `none`, a gradient with no stops
/// and an empty url.
fn background_image_from_stylo(
    image: &style::values::computed::image::Image,
    text_color: &style::color::AbsoluteColor,
) -> Option<BackgroundValue> {
    use style::values::computed::image::Image;
    use style::values::generics::image::{GenericGradient, GradientFlags};
    match image {
        Image::Gradient(boxed_gradient) => match &**boxed_gradient {
            GenericGradient::Linear {
                direction,
                items,
                flags,
                ..
            } => {
                let stops = gradient_stops_from_stylo(items, text_color);
                (!stops.is_empty()).then(|| BackgroundValue::LinearGradient {
                    angle_degrees: gradient_direction_to_angle(direction),
                    stops,
                    repeating: flags.contains(GradientFlags::REPEATING),
                })
            }
            GenericGradient::Radial {
                shape,
                position,
                items,
                flags,
                ..
            } => {
                let stops = gradient_stops_from_stylo(items, text_color);
                (!stops.is_empty()).then(|| BackgroundValue::RadialGradient {
                    stops,
                    shape: radial_shape_from_stylo(shape),
                    position_x: super::super::box_model::lp_value_from_stylo(&position.horizontal),
                    position_y: super::super::box_model::lp_value_from_stylo(&position.vertical),
                    repeating: flags.contains(GradientFlags::REPEATING),
                })
            }
            GenericGradient::Conic {
                angle,
                position,
                items,
                flags,
                ..
            } => {
                let stops = conic_stops_from_stylo(items, text_color);
                (!stops.is_empty()).then(|| BackgroundValue::ConicGradient {
                    from_degrees: angle.degrees(),
                    stops,
                    position_x: super::super::box_model::lp_value_from_stylo(&position.horizontal),
                    position_y: super::super::box_model::lp_value_from_stylo(&position.vertical),
                    repeating: flags.contains(GradientFlags::REPEATING),
                })
            }
        },
        Image::Url(url_value) => {
            let url_str = match url_value {
                style::values::computed::url::ComputedUrl::Valid(url) => url.as_str().to_string(),
                style::values::computed::url::ComputedUrl::Invalid(s) => s.to_string(),
            };
            (!url_str.is_empty()).then_some(BackgroundValue::Image { url: url_str })
        }
        _ => None,
    }
}

/// `mask-image`'s layers (#1798, #2099), each with its entries of
/// `mask-size`, `mask-position`, `mask-repeat` and `mask-origin`, a shorter
/// list repeating to the image count as the background lists do; see
/// `ComputedStyle::mask_image`. A layer with nothing to paint (`none`) is
/// left out.
pub(in crate::computed_style::from_stylo) fn mask_image_from_stylo(
    svg: &style::properties::style_structs::SVG,
    text_color: &style::color::AbsoluteColor,
) -> Vec<BackgroundLayer> {
    svg.mask_image
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, image)| {
            let image = background_image_from_stylo(image, text_color)?;
            let (repeat_x, repeat_y) = background_repeat_from_stylo(&svg.mask_repeat.0, i);
            Some(BackgroundLayer {
                image,
                geometry: BackgroundLayerGeometry {
                    size: background_size_from_stylo(&svg.mask_size.0, i),
                    position_x: background_position_from_stylo(&svg.mask_position_x.0, i),
                    position_y: background_position_from_stylo(&svg.mask_position_y.0, i),
                    repeat_x,
                    repeat_y,
                    origin: mask_origin_from_stylo(svg, i),
                },
                blend: BlendModeValue::Normal,
            })
        })
        .collect()
}

/// Layer `i`'s `mask-origin` (#2099; initial `border-box`, where
/// `background-origin`'s is `padding-box`).
fn mask_origin_from_stylo(
    svg: &style::properties::style_structs::SVG,
    i: usize,
) -> BackgroundOriginValue {
    use style::properties::longhands::mask_origin::single_value::computed_value::T;
    match nth(&svg.mask_origin.0, i) {
        Some(T::PaddingBox) => BackgroundOriginValue::PaddingBox,
        Some(T::ContentBox) => BackgroundOriginValue::ContentBox,
        _ => BackgroundOriginValue::BorderBox,
    }
}

/// The first background layer's image, else the `background-color`.
pub(in crate::computed_style::from_stylo) fn background_from_stylo(
    bg: &style::properties::style_structs::Background,
    text_color: &style::color::AbsoluteColor,
) -> BackgroundValue {
    if let Some(image) = bg
        .background_image
        .0
        .first()
        .and_then(|i| background_image_from_stylo(i, text_color))
    {
        return image;
    }
    match color_from_computed(&bg.background_color, text_color) {
        Some(c) => BackgroundValue::Color(c),
        None => BackgroundValue::None,
    }
}

/// The `background-color` painted under the first image layer, when there is
/// one `background_from_stylo` turned into an image (#468). `None` whenever
/// `background` is already the colour, and for a transparent colour, which
/// would fill nothing.
pub(in crate::computed_style::from_stylo) fn background_underlay_from_stylo(
    bg: &style::properties::style_structs::Background,
    text_color: &style::color::AbsoluteColor,
) -> Option<peniko::Color> {
    use style::values::computed::image::Image;
    // Cheap exit for the common case — no image — before rebuilding anything.
    if !matches!(
        bg.background_image.0.first(),
        Some(Image::Gradient(_) | Image::Url(_))
    ) {
        return None;
    }
    match background_from_stylo(bg, text_color) {
        BackgroundValue::None | BackgroundValue::Color(_) => None,
        _ => {
            color_from_computed(&bg.background_color, text_color).filter(|c| c.components[3] > 0.0)
        }
    }
}

/// The background layers after the first (#1142), top to bottom, each with
/// the entries of the other lists at its index. A list shorter than the
/// image list repeats (css-backgrounds-3 §2.2: index `i` takes entry
/// `i mod len`). Layers with nothing to paint are left out, so a single
/// image — or none — allocates nothing.
pub(in crate::computed_style::from_stylo) fn background_layers_from_stylo(
    bg: &style::properties::style_structs::Background,
    text_color: &style::color::AbsoluteColor,
) -> Vec<BackgroundLayer> {
    let images = &bg.background_image.0;
    if images.len() < 2 {
        return Vec::new();
    }
    images
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, image)| {
            Some(BackgroundLayer {
                image: background_image_from_stylo(image, text_color)?,
                geometry: background_geometry_from_stylo(bg, i),
                blend: background_blend_from_stylo(bg, i),
            })
        })
        .collect()
}

/// Layer `i`'s geometry, each list indexed modulo its length.
pub(in crate::computed_style::from_stylo) fn background_geometry_from_stylo(
    bg: &style::properties::style_structs::Background,
    i: usize,
) -> BackgroundLayerGeometry {
    let (repeat_x, repeat_y) = background_repeat_from_stylo(&bg.background_repeat.0, i);
    BackgroundLayerGeometry {
        size: background_size_from_stylo(&bg.background_size.0, i),
        position_x: background_position_from_stylo(&bg.background_position_x.0, i),
        position_y: background_position_from_stylo(&bg.background_position_y.0, i),
        repeat_x,
        repeat_y,
        origin: background_origin_from_stylo(bg, i),
    }
}

/// Layer `i`'s `background-blend-mode` (#2221), indexed by the layer's place
/// in the `background-image` list (a layer left out for having nothing to
/// paint keeps its index), the list repeating.
pub(in crate::computed_style::from_stylo) fn background_blend_from_stylo(
    bg: &style::properties::style_structs::Background,
    i: usize,
) -> BlendModeValue {
    use style::properties::longhands::background_blend_mode::single_value::computed_value::T;
    match nth(&bg.background_blend_mode.0, i) {
        None | Some(T::Normal) => BlendModeValue::Normal,
        Some(T::Multiply) => BlendModeValue::Multiply,
        Some(T::Screen) => BlendModeValue::Screen,
        Some(T::Overlay) => BlendModeValue::Overlay,
        Some(T::Darken) => BlendModeValue::Darken,
        Some(T::Lighten) => BlendModeValue::Lighten,
        Some(T::ColorDodge) => BlendModeValue::ColorDodge,
        Some(T::ColorBurn) => BlendModeValue::ColorBurn,
        Some(T::HardLight) => BlendModeValue::HardLight,
        Some(T::SoftLight) => BlendModeValue::SoftLight,
        Some(T::Difference) => BlendModeValue::Difference,
        Some(T::Exclusion) => BlendModeValue::Exclusion,
        Some(T::Hue) => BlendModeValue::Hue,
        Some(T::Saturation) => BlendModeValue::Saturation,
        Some(T::Color) => BlendModeValue::Color,
        Some(T::Luminosity) => BlendModeValue::Luminosity,
    }
}

/// Entry `i` of a background list, repeated to any index (§2.2).
fn nth<T>(list: &[T], i: usize) -> Option<&T> {
    (!list.is_empty()).then(|| &list[i % list.len()])
}

/// Layer `i`'s `background-size` (#468). A `NonNegativeLengthPercentage`
/// that is a genuine mixed `calc()` keeps its affine pair.
fn background_size_from_stylo(
    list: &[style::values::computed::background::BackgroundSize],
    i: usize,
) -> BackgroundSizeValue {
    use style::values::generics::background::BackgroundSize;
    use style::values::generics::length::LengthPercentageOrAuto;
    let axis = |v: &LengthPercentageOrAuto<
        style::values::computed::NonNegativeLengthPercentage,
    >| {
        match v {
            LengthPercentageOrAuto::Auto => LengthPercentageAutoValue::Auto,
            LengthPercentageOrAuto::LengthPercentage(lp) => {
                match super::super::calc::split_length_percentage(&lp.0) {
                    (px, 0.0) => LengthPercentageAutoValue::Length(px),
                    (0.0, pct) => LengthPercentageAutoValue::Percent(pct),
                    (px, pct) => LengthPercentageAutoValue::Calc { px, pct },
                }
            }
        }
    };
    match nth(list, i) {
        Some(BackgroundSize::ExplicitSize { width, height }) => BackgroundSizeValue::Explicit {
            width: axis(width),
            height: axis(height),
        },
        Some(BackgroundSize::Cover) => BackgroundSizeValue::Cover,
        Some(BackgroundSize::Contain) => BackgroundSizeValue::Contain,
        None => BackgroundSizeValue::default(),
    }
}

/// Layer `i`'s `background-position-x` or `-y` (#468). A zero length is
/// `Zero`, the unitless value that interpolates against a percentage as well
/// as a length, so an animation from `0 0` to `-200% 0` does not snap.
fn background_position_from_stylo(
    list: &[style::values::computed::LengthPercentage],
    i: usize,
) -> LengthPercentageValue {
    let Some(lp) = nth(list, i) else {
        return LengthPercentageValue::Zero;
    };
    match super::super::calc::split_length_percentage(lp) {
        (0.0, 0.0) => LengthPercentageValue::Zero,
        (px, 0.0) => LengthPercentageValue::Length(px),
        (0.0, pct) => LengthPercentageValue::Percent(pct),
        (px, pct) => LengthPercentageValue::Calc { px, pct },
    }
}

/// Layer `i`'s `background-repeat`, per axis (#468).
fn background_repeat_from_stylo(
    list: &[style::values::computed::BackgroundRepeat],
    i: usize,
) -> (BackgroundRepeatValue, BackgroundRepeatValue) {
    use style::values::specified::background::BackgroundRepeatKeyword as K;
    let one = |k: K| match k {
        K::Repeat => BackgroundRepeatValue::Repeat,
        K::Space => BackgroundRepeatValue::Space,
        K::Round => BackgroundRepeatValue::Round,
        K::NoRepeat => BackgroundRepeatValue::NoRepeat,
    };
    match nth(list, i) {
        Some(r) => (one(r.0), one(r.1)),
        None => (BackgroundRepeatValue::Repeat, BackgroundRepeatValue::Repeat),
    }
}

/// Layer `i`'s `background-origin` (#468).
fn background_origin_from_stylo(
    bg: &style::properties::style_structs::Background,
    i: usize,
) -> BackgroundOriginValue {
    use style::properties::longhands::background_origin::single_value::computed_value::T;
    match nth(&bg.background_origin.0, i) {
        Some(T::BorderBox) => BackgroundOriginValue::BorderBox,
        Some(T::ContentBox) => BackgroundOriginValue::ContentBox,
        _ => BackgroundOriginValue::PaddingBox,
    }
}

fn gradient_direction_to_angle(direction: &style::values::computed::image::LineDirection) -> f32 {
    use style::values::computed::image::LineDirection;
    use style::values::specified::position::{HorizontalPositionKeyword, VerticalPositionKeyword};
    match direction {
        LineDirection::Angle(angle) => angle.degrees(),
        LineDirection::Horizontal(h) => match *h {
            HorizontalPositionKeyword::Left => 270.0,
            HorizontalPositionKeyword::Right => 90.0,
        },
        LineDirection::Vertical(v) => match *v {
            VerticalPositionKeyword::Top => 0.0,
            VerticalPositionKeyword::Bottom => 180.0,
        },
        LineDirection::Corner(h, v) => match (h, v) {
            (HorizontalPositionKeyword::Right, VerticalPositionKeyword::Top) => 45.0,
            (HorizontalPositionKeyword::Right, VerticalPositionKeyword::Bottom) => 135.0,
            (HorizontalPositionKeyword::Left, VerticalPositionKeyword::Bottom) => 225.0,
            (HorizontalPositionKeyword::Left, VerticalPositionKeyword::Top) => 315.0,
        },
    }
}

/// A radial gradient's ending shape (#1798). `contain`/`cover` are the
/// legacy aliases of `closest-side`/`farthest-corner`.
fn radial_shape_from_stylo(shape: &style::values::computed::image::EndingShape) -> RadialShape {
    use style::values::generics::image::{
        GenericCircle, GenericEllipse, GenericEndingShape, ShapeExtent,
    };
    let extent = |e: &ShapeExtent| match e {
        ShapeExtent::ClosestSide | ShapeExtent::Contain => RadialExtent::ClosestSide,
        ShapeExtent::FarthestSide => RadialExtent::FarthestSide,
        ShapeExtent::ClosestCorner => RadialExtent::ClosestCorner,
        ShapeExtent::FarthestCorner | ShapeExtent::Cover => RadialExtent::FarthestCorner,
    };
    match shape {
        GenericEndingShape::Circle(GenericCircle::Radius(r)) => RadialShape::Circle(r.0.px()),
        GenericEndingShape::Circle(GenericCircle::Extent(e)) => RadialShape::Extent {
            circle: true,
            extent: extent(e),
        },
        GenericEndingShape::Ellipse(GenericEllipse::Radii(rx, ry)) => RadialShape::Ellipse(
            super::super::box_model::lp_value_from_stylo(&rx.0),
            super::super::box_model::lp_value_from_stylo(&ry.0),
        ),
        GenericEndingShape::Ellipse(GenericEllipse::Extent(e)) => RadialShape::Extent {
            circle: false,
            extent: extent(e),
        },
    }
}

fn gradient_stops_from_stylo(
    items: &[style::values::generics::image::GenericGradientItem<
        style::values::computed::color::Color,
        style::values::computed::LengthPercentage,
    >],
    text_color: &style::color::AbsoluteColor,
) -> Vec<GradientStop> {
    use style::values::generics::image::GenericGradientItem;

    let mut stops = Vec::new();
    for item in items.iter() {
        match item {
            GenericGradientItem::SimpleColorStop(color) => stops.push(GradientStop {
                position: None,
                color: color_from_computed(color, text_color),
            }),
            GenericGradientItem::ComplexColorStop { color, position } => stops.push(GradientStop {
                position: Some(super::super::box_model::lp_value_from_stylo(position)),
                color: color_from_computed(color, text_color),
            }),
            // Interpolation hints are not drawn (the colour midpoint stays
            // halfway between its stops).
            _ => {}
        }
    }
    stops
}

/// A conic gradient's stops (#2719), each angle carried as a share of a full
/// turn (`90deg` and `25%` are both `Percent(0.25)`), so paint places them
/// with the linear and radial gradients' stop fix-up.
fn conic_stops_from_stylo(
    items: &[style::values::generics::image::GenericGradientItem<
        style::values::computed::color::Color,
        style::values::computed::AngleOrPercentage,
    >],
    text_color: &style::color::AbsoluteColor,
) -> Vec<GradientStop> {
    use style::values::computed::AngleOrPercentage;
    use style::values::generics::image::GenericGradientItem;

    let turn = |p: &AngleOrPercentage| {
        LengthPercentageValue::Percent(match p {
            AngleOrPercentage::Percentage(pct) => pct.0,
            AngleOrPercentage::Angle(a) => a.degrees() / 360.0,
        })
    };
    let mut stops = Vec::new();
    for item in items.iter() {
        match item {
            GenericGradientItem::SimpleColorStop(color) => stops.push(GradientStop {
                position: None,
                color: color_from_computed(color, text_color),
            }),
            GenericGradientItem::ComplexColorStop { color, position } => stops.push(GradientStop {
                position: Some(turn(position)),
                color: color_from_computed(color, text_color),
            }),
            // Interpolation hints are not drawn, as for the other gradients.
            _ => {}
        }
    }
    stops
}
