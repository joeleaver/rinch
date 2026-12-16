//! Images and backgrounds: `object-fit`, `image-rendering`, blend modes,
//! the background layers and the gradients they paint.

use serde::Serialize;

use super::{LengthPercentageAutoValue, LengthPercentageValue};

use super::color_serde;

/// CSS `object-fit` property for replaced elements (`<img>`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum ObjectFitValue {
    #[default]
    Fill,
    Contain,
    Cover,
    None,
    ScaleDown,
}

impl ObjectFitValue {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Contain => "contain",
            Self::Cover => "cover",
            Self::None => "none",
            Self::ScaleDown => "scale-down",
        }
    }
}

/// CSS `image-rendering` (css-images-3 §5.3, #2098): how an image drawn at
/// another size than its own is sampled. Inherited. Stylo's servo build
/// parses `auto`, `crisp-edges` (and `-moz-crisp-edges`) and `pixelated`;
/// `smooth` and the legacy `optimizeSpeed`/`optimizeQuality` are gecko-only
/// there, so such a declaration is dropped and the inherited value stays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum ImageRenderingValue {
    /// The backend's own filter (bilinear on the GPU; see
    /// [`ImageSampling::Auto`](crate::paint::painter::ImageSampling::Auto)).
    #[default]
    Auto,
    /// Nearest-neighbour, up and down: Chrome 156 draws both keywords so.
    CrispEdges,
    /// Nearest-neighbour, up and down (Chrome 156; the spec lets a
    /// downscale stay smooth, Chrome does not).
    Pixelated,
}

impl ImageRenderingValue {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::CrispEdges => "crisp-edges",
            Self::Pixelated => "pixelated",
        }
    }

    /// Whether the value asks for nearest-neighbour sampling.
    pub fn is_nearest(self) -> bool {
        !matches!(self, Self::Auto)
    }
}

/// A `<blend-mode>` (compositing-1 §9.2): one entry of
/// `background-blend-mode` (#2221). `Normal` is source-over; every other
/// keyword is a [`MixMode`](crate::paint::painter::MixMode) the painters
/// blend with ([`Self::mix`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum BlendModeValue {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendModeValue {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Multiply => "multiply",
            Self::Screen => "screen",
            Self::Overlay => "overlay",
            Self::Darken => "darken",
            Self::Lighten => "lighten",
            Self::ColorDodge => "color-dodge",
            Self::ColorBurn => "color-burn",
            Self::HardLight => "hard-light",
            Self::SoftLight => "soft-light",
            Self::Difference => "difference",
            Self::Exclusion => "exclusion",
            Self::Hue => "hue",
            Self::Saturation => "saturation",
            Self::Color => "color",
            Self::Luminosity => "luminosity",
        }
    }

    /// The mode the painters blend with, `None` for `normal`.
    pub fn mix(self) -> Option<crate::paint::painter::MixMode> {
        use crate::paint::painter::MixMode as X;
        Some(match self {
            Self::Normal => return None,
            Self::Multiply => X::Multiply,
            Self::Screen => X::Screen,
            Self::Overlay => X::Overlay,
            Self::Darken => X::Darken,
            Self::Lighten => X::Lighten,
            Self::ColorDodge => X::ColorDodge,
            Self::ColorBurn => X::ColorBurn,
            Self::HardLight => X::HardLight,
            Self::SoftLight => X::SoftLight,
            Self::Difference => X::Difference,
            Self::Exclusion => X::Exclusion,
            Self::Hue => X::Hue,
            Self::Saturation => X::Saturation,
            Self::Color => X::Color,
            Self::Luminosity => X::Luminosity,
        })
    }
}

