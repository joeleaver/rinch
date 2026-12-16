//! Natural sizes: an `<svg>`'s from its attributes and `viewBox`, the default
//! object size a missing one falls back to, and an `<img>`'s once loaded.

use super::{DEFAULT_OBJECT_SIZE, contribution, measure};
use crate::computed_style::{AspectRatioValue, UsedRatio};
use crate::node::{Node, NodeContext, ReplacedMeasure};

/// An `<svg>` `width`/`height` attribute read as a CSS `<length-percentage>`
/// in which a bare number is pixels (SVG 2 §8.2, a presentation attribute):
/// the number and its unit, lowercased — empty for a bare number, `%`, or a length unit. CSS's
/// number grammar (`1e1`, `+14`, `.5`; not `5.` or `14 px`) after leading and
/// trailing ASCII whitespace. `None` for anything else, which maps nothing.
pub(crate) fn svg_length(value: &str) -> Option<(f64, String)> {
    let v = value.trim_matches(|c: char| c.is_ascii_whitespace());
    let b = v.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let int_start = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i > int_start;
    if b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        digits = true;
    }
    if !digits {
        return None;
    }
    // An exponent only when digits follow it; otherwise the `e` starts the
    // unit (`1em`).
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if b.get(j).is_some_and(u8::is_ascii_digit) {
            while b.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            i = j;
        }
    }
    let number: f64 = v[..i].parse().ok()?;
    if !number.is_finite() {
        return None;
    }
    let unit = v[i..].to_ascii_lowercase();
    let known = matches!(
        unit.as_str(),
        "" | "%"
            | "px"
            | "em"
            | "rem"
            | "ex"
            | "ch"
            | "vw"
            | "vh"
            | "vmin"
            | "vmax"
            | "cm"
            | "mm"
            | "q"
            | "in"
            | "pt"
            | "pc"
    );
    known.then_some((number, unit))
}

/// An `<svg>`'s natural size along one axis: its attribute when that is an
/// absolute length (or `em`, against its own font size), else none — a
/// percentage, a viewport or font-relative unit other than `em`, or no
/// attribute.
fn svg_natural_length(node: &Node, name: &str) -> Option<f32> {
    let (v, unit) = svg_length(node.attributes().get(name)?)?;
    let px = match unit.as_str() {
        "" | "px" => v,
        "in" => v * 96.0,
        "cm" => v * 96.0 / 2.54,
        "mm" => v * 96.0 / 25.4,
        "q" => v * 96.0 / 101.6,
        "pt" => v * 96.0 / 72.0,
        "pc" => v * 16.0,
        "em" => v * f64::from(node.computed_style.font_size),
        _ => return None,
    } as f32;
    // A negative attribute maps no property, but Chrome 155 reads it as a
    // natural size of 0: `height="-3"` alone is 300x0, beside a `viewBox`
    // the ratio still answers (`width="30" height="-3"` is 30x15).
    px.is_finite().then_some(px.max(0.0))
}

/// The measure context of an `<svg>` (#1797): CSS's default sizing of a
/// replaced element whose natural dimensions are its `width` and `height`
/// attributes ([`svg_natural_length`]) and whose natural ratio is theirs
/// when both are, else its `viewBox`'s. A missing dimension comes through the
/// ratio from the other, else from the default object size (300x150); with
/// neither dimension but a ratio the width is the containing block's
/// ([`SVG_FILL_WIDTH`]). Measured in Chrome 155: `width=14` alone is 14x150,
/// `viewBox="0 0 16 8"` alone 400x200 in a 400px block, nothing 300x150.
pub(super) fn svg_context(node: &Node) -> NodeContext {
    let view_box = node.attributes().get("viewBox").and_then(|v| {
        let n: Vec<f64> = v
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f64>())
            .collect::<Result<_, _>>()
            .ok()?;
        match n[..] {
            [_, _, w, h] if w > 0.0 && h > 0.0 && (w / h).is_finite() => Some((w / h) as f32),
            _ => None,
        }
    });
    let nw = svg_natural_length(node, "width");
    let nh = svg_natural_length(node, "height");
    // Both attributes' ratio first, the viewBox's after: Chrome 155 lays
    // `width="30" height="10" viewBox="0 0 16 16"` at `width: 60px; height:
    // auto` out 60x20.
    let ratio = match (nw, nh) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some(w / h),
        _ => view_box,
    };
    let (width, height) = default_sized(nw, nh, ratio);
    replaced(node, width, height, ratio, node.computed_style.aspect_ratio)
}

