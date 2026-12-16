//! The computed font feature and variation properties, and `font-width`
//! (#3687), as one [`FontSettings`] (#3305).
//!
//! The `font-variant-*` longhands map to OpenType features as CSS Fonts 4
//! §6 tabulates them, `font-kerning` to `kern`, and `font-feature-settings`
//! is appended as given, so it overrides any of them for the same tag
//! (§7.2, "Feature precedence"). What this build of Stylo does not compute
//! cannot reach here: `font-variant-caps` takes only `normal` and
//! `small-caps` in the servo build, and `font-variant-alternates`' functions
//! (`stylistic()`, `styleset()`, …) name `@font-feature-values` entries,
//! which the servo build does not parse, so only `historical-forms` maps to
//! a feature.

use crate::computed_style::font_settings::FontSettings;
use parley::setting::{FontFeature, FontVariation, Tag};
use style::values::computed::font::{
    FontVariantEastAsian as EastAsian, FontVariantLigatures as Ligatures,
    FontVariantNumeric as Numeric,
};
use style::values::specified::font::VariantAlternates;

/// `font`'s feature, variation and optical-sizing properties as the
/// settings text is shaped with.
pub(super) fn font_settings_from_stylo(
    font: &style::properties::style_structs::Font,
) -> FontSettings {
    if is_all_normal(font) {
        return FontSettings::NORMAL;
    }
    let mut features = Vec::new();
    push_ligatures(&mut features, font.font_variant_ligatures);
    push_numeric(&mut features, font.font_variant_numeric);
    push_east_asian(&mut features, font.font_variant_east_asian);
    push_keywords(&mut features, font);
    for alternate in font.font_variant_alternates.iter() {
        if matches!(alternate, VariantAlternates::HistoricalForms) {
            features.push(on(b"hist"));
        }
    }
    // Last, so a tag it names overrides the same tag from the properties
    // above. A value past a `u16` cannot be parsed (it is a non-negative
    // `<integer>`); one that large is clamped rather than wrapped.
    for setting in font.font_feature_settings.0.iter() {
        let value = setting.value.clamp(0, i32::from(u16::MAX)) as u16;
        features.push(FontFeature::new(tag(setting.tag.0), value));
    }
    let variations = font
        .font_variation_settings
        .0
        .iter()
        .map(|v| FontVariation::new(tag(v.tag.0), v.value))
        .collect();
    FontSettings::with_size_adjust(
        features,
        variations,
        optical_sizing(font),
        font_width(font),
        font_size_adjust(font),
    )
}

/// `font-size-adjust` (#3700) as parley's, `None` for `none` or a factor that
/// is not finite. Stylo has resolved `from-font` to the first available
/// font's own aspect, a number.
pub(crate) fn font_size_adjust(
    font: &style::properties::style_structs::Font,
) -> Option<parley::style::FontSizeAdjust> {
    use parley::style::FontSizeAdjust as P;
    use style::values::computed::font::FontSizeAdjust as S;
    let adjust = match font.font_size_adjust {
        S::None => return None,
        S::ExHeight(f) => P::ExHeight(f.0),
        S::CapHeight(f) => P::CapHeight(f.0),
        S::ChWidth(f) => P::ChWidth(f.0),
        S::IcWidth(f) => P::IcWidth(f.0),
        S::IcHeight(f) => P::IcHeight(f.0),
    };
    adjust.factor().is_finite().then_some(adjust)
}

/// `font-width` (`font-stretch`, #3687) as parley's width, which fontique
/// matches a family's faces against and sets a variable face's `wdth` to.
pub(crate) fn font_width(
    font: &style::properties::style_structs::Font,
) -> parley::style::FontWidth {
    parley::style::FontWidth::from_ratio(font.font_width.to_percentage().0)
}

/// `font-optical-sizing` (#3380): parley sets a face's `opsz` axis to the font
/// size under `auto`, as Chrome does.
fn optical_sizing(
    font: &style::properties::style_structs::Font,
) -> parley::style::FontOpticalSizing {
    use style::properties::longhands::font_optical_sizing::computed_value::T;
    match font.font_optical_sizing {
        T::Auto => parley::style::FontOpticalSizing::Auto,
        T::None => parley::style::FontOpticalSizing::None,
    }
}

/// Whether every property this file reads is at its initial value, so the
/// settings are `normal` without building anything. Every style resolution
/// asks, and almost every element answers yes.
fn is_all_normal(font: &style::properties::style_structs::Font) -> bool {
    use style::properties::longhands::{
        font_kerning, font_optical_sizing, font_variant_caps, font_variant_position,
    };
    font.font_variant_ligatures.is_empty()
        && font.font_variant_numeric.is_empty()
        && font.font_variant_east_asian.is_empty()
        && font.font_variant_caps == font_variant_caps::computed_value::T::Normal
        && font.font_variant_position == font_variant_position::computed_value::T::Normal
        && font.font_kerning == font_kerning::computed_value::T::Auto
        && font.font_variant_alternates.is_empty()
        && font.font_feature_settings.0.is_empty()
        && font.font_variation_settings.0.is_empty()
        && font.font_optical_sizing == font_optical_sizing::computed_value::T::Auto
        && font.font_width == style::values::computed::font::FontWidth::hundred()
        && matches!(
            font.font_size_adjust,
            style::values::computed::font::FontSizeAdjust::None
        )
}