/// CSS background value — solid color, gradient, or image URL.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub enum BackgroundValue {
    #[default]
    None,
    Color(#[serde(serialize_with = "color_serde::serialize_direct")] peniko::Color),
    /// `#[non_exhaustive]` (#1798): a gradient feature not read yet
    /// (interpolation hints, a colour space) can add a field without
    /// breaking a match.
    #[non_exhaustive]
    LinearGradient {
        angle_degrees: f32,
        stops: Vec<GradientStop>,
        /// `repeating-linear-gradient()` (#1798).
        repeating: bool,
    },
    #[non_exhaustive]
    RadialGradient {
        stops: Vec<GradientStop>,
        /// The ending shape and its size (#1798).
        shape: RadialShape,
        /// The centre, against the box's width and height (#1798).
        position_x: LengthPercentageValue,
        position_y: LengthPercentageValue,
        /// `repeating-radial-gradient()` (#1798).
        repeating: bool,
    },
    /// `conic-gradient()` / `repeating-conic-gradient()` (#2719): colours
    /// swept clockwise about a centre, starting from the `from` angle.
    #[non_exhaustive]
    ConicGradient {
        /// The `from <angle>`, clockwise from straight up, in degrees.
        from_degrees: f32,
        /// The stops. A stop's angle is carried as a share of a full turn
        /// (`LengthPercentageValue::Percent`, so `90deg` and `25%` are both
        /// `Percent(0.25)`); a conic stop never has a length.
        stops: Vec<GradientStop>,
        /// The centre (`at <position>`), against the box's width and height.
        position_x: LengthPercentageValue,
        position_y: LengthPercentageValue,
        /// `repeating-conic-gradient()`.
        repeating: bool,
    },
    /// A background image loaded from a URL or file path.
    Image {
        url: String,
    },
}

/// `background-size` of the first background layer (#468).
///
/// `Explicit` carries `auto` per axis as `LengthPercentageAutoValue::Auto`,
/// so the initial value `auto auto` is `Explicit { Auto, Auto }`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum BackgroundSizeValue {
    Explicit {
        width: LengthPercentageAutoValue,
        height: LengthPercentageAutoValue,
    },
    Cover,
    Contain,
}

impl Default for BackgroundSizeValue {
    fn default() -> Self {
        Self::Explicit {
            width: LengthPercentageAutoValue::Auto,
            height: LengthPercentageAutoValue::Auto,
        }
    }
}

/// One axis of `background-repeat` (#468). `space` and `round` are carried
/// but painted as `repeat` — see `paint::background`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum BackgroundRepeatValue {
    #[default]
    Repeat,
    Space,
    Round,
    NoRepeat,
}

/// `background-origin`: the box the image is positioned and sized in (#468).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum BackgroundOriginValue {
    BorderBox,
    #[default]
    PaddingBox,
    ContentBox,
}

/// How one background layer is sized, positioned and tiled: the per-layer
/// entries of `background-size`, `-position`, `-repeat` and `-origin` (#468,
/// #1142).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct BackgroundLayerGeometry {
    pub size: BackgroundSizeValue,
    pub position_x: LengthPercentageValue,
    pub position_y: LengthPercentageValue,
    pub repeat_x: BackgroundRepeatValue,
    pub repeat_y: BackgroundRepeatValue,
    pub origin: BackgroundOriginValue,
}

/// A `background-image` layer below the first (#1142): its image and the
/// entries of the other background lists at its index, each list repeated
/// to the number of images (css-backgrounds-3 §2.2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BackgroundLayer {
    /// `LinearGradient`, `RadialGradient`, `ConicGradient` or `Image`, never `None` or
    /// `Color`: a layer with nothing rinch can paint is not kept.
    pub image: BackgroundValue,
    pub geometry: BackgroundLayerGeometry,
    /// Its `background-blend-mode` entry (#2221): how it blends with the
    /// layers and the colour under it. Always `Normal` for a `mask-image`
    /// layer.
    pub blend: BlendModeValue,
}

/// A gradient color stop. `#[non_exhaustive]`, as the gradient variants
/// are (#1798).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct GradientStop {
    /// Where the stop is along the gradient line (a percentage of its
    /// length, a length, or both). `None` for a stop written without a
    /// position, which paint places between its neighbours
    /// (css-images-3 §3.5.3). Resolved against the line's length at paint
    /// (#1798: a length used to be read as a hundredth of the line, so
    /// `31px` was `31%`).
    pub position: Option<LengthPercentageValue>,
    #[serde(serialize_with = "color_serde::serialize")]
    pub color: Option<peniko::Color>,
}

/// A radial gradient's ending shape (#1798).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum RadialShape {
    /// `circle <length>`.
    Circle(f32),
    /// An ellipse with explicit radii, each against the box's width and
    /// height.
    Ellipse(LengthPercentageValue, LengthPercentageValue),
    /// A circle or ellipse sized to an extent keyword.
    Extent { circle: bool, extent: RadialExtent },
}

/// A radial gradient's size keyword (#1798).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum RadialExtent {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
}
