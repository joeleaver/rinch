//! Compressible replaced boxes (css-sizing-3 §5.2.2) and the intrinsic
//! contributions they answer.

use super::has_default_object_size;
use crate::node::Node;
use taffy::{MaybeResolve, ResolveOrZero};

/// Whether a replaced box is *compressible* in the min-content sense
/// (css-sizing-3 §5.2.2): its `width` or `max-width` is a percentage. (A
/// `calc()` holding one is not detected.) Its min-content contribution is then zero,
/// so `<td width="390"><img width="100%">` keeps a 390px column and the
/// picture scales into it, as in Chrome, instead of the picture's natural
/// width widening the column.
pub(crate) fn is_compressible(style: &taffy::Style) -> bool {
    let percent = |raw: taffy::CompactLength| raw.tag() == taffy::CompactLength::PERCENT_TAG;
    percent(style.size.width.into_raw()) || percent(style.max_size.width.into_raw())
}

/// The insets of a [compressible](compressed_inline_min_content) atomic
/// inline replaced element in an intrinsic measure of its line: its
/// horizontal padding plus border, and its horizontal margins. Their
/// percentages resolve against zero there (css-sizing-3 §5.2.1, cyclic
/// percentages), so a percentage counts nothing and a `calc()` its length
/// part (#2432). `None` for any other box.
fn compressed_inline_insets(node: &Node) -> Option<(f32, f32)> {
    use crate::computed_style::DimensionValue as D;
    use crate::computed_style::LengthPercentageAutoValue as M;
    use crate::computed_style::LengthPercentageValue as L;
    let tag = node.tag()?;
    if !(tag == "img" || tag == "svg" || has_default_object_size(tag)) {
        return None;
    }
    let s = &node.computed_style;
    if !matches!(s.width, D::Percent(_)) && !matches!(s.max_width, D::Percent(_)) {
        return None;
    }
    let margin = |m: M| match m {
        M::Auto | M::Percent(_) => 0.0,
        M::Length(px) | M::Calc { px, .. } => px,
    };
    let inset = |v: L| match v {
        L::Zero | L::Percent(_) => 0.0,
        L::Length(px) | L::Calc { px, .. } => px.max(0.0),
    };
    let pb = inset(s.padding_left)
        + inset(s.padding_right)
        + inset(s.border_left_width)
        + inset(s.border_right_width);
    Some((pb, margin(s.margin_left) + margin(s.margin_right)))
}

/// The width an atomic inline replaced element (an `<img>`, `<svg>`,
/// `<canvas>`, `<video>` or `<iframe>`) is lined up at in a **min-content**
/// measure of its line when it is compressible (css-sizing-3 §5.2.2: its
/// `width` or `max-width` is a percentage): its percentages resolve against
/// zero, so its content box is its length `min-width` or nothing, and the
/// line holds that plus its padding, border and margins, their percentages
/// counting nothing ([`compressed_inline_insets`]). `None` for any other box.
///
/// Why (#2398): the IFC lined an inline `<img style="max-width: 100%">` up at
/// its natural width in every measure, so a table cell holding one asked its
/// column for the picture's natural width (an 88px logo in a `width: 45pt`
/// cell made it 88 wide; Chrome 156: 60). And a percentage padding made it
/// give up and line the picture up at its natural width again (#2432).
pub(crate) fn compressed_inline_min_content(node: &Node) -> Option<f32> {
    use crate::computed_style::DimensionValue as D;
    let (pb, margins) = compressed_inline_insets(node)?;
    let s = &node.computed_style;
    let min = match s.min_width {
        D::Length(px) if s.box_sizing_border_box => (px - pb).max(0.0),
        D::Length(px) => px.max(0.0),
        _ => 0.0,
    };
    Some(min + pb + margins)
}

/// The size a compressible atomic inline replaced element laid out at
/// `layout` (its border box) is lined up at in the content measure of a box
/// being sized to fit its lines at `wrap` px, when that is narrower than its
/// margin box: its shrink-to-fit contribution `min(max-content,
/// max(min-content, wrap))`, so the line is `max(wrap, min-content)` wide.
/// With an `auto` height it is as tall as it will be once its box is that
/// wide: its `width` and `max-width` resolved against `wrap`, through its
/// ratio, so the box is sized to the line the paint layout lines it up on
/// (a picture with margins or a `max-width` over 100% overflows that line
/// and keeps its height, as in Chrome). `None` when it fits, or for any
/// other box.
///
/// Why (#2424): a measure at a definite width cannot resolve the picture's
/// percentage `max-width` (the measure is how wide its container will be),
/// so the picture was lined up at its natural width: a float, an
/// `inline-block` or an absolutely positioned box holding an inline
/// `<img width=800 style="max-width: 100%">` in a 300px container was 800
/// wide. Chrome 157 fits it to the 300px, and the picture's `max-width`
/// then resolves against that.
pub(crate) fn compressed_inline_fit(
    node: &Node,
    layout: (f32, f32),
    wrap: f32,
) -> Option<(f32, f32)> {
    use crate::computed_style::DimensionValue as D;
    use crate::computed_style::LengthPercentageValue as L;
    let (pb, margins) = compressed_inline_insets(node)?;
    let min = compressed_inline_min_content(node)?;
    let room = wrap.max(min);
    if layout.0 + margins <= room + 0.5 {
        return None;
    }
    let width = (room - margins).max(pb);
    let s = &node.computed_style;
    let height = match s.height {
        D::Auto if layout.0 - pb > 0.0 => {
            let pb_v = [
                s.padding_top,
                s.padding_bottom,
                s.border_top_width,
                s.border_bottom_width,
            ]
            .into_iter()
            .map(|v| match v {
                L::Length(px) => px.max(0.0),
                _ => 0.0,
            })
            .sum::<f32>()
            .min(layout.1);
            // A content width resolved against `wrap`, `auto` keeping the
            // one it has.
            let content = |v: f32| {
                if s.box_sizing_border_box {
                    (v - pb).max(0.0)
                } else {
                    v
                }
            };
            let resolve = |d: D| match d {
                D::Length(px) => Some(content(px)),
                D::Percent(p) => Some(content(p * wrap)),
                D::Calc { px, pct } => Some(content(px + pct * wrap)),
                _ => None,
            };
            let current = layout.0 - pb;
            let mut used = resolve(s.width).unwrap_or(current);
            if let Some(max) = resolve(s.max_width) {
                used = used.min(max);
            }
            if let Some(min) = resolve(s.min_width) {
                used = used.max(min);
            }
            pb_v + (layout.1 - pb_v) * used / current
        }
        _ => layout.1,
    };
    Some((width + margins, height))
}