/// A Stylo tag (four bytes packed big-endian into a `u32`) as parley's.
fn tag(packed: u32) -> Tag {
    Tag::from_bytes(packed.to_be_bytes())
}

fn on(tag: &[u8; 4]) -> FontFeature {
    FontFeature::new(Tag::new(tag), 1)
}

fn off(tag: &[u8; 4]) -> FontFeature {
    FontFeature::new(Tag::new(tag), 0)
}

/// `font-variant-ligatures`: `none` turns every ligature feature and
/// contextual alternates off; each keyword sets its own pair.
fn push_ligatures(out: &mut Vec<FontFeature>, l: Ligatures) {
    if l.contains(Ligatures::NONE) {
        out.extend([
            off(b"liga"),
            off(b"clig"),
            off(b"dlig"),
            off(b"hlig"),
            off(b"calt"),
        ]);
        return;
    }
    if l.contains(Ligatures::COMMON_LIGATURES) {
        out.extend([on(b"liga"), on(b"clig")]);
    }
    if l.contains(Ligatures::NO_COMMON_LIGATURES) {
        out.extend([off(b"liga"), off(b"clig")]);
    }
    if l.contains(Ligatures::DISCRETIONARY_LIGATURES) {
        out.push(on(b"dlig"));
    }
    if l.contains(Ligatures::NO_DISCRETIONARY_LIGATURES) {
        out.push(off(b"dlig"));
    }
    if l.contains(Ligatures::HISTORICAL_LIGATURES) {
        out.push(on(b"hlig"));
    }
    if l.contains(Ligatures::NO_HISTORICAL_LIGATURES) {
        out.push(off(b"hlig"));
    }
    if l.contains(Ligatures::CONTEXTUAL) {
        out.push(on(b"calt"));
    }
    if l.contains(Ligatures::NO_CONTEXTUAL) {
        out.push(off(b"calt"));
    }
}

/// `font-variant-numeric`: each keyword turns its one feature on.
fn push_numeric(out: &mut Vec<FontFeature>, n: Numeric) {
    const MAP: [(Numeric, &[u8; 4]); 8] = [
        (Numeric::LINING_NUMS, b"lnum"),
        (Numeric::OLDSTYLE_NUMS, b"onum"),
        (Numeric::PROPORTIONAL_NUMS, b"pnum"),
        (Numeric::TABULAR_NUMS, b"tnum"),
        (Numeric::DIAGONAL_FRACTIONS, b"frac"),
        (Numeric::STACKED_FRACTIONS, b"afrc"),
        (Numeric::ORDINAL, b"ordn"),
        (Numeric::SLASHED_ZERO, b"zero"),
    ];
    out.extend(
        MAP.iter()
            .filter(|(f, _)| n.contains(*f))
            .map(|(_, t)| on(t)),
    );
}

/// `font-variant-east-asian`: each keyword turns its one feature on.
fn push_east_asian(out: &mut Vec<FontFeature>, e: EastAsian) {
    const MAP: [(EastAsian, &[u8; 4]); 9] = [
        (EastAsian::JIS78, b"jp78"),
        (EastAsian::JIS83, b"jp83"),
        (EastAsian::JIS90, b"jp90"),
        (EastAsian::JIS04, b"jp04"),
        (EastAsian::SIMPLIFIED, b"smpl"),
        (EastAsian::TRADITIONAL, b"trad"),
        (EastAsian::FULL_WIDTH, b"fwid"),
        (EastAsian::PROPORTIONAL_WIDTH, b"pwid"),
        (EastAsian::RUBY, b"ruby"),
    ];
    out.extend(
        MAP.iter()
            .filter(|(f, _)| e.contains(*f))
            .map(|(_, t)| on(t)),
    );
}

/// The keyword properties: `font-variant-caps: small-caps` (`smcp`),
/// `font-variant-position` (`subs`/`sups`) and `font-kerning` (`kern`, off
/// for `none` and on for `normal`; `auto` leaves it to the shaper, which
/// kerns).
fn push_keywords(out: &mut Vec<FontFeature>, font: &style::properties::style_structs::Font) {
    use style::properties::longhands::{font_kerning, font_variant_caps, font_variant_position};
    if font.font_variant_caps == font_variant_caps::computed_value::T::SmallCaps {
        out.push(on(b"smcp"));
    }
    match font.font_variant_position {
        font_variant_position::computed_value::T::Sub => out.push(on(b"subs")),
        font_variant_position::computed_value::T::Super => out.push(on(b"sups")),
        font_variant_position::computed_value::T::Normal => {}
    }
    match font.font_kerning {
        font_kerning::computed_value::T::None => out.push(off(b"kern")),
        font_kerning::computed_value::T::Normal => out.push(on(b"kern")),
        font_kerning::computed_value::T::Auto => {}
    }
}
