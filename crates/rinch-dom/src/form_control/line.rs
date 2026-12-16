//! The height of one line of a line-sized control (#3720): what `rows`, a
//! single-line `<input>`, a closed `<select>` and a `<textarea>`'s line
//! bounds count in.
//!
//! At a `line-height` that is a number or a length it is that line, against
//! the control's `font-size` ([`ComputedStyle::line_height_px`]). At
//! `normal` it is the **primary font's** normal line, as a browser sizes a
//! control from the font it draws the value in, not `1.2em`: Chrome 159
//! (`SimpleFontData::LineSpacing`) rounds the font's ascent, descent and
//! line gap to whole pixels each and adds them, at the size the font is
//! drawn at, so under `font-size-adjust` at the adjusted size (#3700). That
//! is the line rinch's own text gets at `normal` too (parley's
//! `LineHeight::resolve` with `quantize`), so a control and a span of its
//! text in the same font are one line tall. Measured in Chrome 159, an
//! `<input size=10>` at `font-size: 20px; padding: 0; border: 0`: 24px in
//! Inter, 26 at `font-size-adjust: 0.6`, 20 in the generated Rinch Axis
//! Test face, 22 adjusted, 26 in Space Grotesk; a `<textarea rows=3>` three
//! of those lines, a `<select>` one plus 2.
//!
//! The primary font is the one
//! [`char_metrics`](super::primary_font::char_metrics) reads the control's
//! width from (the face the stack resolves an `x` to), and its metrics come
//! from the same cache on the node, so the line costs no shaping a control's
//! width has not already done: only a control whose width is not counted in
//! characters (a `<select>`, which is always at `normal`, or a button or
//! picker `<input>`) reads them for its line alone.

use super::*;
use crate::computed_style::LineHeightValue;

/// The line of `style` at `line-height: normal` from its primary font's
/// metrics `m`: the rounded ascent, descent and line gap at the size the
/// font is drawn at. `None` when the font is unknown (no face resolved).
pub(crate) fn normal_line_px(style: &ComputedStyle, m: &CharMetrics) -> Option<f32> {
    if m.ascent_em <= 0.0 {
        return None;
    }
    // The per-em metrics are per em of the computed size, the adjusted
    // font's included ([`char_metrics`](super::primary_font::char_metrics)).
    let size = style.font_size;
    let px = |em: f32| (em * size).round();
    Some(px(m.ascent_em) + px(m.descent_em) + px(m.leading_em))
}

/// The line `node`'s rows are counted in under `style` (see the module
/// docs): [`ComputedStyle::line_height_px`] unless the line height is
/// `normal`, which reads the primary font, from the node's cache when the
/// font has not moved ([`cached_char_metrics_of`]). `1.2em` while no face
/// resolves at all.
pub(crate) fn control_line_px_of(
    node: &Node,
    style: &ComputedStyle,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    font_generation: u64,
    perf: &crate::perf::PerfCounters,
) -> f32 {
    if !matches!(style.line_height, LineHeightValue::Normal) {
        return style.line_height_px();
    }
    let m = cached_char_metrics_of(node, style, font_cx, layout_cx, font_generation, perf);
    normal_line_px(style, &m).unwrap_or_else(|| style.line_height_px())
}

/// [`control_line_px_of`] under `node`'s own computed style.
pub(crate) fn control_line_px(
    node: &Node,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    font_generation: u64,
    perf: &crate::perf::PerfCounters,
) -> f32 {
    control_line_px_of(
        node,
        &node.computed_style,
        font_cx,
        layout_cx,
        font_generation,
        perf,
    )
}
