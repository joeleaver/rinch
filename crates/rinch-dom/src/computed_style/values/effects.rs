//! Border style, `filter`, `box-shadow` and `transform`: how a box is
//! drawn beyond its background.

use serde::Serialize;

use super::color_serde;

/// CSS border-style property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum BorderStyleValue {
    #[default]
    None,
    Solid,
    Dashed,
    Dotted,
    Double,
    Hidden,
    /// Top/left darkened, bottom/right lightened — a "pressed in" bevel.
    Inset,
    /// The reverse of `Inset` — top/left lightened, bottom/right darkened —
    /// a "pushed out" bevel.
    Outset,
    /// Each edge split into two halves along its thickness: the half nearer
    /// the box's outer edge takes `Inset`'s shading, the half nearer the
    /// content takes `Outset`'s — a bevel that looks carved into the page.
    Groove,
    /// The reverse split of `Groove` — a bevel that looks raised off the
    /// page.
    Ridge,
}

/// One function of a `filter` or `backdrop-filter` list (#2719), in CSS px
/// and plain numbers, as Stylo computed it. The list is applied in order,
/// each function to the output of the one before.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum FilterOp {
    /// `blur(<length>)`: a Gaussian of this standard deviation.
    Blur(f32),
    /// `brightness(<number>)`.
    Brightness(f32),
    /// `contrast(<number>)`.
    Contrast(f32),
    /// `grayscale(<number>)`, clamped to 0..=1 by Stylo.
    Grayscale(f32),
    /// `hue-rotate(<angle>)`, in degrees.
    HueRotate(f32),
    /// `invert(<number>)`, 0..=1.
    Invert(f32),
    /// `opacity(<number>)`, 0..=1.
    Opacity(f32),
    /// `saturate(<number>)`.
    Saturate(f32),
    /// `sepia(<number>)`, 0..=1.
    Sepia(f32),
    /// `drop-shadow(<color> <dx> <dy> <std-deviation>)`. The third length is
    /// the blur's **standard deviation** (Chrome 157 measures it so; a
    /// `text-shadow`'s blur radius is twice its deviation).
    DropShadow {
        offset_x: f32,
        offset_y: f32,
        std_dev: f32,
        #[serde(serialize_with = "color_serde::serialize")]
        color: Option<peniko::Color>,
    },
}

impl FilterOp {
    /// Whether this function changes no pixel: `blur(0)`, `brightness(1)`,
    /// `contrast(1)`, `saturate(1)`, `opacity(1)`, a zero `grayscale`,
    /// `sepia`, `invert` or `hue-rotate`. A `drop-shadow()` always draws.
    pub fn is_identity(&self) -> bool {
        match *self {
            FilterOp::Blur(s) => s <= 0.0,
            FilterOp::Brightness(v)
            | FilterOp::Contrast(v)
            | FilterOp::Opacity(v)
            | FilterOp::Saturate(v) => v == 1.0,
            FilterOp::Grayscale(v) | FilterOp::Sepia(v) | FilterOp::Invert(v) => v == 0.0,
            FilterOp::HueRotate(d) => d.rem_euclid(360.0) == 0.0,
            FilterOp::DropShadow { .. } => false,
        }
    }

    /// Whether this function spreads ink past the pixels it is given, so
    /// the list has to be drawn into an offscreen raster
    /// (`paint::filter`): a `blur()` with a deviation or any
    /// `drop-shadow()`.
    pub fn moves_pixels(&self) -> bool {
        match *self {
            FilterOp::Blur(s) => s > 0.0,
            FilterOp::DropShadow { .. } => true,
            _ => false,
        }
    }
}

/// A single box-shadow value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoxShadowValue {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur_radius: f32,
    pub spread_radius: f32,
    #[serde(serialize_with = "color_serde::serialize")]
    pub color: Option<peniko::Color>,
    pub inset: bool,
}

/// Pre-computed 2D affine transform.
///
/// `matrix` carries the whole transform list *except* the percentage part of
/// any `translate`, which cannot be resolved until the element's border box is
/// known. That part is not a pair of scalars bolted onto `matrix[4]`/`[5]` at
/// the end: CSS composes transform functions in list order, so a percentage
/// translate takes effect in the frame the functions *before* it establish —
/// in `rotate(45deg) translateX(50%)` the offset is rotated, and in
/// `scale(2) translateX(50%)` it is doubled (#212).
///
/// Its total contribution to the final translation is nevertheless *linear* in
/// the box's width and height, because each percentage translate contributes
/// `L·(pₓ·W, p_y·H)` for the accumulated linear part `L` in effect at its
/// position in the list. So four coefficients suffice however many translate
/// functions appear, and `compose_node_transform` resolves them with two
/// multiply-adds once the box is known.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TransformValue {
    /// Pre-computed 2D affine matrix [a, b, c, d, e, f], with the percentage
    /// part of every `translate` excluded (see the type doc).
    pub matrix: [f64; 6],
    /// Whether this is the identity transform (no-op): what paint and hit
    /// testing ask, through [`crate::Node::has_applied_transform`], to skip a
    /// transform that moves nothing. `true` for `none`, and also for a list
    /// that composes to the identity (`translateX(0)`, `rotate(0deg)`).
    pub is_identity: bool,
    /// Whether the computed value is `none` — an empty function list. This,
    /// not [`Self::is_identity`], decides a transform's side effects
    /// (#415): CSS makes any transform other than `none` a stacking context
    /// and the containing block of its absolute descendants, whatever matrix
    /// it composes to ([`crate::Node::has_transform`]). `!is_identity`
    /// implies `!is_none`.
    pub is_none: bool,
    /// The `(e, f)` contribution per unit of the element's **width**, summed
    /// over every percentage `translateX` in the list, each in its own frame.
    pub pct_translate_w: [f64; 2],
    /// The same per unit of the element's **height**, for `translateY`.
    pub pct_translate_h: [f64; 2],
    /// The function list the fields above were composed from, which is what a
    /// transition or animation interpolates (#414). Empty for `none`.
    ///
    /// Everything else — paint, hit testing, layout — reads the composed form
    /// and must go on doing so; this is kept only because CSS interpolates
    /// `rotate(0deg)` → `rotate(90deg)` as `rotate(45deg)`, which the composed
    /// matrices cannot express.
    #[serde(skip)]
    pub functions: Vec<crate::transition::TransformOp>,
    /// Whether the transform — about the element's `transform-origin`, z
    /// included — turns the element's back to the viewer
    /// ([`compose_about_origin_z`](crate::transition::compose_about_origin_z)).
    /// Only `backface-visibility: hidden` reads it (#997).
    pub back_facing: bool,
}

impl Default for TransformValue {
    fn default() -> Self {
        Self {
            matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            is_identity: true,
            is_none: true,
            pct_translate_w: [0.0, 0.0],
            pct_translate_h: [0.0, 0.0],
            functions: Vec::new(),
            back_facing: false,
        }
    }
}