/// Whether a leaf asked `inputs` is being sized to fit its content: it is
/// handed no width, and has no width of its own that resolves (a float's,
/// an absolutely positioned box's or an `inline-block`'s `auto` width, in
/// the room it may take). A leaf with a known width, or a length or
/// resolvable percentage one, is not.
pub(crate) fn sizing_to_fit(inputs: &taffy::LayoutInput, style: &taffy::Style) -> bool {
    inputs.known_dimensions.width.is_none()
        && style
            .size
            .width
            .maybe_resolve(inputs.parent_size.width, |_: *const (), _: f32| 0.0)
            .is_none()
}

/// The style a [compressible](is_compressible) replaced box is computed with
/// when it is asked for an intrinsic contribution, or `None` when it is
/// asked something else:
///
/// - **Its min-content contribution:** its percentages resolve against zero
///   (css-sizing-3 §5.2.2), so its `width` and `max-width` give way to the
///   measure ([`contribution`] answers 0) and a length `min-width` still
///   holds.
/// - **Its size at a definite width with no percentage basis** (a
///   shrink-to-fit container measuring its content): its shrink-to-fit
///   contribution `min(max-content, max(min-content, room))`, so its
///   border box is capped at the room, a length `min-width` still holding.
///
/// Why (Postrinch mail 033): `<img style="width: 800px; max-width: 100%">`
/// is compressible, but Taffy's leaf takes a length `width` as the box's
/// width before the measure runs, so the 800px reached the table's columns
/// and widened a `max-width: 640px` table to 872. Chrome 156 gives it no
/// min-content width: the table keeps 640 and the picture scales into it.
/// And (#2424) a float, `inline-block`, `fit-content` or absolutely
/// positioned box holding it in 300px was 800 wide; Chrome 156: 300.
pub(crate) fn min_content_style(
    inputs: &taffy::LayoutInput,
    style: &taffy::Style,
) -> Option<taffy::Style> {
    let asked = inputs.run_mode == taffy::RunMode::ComputeSize
        && inputs.sizing_mode == taffy::SizingMode::InherentSize
        && inputs.known_dimensions.width.is_none();
    if !asked || !is_compressible(style) {
        return None;
    }
    let mut compressed = style.clone();
    match inputs.available_space.width {
        taffy::AvailableSpace::MinContent => {
            compressed.size.width = taffy::Dimension::auto();
            compressed.max_size.width = taffy::LengthPercentageAuto::length(0.0);
        }
        taffy::AvailableSpace::Definite(room) if inputs.parent_size.width.is_none() => {
            let calc = |_: *const (), _: f32| 0.0;
            let pb = (style.padding.resolve_or_zero(None, calc)
                + style.border.resolve_or_zero(None, calc))
            .horizontal_axis_sum();
            let room = if style.box_sizing == taffy::BoxSizing::BorderBox {
                room
            } else {
                room - pb
            }
            .max(0.0);
            let max = style
                .max_size
                .width
                .maybe_resolve(None, calc)
                .map_or(room, |max: f32| max.min(room));
            compressed.max_size.width = taffy::LengthPercentageAuto::length(max);
        }
        _ => return None,
    }
    Some(compressed)
}

/// What a replaced box's measure answers: `size`, but with no width when the
/// box is asked for its min-content contribution and is
/// [compressible](is_compressible).
///
/// Not when it is asked its min-content **size** in `ContentSize` mode with
/// a percentage basis (`parent.width`): a flex item's automatic minimum size
/// in a container of definite width (css-flexbox-1 §4.5), whose percentages
/// resolve. Chrome 157 keeps a `max-width: 100%; padding: 7%` picture in a
/// 317px row 361 wide, its content box the 317 (#2700); compressed, it
/// shrank to 317. With no basis (the container's own min-content size, in a
/// table cell) it is compressed, as in Chrome.
pub(crate) fn contribution(
    size: taffy::Size<f32>,
    style: &taffy::Style,
    known: taffy::Size<Option<f32>>,
    available: taffy::Size<taffy::AvailableSpace>,
    parent: taffy::Size<Option<f32>>,
    inherent: bool,
) -> taffy::Size<f32> {
    if known.width.is_none()
        && available.width == taffy::AvailableSpace::MinContent
        && (inherent || parent.width.is_none())
        && is_compressible(style)
    {
        taffy::Size {
            width: 0.0,
            height: size.height,
        }
    } else {
        size
    }
}
