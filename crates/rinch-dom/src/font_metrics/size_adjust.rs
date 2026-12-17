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
//! - The **aspect** (the metric over the size) depends on the size an `opsz`
//!   face is read at under `font-optical-sizing: auto`. Chrome 159 takes
//!   three steps of `factor / aspect(previous) * size` from the computed
//!   size, each reading the aspect at the optical size of the step before,
//!   and uses the third: not the fixed point, which an aspect that moves
//!   fast with the size is left short of (#3782). A step finds again a font
//!   an earlier step made when their effective sizes share a key, and reads
//!   its aspect as Chrome reads a font's metrics (#3834; Parley Fork items
//!   30 and 32 have the rounding and the measurements). On the axis face at 20px `ch-width
//!   0.659` steps 27.73, 25.17, 25.94: the used size is 25.9375px and `10ch`
//!   is 132.796875, where the fixed point gives 25.78 and 131.75. parley
//!   finds it (`parley::style::FontSizeAdjust::used_size`, Parley Fork
//!   items 28 and 30), the same function that sizes each font of the
//!   element's text, so the units and the text cannot disagree on it.
//! - Each face keeps the used sizes it gave (#3781): a search reads the
//!   face's metrics three times, each at a new location, and every element
//!   of a page in one font at one size asks the same question. The key is
//!   all the search reads beyond the face ([`UsedKey`]); the least recently
//!   used of [`super::USED_SIZES_PER_FACE`] goes first.
//! - The aspect, and the units read under the adjustment, are read at the
//!   author's `font-variation-settings` too, as the text is drawn (#3700):
//!   at 20px with `"wght" 900` (whose `0` is 675 units, not 475)
//!   `ch-width 0.5` gives a used size of 15.45px, as `font-weight: 900`
//!   does, so `10ex` is 80.84 (112.47 without the setting); with `"opsz"
//!   72`, `font-size-adjust: 0.6` reads the x-height at `opsz` 72 (#3719;
//!   #3687's table had these rows as if the setting were not there).
//! - The used size is **two sizes** ([`Used`], #3833): the **effective**
//!   size, whole hundredths of a px rounded down, and the **drawn** size,
//!   that in whole 1/64 px, rounded down. Inter's x-height is 0.545898 em,
//!   so `0.6` at 20px is 21.98 effective and 21.96875 drawn (a run of a
//!   thousand `x`s is 11992.72px, a thousand of Inter's `x` advances at
//!   21.96875px). Chrome reads the heights (`ex`, `cap`) at the effective
//!   size, Inter's `10ex` 119.984375, and the advances (`ch`, `ic`) as
//!   `FreeType`'s linear advances at the drawn size, its `10ch` 138.578125
//!   (`super::scale`). Both are in **CSS** px whatever the device pixel
//!   ratio: Chrome's used sizes are identical at ratios 1, 2 and 3 (#3717).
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
//! so a `width: 10ex` under `font-size-adjust: 0.6` at 20px on the axis face
//! is Chrome's 119.9375. Over #3832's matrix on the axis face (1764 cases),
//! 5289 of the 5292 `10ch`, `10ex` and `10cap` widths are Chrome's to the
//! 1/64 px (`font_size_adjust_chrome_matrix_3833_tests.rs`).

use std::sync::atomic::{AtomicU64, Ordering};

use parley::setting::{FontVariation, Tag};
use style::properties::style_structs::Font as StyloFont;

use super::{EmMetrics, ResolvedFace};

/// What a face's used size is found from, beyond the face: the adjustment's
/// basis and factor, the computed size, the device pixel ratio (a measured
/// glyph is hinted in device pixels), the optical sizing and the author's
/// variations, as bits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct UsedKey {
    basis: u8,
    factor: u32,
    size: u32,
    dpr: u32,
    optical: bool,
    variations: Vec<(u32, u32)>,
}

impl UsedKey {
    fn of(
        adjust: parley::style::FontSizeAdjust,
        size: f32,
        dpr: f32,
        optical: bool,
        variations: &[FontVariation],
    ) -> Self {
        use parley::style::FontSizeAdjust as A;
        let basis = match adjust {
            A::ExHeight(_) => 0,
            A::CapHeight(_) => 1,
            A::ChWidth(_) => 2,
            A::IcWidth(_) => 3,
            A::IcHeight(_) => 4,
        };
        Self {
            basis,
            factor: adjust.factor().to_bits(),
            size: size.to_bits(),
            dpr: dpr.to_bits(),
            optical,
            variations: variations
                .iter()
                .map(|v| (u32::from_be_bytes(v.tag.to_bytes()), v.value.to_bits()))
                .collect(),
        }
    }
}

/// The size a face's metrics apply at: the computed size, or under a
/// `font-size-adjust` the used size it gives, whose effective size Chrome
/// reads heights at and whose drawn size it reads advances at (#3833).
#[derive(Clone, Copy, Debug)]
pub(super) enum Used {
    Computed(f32),
    Adjusted(parley::style::UsedSize),
}

impl Used {
    /// The size the face's text is drawn at, and its line read at. With no
    /// adjustment that is the computed size: rinch shapes unadjusted text
    /// there, not at Chrome's 1/64 px size (#3860), and its `normal` line
    /// must stay the line that text is laid out in.
    pub(super) fn drawn(self) -> f32 {
        match self {
            Self::Computed(size) => size,
            Self::Adjusted(used) => used.size,
        }
    }

    /// The sizes Chrome 159 reads the font-relative units at (#3847): with
    /// no adjustment too, its font is made at the effective size (the
    /// computed size in whole hundredths) and set at that in whole 1/64 px
    /// (`UsedSize::made_at`, Parley Fork item 33).
    pub(super) fn units(self) -> parley::style::UsedSize {
        match self {
            Self::Computed(size) => parley::style::UsedSize::made_at(size),
            Self::Adjusted(used) => used,
        }
    }
}

/// The face's metrics under `adjust`, and the used size they apply at, for
/// `font` at `size` CSS px (module docs). A used size the face's memo does
/// not hold is searched for, and adds one to `searches`.
pub(super) fn used_metrics(
    face: &ResolvedFace,
    font: &StyloFont,
    size: f32,
    dpr: f32,
    adjust: parley::style::FontSizeAdjust,
    searches: &AtomicU64,
) -> (EmMetrics, Used) {
    use style::properties::longhands::font_optical_sizing::computed_value::T;
    let optical = matches!(font.font_optical_sizing, T::Auto);
    // The author's variations, which parley applies after the synthesis and
    // the optical size, as `ResolvedFace::location` does.
    let variations: Vec<FontVariation> = font
        .font_variation_settings
        .0
        .iter()
        .map(|v| FontVariation::new(Tag::from_bytes(v.tag.0.to_be_bytes()), v.value))
        .collect();
    let key = UsedKey::of(adjust, size, dpr, optical, &variations);
    let found = face
        .used
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key);
    let used = found.unwrap_or_else(|| {
        searches.fetch_add(1, Ordering::Relaxed);
        let data = parley::FontData::new(face.blob.clone(), face.index);
        let used = adjust.used_size(&data, face.font_synthesis, &variations, size, dpr, optical);
        face.used
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, used);
        used
    });
    // At the optical size of the size the font was made for, which is not
    // always the drawn size (Parley Fork item 32).
    (
        face.metrics_located(font, used.optical_size),
        Used::Adjusted(used),
    )
}
