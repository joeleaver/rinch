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
use crate::computed_style::{EffectiveFontSize, NormalLine};

/// `line-height: normal` against a font with no face yet (its key is
/// recorded and the cascade runs again), or none at all: the factor rinch
/// sizes a line by where it has no font metrics.
pub(super) const FALLBACK: f32 = 1.2;

/// The last line [`FontMetricsCache::normal_line`] found, and what it was
/// asked: the cascade asks for every element, and an element's font is
/// nearly always its parent's or its sibling's, so the next question is
/// usually this one. It saves building the key and reading the face's
/// location for it. Forgotten with the resolved faces
/// ([`FontMetricsCache::clear`]), as the answer may then be another face's.
#[derive(Debug)]
pub(super) struct LastLine {
    font: StyloFont,
    size: u32,
    dpr: u32,
    line: NormalLine,
}

impl FontMetricsCache {
    /// `font`'s normal line at `size` CSS px, per em of `size`'s effective
    /// size ([`NormalLine`]); `None` when its key is not resolved yet (it is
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
        let asked = |last: &LastLine| {
            last.size == size.to_bits() && last.dpr == dpr.to_bits() && last.font == *font
        };
        let clears = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(last) = &state.last_line
                && asked(last)
            {
                return Some(last.line);
            }
            state.clears
        };
        let (m, used) = self.lookup(font, size, dpr)?;
        // Chrome 159 reads the line at the effective size, whole hundredths,
        // not at the 1/64 px size the text is drawn at (#3860), as parley
        // does for the text's own line. Under 0.01px that size is 0 and so is
        // the line, whatever its ems: they are then the font's own, for a
        // larger `font-size` a transition writes later.
        let per_em = EffectiveFontSize::of(size)
            .em(used.effective)
            .unwrap_or(1.0);
        let line = NormalLine {
            ascent: m.ascent * per_em,
            descent: m.descent * per_em,
            line_gap: m.line_gap * per_em,
        };
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Not an answer read from a face a clear has since dropped.
        if state.clears == clears {
            state.last_line = Some(LastLine {
                font: font.clone(),
                size: size.to_bits(),
                dpr: dpr.to_bits(),
                line,
            });
        }
        Some(line)
    }
}
