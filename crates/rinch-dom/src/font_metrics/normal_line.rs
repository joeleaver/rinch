//! `line-height: normal` from the first available font (#3695, #3731).
//!
//! One answer for every reader: `lh` and `rlh` (Stylo, through the
//! provider's `query_normal_line_height`) and rinch's own
//! [`ComputedStyle::normal_line`](crate::computed_style::ComputedStyle::normal_line),
//! which a `vertical-align` percentage, a list marker's leading, an empty
//! line box and a caret read. The face is the key's first available font
//! (module docs of [`super`]), so a stack whose first family has no face
//! reads the next one's (`NoSuchFont, Inter` is Inter's line in Chrome 159),
//! and one with none the generic fallback `parley_font_family` appends.

use style::properties::style_structs::Font as StyloFont;

use super::FontMetricsCache;
use crate::computed_style::NormalLine;

/// `line-height: normal` against a font with no face yet (its key is
/// recorded and the cascade runs again), or none at all: the factor rinch
/// sizes a line by where it has no font metrics.
pub(super) const FALLBACK: f32 = 1.2;

impl FontMetricsCache {
    /// `font`'s normal line at `size` CSS px, per em of `size`
    /// ([`NormalLine`]); `None` when its key is not resolved yet (it is
    /// recorded, for [`Self::resolve_pending`]), it found no face, or the
    /// size is not a positive number.
    ///
    /// The metrics are the face's at the location its text is read at, and
    /// under a `font-size-adjust` at the used size the adjustment gives
    /// (#3687): Inter at 20px under `font-size-adjust: 0.6` is 26px in
    /// Chrome 159, Space Grotesk 31px.
    pub(crate) fn normal_line(&self, font: &StyloFont, size: f32, dpr: f32) -> Option<NormalLine> {
        if !(size.is_finite() && size > 0.0) {
            return None;
        }
        let (m, used) = self.lookup(font, size, dpr)?;
        let per_em = used / size;
        Some(NormalLine {
            ascent: m.ascent * per_em,
            descent: m.descent * per_em,
            line_gap: m.line_gap * per_em,
        })
    }
}
