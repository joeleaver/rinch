//! The height of one line of a line-sized control (#3720): what `rows`, a
//! single-line `<input>`, a closed `<select>` and a `<textarea>`'s line
//! bounds count in.
//!
//! It is the control's `line-height` against its `font-size`
//! ([`ComputedStyle::line_height_px`]). At `normal` that is the **primary
//! font's** normal line, as a browser sizes a control from the font it
//! draws the value in, not `1.2em`: Chrome 159 (`SimpleFontData::
//! LineSpacing`) rounds the font's ascent, descent and line gap to whole
//! pixels each and adds them, at the size the font is drawn at, so under
//! `font-size-adjust` at the adjusted size (#3700). The cascade reads that
//! line from the element's first available font into
//! [`ComputedStyle::normal_line`] (#3731), the one every other `normal` in
//! rinch reads too, so a control and a `<div>` of its text in the same
//! font are one line tall. Measured in Chrome 159, an `<input size=10>` at
//! `font-size: 20px; padding: 0; border: 0`: 24px in Inter, 26 at
//! `font-size-adjust: 0.6`, 20 in the generated Rinch Axis Test face, 22
//! adjusted, 26 in Space Grotesk; a `<textarea rows=3>` three of those
//! lines, a `<select>` one plus 2.
//!
//! A single-line text field's own line ([`field_line_height`], #3779) is
//! held at `normal` when its `line-height` is no taller than its font size,
//! as Blink's inner editor holds it.

use super::*;
use crate::computed_style::LineHeightValue;

/// The line a control's rows are counted in under `style` (module docs).
pub(crate) fn control_line_px(style: &ComputedStyle) -> f32 {
    style.line_height_px()
}

/// The `line-height` a single-line `<input>`'s value is laid out in (#3779):
/// its own, or `normal` where [`holds_normal_line`] says Blink's inner
/// editor puts it back. What [`field_line_px`] counts the field's content
/// height in and [`super::field_text_layout`] shapes the value with, so the
/// field is as tall as the line its text stands on.
pub(crate) fn field_line_height(node: &Node) -> LineHeightValue {
    if holds_normal_line(node) {
        LineHeightValue::Normal
    } else {
        node.computed_style.line_height
    }
}

/// The line a control at `node` is counted in: [`control_line_px`], but
/// `normal`'s for a field that [`holds_normal_line`].
pub(crate) fn field_line_px(node: &Node) -> f32 {
    let style = &node.computed_style;
    if holds_normal_line(node) {
        style.normal_line_px()
    } else {
        control_line_px(style)
    }
}

/// Whether a single-line `<input>` lays its value out at `line-height:
/// normal` whatever its own `line-height`: Blink's
/// `TextControlInnerEditorElement` does when the field's font size, rounded
/// to whole pixels (`ComputedPixelSize`, half up), is at least its line
/// height cut to whole pixels (`ComputedLineHeight`, an integer): "Do not
/// allow line-height to be smaller than our default". Measured in Chrome
/// 159, at 20px Inter (a 24px line) `10px`, `20.99px`, `1.049` and `101%`
/// make the field 24 tall and `21px` keeps 21; 13.4px (13) at `13.9px` is 16
/// and at `14px` 14, 37.5px (38) at `38.99px` 45. The font size is the
/// computed one, not the one `font-size-adjust` draws at: under `0.3`,
/// `20px` gives Inter's adjusted line, 14.
///
/// Only the types with an inner editor, those whose width is counted in
/// characters ([`super::width::input_width_factor`]: the text-like types,
/// `number` and an unknown type). A button, date or file `<input>` keeps
/// its `line-height` (a `button` at `10px` is 10 tall), and so does a
/// `<textarea>`.
pub(crate) fn holds_normal_line(node: &Node) -> bool {
    let style = &node.computed_style;
    if matches!(style.line_height, LineHeightValue::Normal)
        || !text_geometry::is_single_line(node)
        || width::input_width_factor(node).is_none()
    {
        return false;
    }
    (style.font_size + 0.5).floor() >= style.line_height_px().trunc()
}
