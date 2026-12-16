//! `PaintShape` dispatch onto `vello::Scene`: the fill, stroke, clip and
//! layer macros, and the free functions built on them.

use peniko::kurbo::{Affine, Rect};
use peniko::{Brush, Fill, ImageData};
use vello::Scene;

use super::fine;
use crate::paint::painter::{BlendMode, ImageSampling, PaintShape};

/// Dispatch a fill operation on a `PaintShape` to the appropriate Scene
/// method: its curves flattened by [`fine`] unless `coarse`.
macro_rules! dispatch_fill {
    ($scene:expr, $fill:expr, $transform:expr, $brush:expr, $shape:expr) => {
        dispatch_fill!($scene, $fill, $transform, $brush, None, $shape)
    };
    ($scene:expr, $fill:expr, $transform:expr, $brush:expr, $bt:expr, $shape:expr) => {
        dispatch_fill!($scene, $fill, $transform, $brush, $bt, $shape, coarse: false)
    };
    ($scene:expr, $fill:expr, $transform:expr, $brush:expr, $bt:expr, $shape:expr, coarse: $coarse:expr) => {
        match if $coarse { None } else { fine($transform, $shape) } {
            Some(f) => $scene.fill($fill, $transform, $brush, $bt, &f),
            None => match $shape {
                PaintShape::Rect(r) => $scene.fill($fill, $transform, $brush, $bt, r),
                PaintShape::RoundedRect(r) => $scene.fill($fill, $transform, $brush, $bt, r),
                PaintShape::BezPath(p) => $scene.fill($fill, $transform, $brush, $bt, p),
                PaintShape::Circle(c) => $scene.fill($fill, $transform, $brush, $bt, c),
                PaintShape::Line(l) => $scene.fill($fill, $transform, $brush, $bt, l),
            },
        }
    };
}

/// Dispatch a stroke operation on a `PaintShape` to the appropriate Scene
/// method, its curves flattened by [`fine`].
macro_rules! dispatch_stroke {
    ($scene:expr, $stroke:expr, $transform:expr, $brush:expr, $shape:expr) => {
        match fine($transform, $shape) {
            Some(f) => $scene.stroke($stroke, $transform, $brush, None, &f),
            None => match $shape {
                PaintShape::Rect(r) => $scene.stroke($stroke, $transform, $brush, None, r),
                PaintShape::RoundedRect(r) => $scene.stroke($stroke, $transform, $brush, None, r),
                PaintShape::BezPath(p) => $scene.stroke($stroke, $transform, $brush, None, p),
                PaintShape::Circle(c) => $scene.stroke($stroke, $transform, $brush, None, c),
                PaintShape::Line(l) => $scene.stroke($stroke, $transform, $brush, None, l),
            },
        }
    };
}

/// Dispatch a clip operation on a `PaintShape` to the appropriate Scene
/// method, its curves flattened by [`fine`].
macro_rules! dispatch_clip {
    ($scene:expr, $fill:expr, $transform:expr, $shape:expr) => {
        match fine($transform, $shape) {
            Some(f) => $scene.push_clip_layer($fill, $transform, &f),
            None => match $shape {
                PaintShape::Rect(r) => $scene.push_clip_layer($fill, $transform, r),
                PaintShape::RoundedRect(r) => $scene.push_clip_layer($fill, $transform, r),
                PaintShape::BezPath(p) => $scene.push_clip_layer($fill, $transform, p),
                PaintShape::Circle(c) => $scene.push_clip_layer($fill, $transform, c),
                PaintShape::Line(l) => $scene.push_clip_layer($fill, $transform, l),
            },
        }
    };
}

/// Dispatch a push_layer operation on a `PaintShape`, its curves flattened
/// by [`fine`].
macro_rules! dispatch_push_layer {
    ($scene:expr, $fill:expr, $mix:expr, $opacity:expr, $transform:expr, $shape:expr) => {
        match fine($transform, $shape) {
            Some(f) => $scene.push_layer($fill, $mix, $opacity, $transform, &f),
            None => match $shape {
                PaintShape::Rect(r) => $scene.push_layer($fill, $mix, $opacity, $transform, r),
                PaintShape::RoundedRect(r) => {
                    $scene.push_layer($fill, $mix, $opacity, $transform, r)
                }
                PaintShape::BezPath(p) => $scene.push_layer($fill, $mix, $opacity, $transform, p),
                PaintShape::Circle(c) => $scene.push_layer($fill, $mix, $opacity, $transform, c),
                PaintShape::Line(l) => $scene.push_layer($fill, $mix, $opacity, $transform, l),
            },
        }
    };
}

