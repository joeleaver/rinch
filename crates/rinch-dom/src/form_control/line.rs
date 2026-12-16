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

use super::*;

/// The line a control's rows are counted in under `style` (module docs).
pub(crate) fn control_line_px(style: &ComputedStyle) -> f32 {
    style.line_height_px()
}
