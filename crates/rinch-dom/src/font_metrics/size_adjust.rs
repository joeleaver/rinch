//! `font-size-adjust` in the font metrics `ex`, `ch`, `cap` and `ic` read
//! (#3687).
//!
//! The property scales the first available font so that one of its metrics
//! (the x-height by default, or `cap-height`, `ch-width`, `ic-width`,
//! `ic-height`) is the given fraction of the computed font size, and the
//! font-relative units read that font at the size it gives. `em` keeps the
//! computed size. As Chrome 159 does it, measured on the generated axis face
//! and Inter (`tests/it/text_and_fonts/font_width_size_adjust_3687_tests.rs`
//! has the numbers):
//!
//! - The **aspect** (the metric over the size) is read at the used size
//!   itself, which an `opsz` face's metric depends on under
//!   `font-optical-sizing: auto`. So the used size is a fixed point,
//!   `factor * size / aspect(used)`. parley finds it
//!   (`parley::style::FontSizeAdjust::used_size`, Parley Fork item 28, #3700),
//!   the same function that sizes each font of the element's text, so the
//!   units and the text cannot disagree on it.
//! - The aspect, and the units read under the adjustment, are read at the
//!   author's `font-variation-settings` too, as the text is drawn (#3700):
//!   at 20px with `"wght" 900` (whose `0` is 675 units, not 475)
//!   `ch-width 0.5` gives a used size of 15.45px, as `font-weight: 900`
//!   does, so `10ex` is 80.84 (112.47 without the setting); with `"opsz"
//!   72`, `font-size-adjust: 0.6` reads the x-height at `opsz` 72 (#3719;
//!   #3687's table had these rows as if the setting were not there).
//! - The used size is **whole 1/64 px, rounded down**: Inter's x-height is
//!   0.545898 em, so `0.6` at 20px is 21.98 and Chrome's is 21.96875 (a run
//!   of a thousand `x`s is 11992.72px, a thousand of Inter's `x` advances at
//!   21.96875px). That is in **CSS** px whatever the device pixel ratio:
//!   Chrome's used sizes are identical at ratios 1, 2 and 3 (#3717).
//! - A metric the face lacks takes Chrome 159's fallback (#3717, measured on
//!   the ink test faces, `font_size_adjust_fallbacks_3717_tests.rs`): the
//!   **ascent** for the x-height of a face with no `x` glyph and for the cap
//!   height, `1` for an `x` with no ink, `0.5` for `0`, `1` for the
//!   ideographic advance (the axis face has no `水`: `ic-width 0.9` at 20px
//!   is 18px). `ic-height` reads the vertical advance, which rinch's
//!   provider never answers (it lays out no vertical text), so it is `1`
//!   for every face; Chrome agrees for a face with no `水`, and a face with a
//!   vertical metrics table is unmeasured. The units themselves fall back
//!   as Chrome's do (`crate::font_metrics`' module docs): `ch` with no `0`
//!   is half an em of the used size, `ic` with no `水` one computed em.
//!
//! The metrics of the face at that size are what the provider then scales,
//! so a `width: 10ex` under `font-size-adjust: 0.6` at 20px is `120px`
//! (Chrome: 119.9375).

use parley::setting::{FontVariation, Tag};
use style::properties::style_structs::Font as StyloFont;

use super::{EmMetrics, ResolvedFace};

/// The face's metrics under `adjust`, and the used size they apply at, for
/// `font` at `size` CSS px (module docs).
pub(super) fn used_metrics(
    face: &ResolvedFace,
    font: &StyloFont,
    size: f32,
    dpr: f32,
    adjust: parley::style::FontSizeAdjust,
) -> (EmMetrics, f32) {
    use style::properties::longhands::font_optical_sizing::computed_value::T;
    let optical = matches!(font.font_optical_sizing, T::Auto);
    let data = parley::FontData::new(face.blob.clone(), face.index);
    // The author's variations, which parley applies after the synthesis and
    // the optical size, as `ResolvedFace::location` does.
    let variations: Vec<FontVariation> = font
        .font_variation_settings
        .0
        .iter()
        .map(|v| FontVariation::new(Tag::from_bytes(v.tag.0.to_be_bytes()), v.value))
        .collect();
    let used = adjust.used_size(&data, face.font_synthesis, &variations, size, dpr, optical);
    (face.metrics_located(font, used), used)
}