/// Fill `shape` with `brush` into `scene`.
pub(crate) fn fill_into(
    scene: &mut Scene,
    fill: Fill,
    transform: Affine,
    brush: &Brush,
    shape: &PaintShape,
) {
    dispatch_fill!(scene, fill, transform, brush, shape);
}

/// Push `shape` as a clip into `scene`.
pub(crate) fn push_clip_into(scene: &mut Scene, fill: Fill, transform: Affine, shape: &PaintShape) {
    dispatch_clip!(scene, fill, transform, shape);
}

/// Push a `blend` layer at `opacity` into `scene`.
pub(crate) fn push_layer_into(
    scene: &mut Scene,
    blend: BlendMode,
    opacity: f32,
    transform: Affine,
    bounds: &PaintShape,
) {
    let mix = match blend {
        BlendMode::Normal => peniko::BlendMode::from(peniko::Mix::Normal),
        BlendMode::Saturation => peniko::BlendMode::from(peniko::Mix::Saturation),
        BlendMode::Plus => peniko::BlendMode::new(peniko::Mix::Normal, peniko::Compose::Plus),
        BlendMode::DestinationIn => {
            peniko::BlendMode::new(peniko::Mix::Normal, peniko::Compose::DestIn)
        }
        BlendMode::DestinationOut => {
            peniko::BlendMode::new(peniko::Mix::Normal, peniko::Compose::DestOut)
        }
        BlendMode::Mix(mode) => peniko::BlendMode::from(peniko_mix(mode)),
    };
    dispatch_push_layer!(scene, Fill::NonZero, mix, opacity, transform, bounds);
}

/// Vello's mix for a compositing-1 blend mode (#2221).
fn peniko_mix(mode: crate::paint::painter::MixMode) -> peniko::Mix {
    use crate::paint::painter::MixMode as M;
    match mode {
        M::Multiply => peniko::Mix::Multiply,
        M::Screen => peniko::Mix::Screen,
        M::Overlay => peniko::Mix::Overlay,
        M::Darken => peniko::Mix::Darken,
        M::Lighten => peniko::Mix::Lighten,
        M::ColorDodge => peniko::Mix::ColorDodge,
        M::ColorBurn => peniko::Mix::ColorBurn,
        M::HardLight => peniko::Mix::HardLight,
        M::SoftLight => peniko::Mix::SoftLight,
        M::Difference => peniko::Mix::Difference,
        M::Exclusion => peniko::Mix::Exclusion,
        M::Hue => peniko::Mix::Hue,
        M::Saturation => peniko::Mix::Saturation,
        M::Color => peniko::Mix::Color,
        M::Luminosity => peniko::Mix::Luminosity,
    }
}

/// The device bounds of `shape` under `transform`.
pub(crate) fn shape_bounds(transform: Affine, shape: &PaintShape) -> Rect {
    transform.transform_rect_bbox(shape.control_bounds())
}

/// The brush `draw_image` fills with (#2098): Vello's default sampler
/// (`ImageQuality::Medium`, bilinear) for `ImageSampling::Auto`, exactly the
/// brush it was before, and `ImageQuality::Low` — nearest-neighbour — for
/// `image-rendering: pixelated` / `crisp-edges`. The quality is a brush
/// parameter, not part of the image Vello keeps in its atlas (keyed by the
/// blob), so one image drawn both ways is uploaded once.
pub(super) fn image_brush(image: ImageData, sampling: ImageSampling) -> peniko::ImageBrush {
    let brush = peniko::ImageBrush::new(image);
    match sampling {
        ImageSampling::Auto | ImageSampling::Smooth => brush,
        ImageSampling::Nearest => brush.with_quality(peniko::ImageQuality::Low),
    }
}