/// `node`'s [`NodeContext::Replaced`].
pub(super) fn replaced(
    node: &Node,
    width: f32,
    height: f32,
    ratio: Option<f32>,
    aspect: crate::computed_style::AspectRatioValue,
) -> NodeContext {
    NodeContext::Replaced(Box::new(ReplacedMeasure {
        node: node.id,
        width,
        height,
        ratio,
        aspect,
    }))
}

/// The natural width `svg_context` gives an `<svg>` with a ratio and no
/// natural dimension: `measure` reads it as the parent's width (less the
/// element's padding and border), or the default object size's when that is
/// not definite — which an inline `<svg>`, sized as an atomic inline, always
/// finds, so it is 300 wide where Chrome 155 fills its containing block. Infinity rather than `NaN`, so that two
/// contexts compare equal and a cascade leaves Taffy's cache alone.
pub const SVG_FILL_WIDTH: f32 = f32::INFINITY;

/// The size [`measure`] starts from for a replaced element whose natural
/// width, height and ratio are `nw`, `nh` and `ratio`, each possibly absent
/// (an `<svg>` element, #1797, or an SVG file as an image, #2111): a missing
/// dimension through the ratio from the other, else from the default object
/// size (300x150); with neither dimension but a ratio, [`SVG_FILL_WIDTH`]
/// (the containing block's width). Measured in Chrome 155 for `<svg>` and
/// Chrome 156 for `<img>`: `width=30` alone is 30x150, `viewBox="0 0 16 8"`
/// alone 400x200 in a 400px block, nothing 300x150.
pub(crate) fn default_sized(nw: Option<f32>, nh: Option<f32>, ratio: Option<f32>) -> (f32, f32) {
    let (dw, dh) = DEFAULT_OBJECT_SIZE;
    match (nw, nh, ratio) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(r)) => (w, w / r),
        (Some(w), None, None) => (w, dh),
        (None, Some(h), Some(r)) => (h * r, h),
        (None, Some(h), None) => (dw, h),
        (None, None, Some(r)) => (SVG_FILL_WIDTH, dw / r),
        (None, None, None) => (dw, dh),
    }
}

/// An `<img>`'s natural size and the ratio it is measured with: its own once
/// loaded (`natural`, [`crate::image_cache::DecodedImage::natural`]), with no
/// natural size before (`None`), and the ratio its computed `aspect-ratio`
/// makes of that ([`AspectRatioValue::used_ratio`]). A raster image has both
/// dimensions; an SVG file may lack either or both ([`default_sized`]).
pub(crate) fn image_natural_size(
    natural: Option<crate::svg_image::NaturalSize>,
    aspect: AspectRatioValue,
) -> ((f32, f32), Option<UsedRatio>) {
    match natural {
        Some(n) if n.width != Some(0.0) && n.height != Some(0.0) => (
            default_sized(n.width, n.height, n.ratio),
            aspect.used_ratio(n.ratio),
        ),
        _ => ((0.0, 0.0), aspect.used_ratio(None)),
    }
}

/// The measure answer of an `<img>` (both the root compute's and the
/// atomic-inline sizer's arms): a replaced element with its natural size and
/// ratio ([`image_natural_size`], [`measure`], [`contribution`]), except an
/// inline alt placeholder with no picture (#2309), which is an inline-block
/// of its alt text ([`crate::img_placeholder::measure_inline_alt`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn measure_image(
    natural: Option<crate::svg_image::NaturalSize>,
    aspect: AspectRatioValue,
    alt: Option<&crate::img_placeholder::AltText>,
    known: taffy::Size<Option<f32>>,
    style: &taffy::Style,
    parent: taffy::Size<Option<f32>>,
    inherent: bool,
    available: taffy::Size<taffy::AvailableSpace>,
) -> taffy::Size<f32> {
    if let (None, Some(alt)) = (natural, alt)
        && alt.inline
    {
        return crate::img_placeholder::measure_inline_alt(
            alt, known, style, parent, inherent, available,
        );
    }
    // A loaded image's own ratio unless `aspect-ratio` declares one without
    // `auto`; before it loads (or when it failed), the declared one, which is
    // the one its `width` and `height` attributes map to (#684) unless an
    // author rule replaced it (#1286); with neither, none. A style width or
    // height gives the other through the ratio, and so do `min-*`/`max-*`
    // clamps (#788, #1150).
    let (natural, ratio) = image_natural_size(natural, aspect);
    contribution(
        measure(natural, ratio, known, style, parent, inherent),
        style,
        known,
        available,
        parent,
        inherent,
    )
}
