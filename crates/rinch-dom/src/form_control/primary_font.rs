//! A text control's **primary font** metrics (#1177, #3720): what its
//! `size`/`cols` width is counted in ([`super::width`]), where an `<input>`'s
//! baseline stands ([`super::input_baseline`]) and its line at
//! `line-height: normal` ([`super::control_line_px`]), read once and kept on
//! the node.

use super::*;
use width::MAX_TRUSTED_AVG_PER_ZERO;

/// A font's text-control metrics, in em: the OS/2 `xAvgCharWidth` (`avg_em`)
/// and the `head` table's `xMax - xMin` (`max_em`), or — for a face whose
/// average Chrome does not trust — the advance of its `0` and no extent. What
/// Chrome sizes a control from (`SimpleFontData::AvgCharWidth` /
/// `MaxCharWidth`, or the width of `0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CharMetrics {
    /// The average character width, per em.
    pub(crate) avg_em: f32,
    /// The widest glyph extent (`xMax - xMin`), per em; 0 when the average is
    /// the `0` fallback, which Chrome sizes with no extent term.
    pub(crate) max_em: f32,
    /// Whether `avg_em` is the OS/2 average (`true`) or the `0` fallback.
    /// Chrome rounds only the former (`max(avg, round(avg))`).
    pub(crate) from_os2: bool,
    /// The primary font's ascent and descent, per em (0 when unknown): where
    /// an `<input>`'s centred line puts its baseline, which lines it up in
    /// the line around it (#663, [`input_baseline`]).
    pub(crate) ascent_em: f32,
    pub(crate) descent_em: f32,
    /// The primary font's line gap, per em (0 when unknown): with the ascent
    /// and descent, the control's line at `line-height: normal` (#3720,
    /// [`control_line_px`]).
    pub(crate) leading_em: f32,
    /// The font size the metrics were read at when they hold at that size
    /// only, `None` when they scale with it (#3720): a face with an `opsz`
    /// axis under `font-optical-sizing: auto`, whose MVAR moves the ascent,
    /// descent and line gap with the size. A `font-size-adjust` alone does
    /// not: the size it gives is the computed one times a ratio of the
    /// font's (#3700). [`cached_char_metrics_of`] reads them again at
    /// another size only then.
    pub(crate) read_at: Option<f32>,
}

/// [`char_metrics`] for `node`'s style, from the node's cache when its font
/// family, weight and style have not moved since, and no face has been
/// registered on the document since (`font_generation`,
/// `RinchDocument::note_fonts_registered`).
pub(super) fn cached_char_metrics(
    node: &Node,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    font_generation: u64,
    perf: &crate::perf::PerfCounters,
) -> CharMetrics {
    cached_char_metrics_of(
        node,
        &node.computed_style,
        font_cx,
        layout_cx,
        font_generation,
        perf,
    )
}

/// [`cached_char_metrics`] for `style`, which need not be `node`'s computed
/// style yet: the cascade asks it of the style it is about to write
/// ([`apply_line_bounds`], #3720). The cache is
/// keyed on the font properties alone, so the measure that follows, under
/// the same style, finds it.
pub(super) fn cached_char_metrics_of(
    node: &Node,
    style: &ComputedStyle,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    font_generation: u64,
    perf: &crate::perf::PerfCounters,
) -> CharMetrics {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    font_generation.hash(&mut h);
    style.font_family.hash(&mut h);
    style.font_weight.to_bits().hash(&mut h);
    (style.font_style as u8).hash(&mut h);
    // The width, features, variations, optical sizing and adjustment
    // (`hash_into`): the metrics are read at the optical sizing and
    // variations the text is drawn with (#3720, [`char_metrics`]), and at
    // this font size, which the key leaves to `read_at`: most faces'
    // metrics scale with it, so a font-size change shapes nothing for them.
    style.font_settings.hash_into(&mut h);
    let key = h.finish();
    let caches = node.form_caches_or_init();
    if let Some((k, m)) = caches.form_char_metrics.get()
        && k == key
        && m.read_at
            .is_none_or(|size| size.to_bits() == style.font_size.to_bits())
    {
        return m;
    }
    perf.bump(crate::perf::Counter::ShapeFormControlMetrics);
    let m = char_metrics(font_cx, layout_cx, style);
    caches.form_char_metrics.set(Some((key, m)));
    m
}

/// The text-control metrics of `style`'s **primary font**: the face its stack
/// resolves a Latin `x` to, at its weight and style.
///
/// Under a `font-size-adjust` (#3700) they are the font's at the size the
/// adjustment gives it, per em of the computed size, as Chrome 159 sizes a
/// control from the font it draws the text in: `<input size=10>` at 20px in
/// Inter is 200px wide at `font-size-adjust: 0.6` (183 without), the
/// formula of [`form_control_content_width`] at the used 21.96875px.
///
/// The font is read as the control's text is drawn: at the computed size,
/// its optical size (under `font-optical-sizing: auto`) and the author's
/// variations, which move a variable font's ascent, descent and line gap
/// (its MVAR table) and so the control's line at `line-height: normal`
/// (#3720, [`super::control_line_px`]): the Rinch Axis Test face's line at
/// 37.5px is 40 in Chrome 159, 38 under `font-optical-sizing: none` and 42
/// at `"opsz" 72`, in an `<input>` as in a `<div>`. The optical size is
/// the font size, so then the metrics hold at that size only
/// ([`CharMetrics::read_at`]); otherwise they scale with it, under an
/// adjustment too (its used size is proportional to the computed one).
///
/// An `x`, not the `0` a control's width is about: parley sends a digit (it
/// has the Unicode `Emoji` property) to the `emoji` generic whenever nothing
/// in the stack covers it, which `fonts::parley_font_family` now prevents for
/// a stack that resolves to nothing (#1198) but not for one whose only face
/// lacks digits. An `x` is in no emoji face. The `0` advance is then read from
/// the chosen face itself.
pub(crate) fn char_metrics(
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    style: &ComputedStyle,
) -> CharMetrics {
    use skrifa::MetadataProvider;
    use skrifa::raw::TableProvider;
    const PROBE: &str = "x";
    const UNKNOWN: CharMetrics = CharMetrics {
        avg_em: 0.0,
        max_em: 0.0,
        from_os2: false,
        ascent_em: 0.0,
        descent_em: 0.0,
        leading_em: 0.0,
        read_at: None,
    };
    let adjust = style
        .font_settings
        .size_adjust()
        .filter(|_| style.font_size.is_finite() && style.font_size > 0.0);
    let probe_size = if style.font_size.is_finite() && style.font_size > 0.0 {
        style.font_size
    } else {
        16.0
    };
    let family = crate::fonts::parley_text_family(font_cx, &style.font_family, PROBE);
    let mut builder = layout_cx.ranged_builder(font_cx, PROBE, 1.0, true);
    builder.push_default(parley::style::StyleProperty::FontSize(probe_size));
    family.push_to(&mut builder);
    if (style.font_weight - 400.0).abs() > 1.0 {
        builder.push_default(parley::style::StyleProperty::FontWeight(
            parley::style::FontWeight::new(style.font_weight),
        ));
    }
    if style.font_style != crate::computed_style::FontStyleValue::Normal {
        builder.push_default(parley::style::StyleProperty::FontStyle(
            style.font_style.to_parley(),
        ));
    }
    // The face is matched on the width too (#3687): `font-stretch: 75%`
    // picks a family's condensed face.
    builder.push_default(parley::style::StyleProperty::FontWidth(
        style.font_settings.width(),
    ));
    // The font is read where its text is drawn: at the optical sizing and
    // the variations the text (and the adjusted size) is found at.
    if adjust.is_some() {
        builder.push_default(parley::style::StyleProperty::FontSizeAdjust(adjust));
    }
    builder.push_default(parley::style::StyleProperty::FontOpticalSizing(
        style.font_settings.optical_sizing(),
    ));
    builder.push_default(parley::style::StyleProperty::FontVariations(
        style.font_settings.parley_variations(),
    ));
    let mut layout = builder.build(PROBE);
    layout.break_all_lines(None);
    let run = layout.lines().next().and_then(|line| {
        line.items().find_map(|item| match item {
            parley::layout::PositionedLayoutItem::GlyphRun(run) => Some(run),
            _ => None,
        })
    });
    let Some(run) = run else {
        return UNKNOWN;
    };
    let (ascent_em, descent_em, leading_em) = {
        let m = run.run().font_metrics();
        (
            m.ascent / probe_size,
            m.descent / probe_size,
            m.leading / probe_size,
        )
    };
    // The font's em over the computed size's: 1 without an adjustment.
    let used_per_em = run.run().font_size() / probe_size;
    let font = run.run().font();
    let Ok(face) = skrifa::FontRef::from_index(font.data.as_ref(), font.index) else {
        return UNKNOWN;
    };
    let Some(head) = face.head().ok().filter(|h| h.units_per_em() > 0) else {
        return UNKNOWN;
    };
    let upem = f32::from(head.units_per_em());
    let read_at = {
        use skrifa::MetadataProvider as _;
        let optical = !matches!(
            style.font_settings.optical_sizing(),
            parley::style::FontOpticalSizing::None
        ) && face
            .axes()
            .iter()
            .any(|a| a.tag() == skrifa::Tag::new(b"opsz"));
        optical.then_some(style.font_size)
    };
    let zero = face
        .charmap()
        .map('0')
        .and_then(|gid| {
            face.glyph_metrics(
                skrifa::instance::Size::unscaled(),
                skrifa::instance::LocationRef::default(),
            )
            .advance_width(gid)
        })
        .unwrap_or(0.0);
    let zero_fallback = CharMetrics {
        avg_em: zero / upem * used_per_em,
        max_em: 0.0,
        from_os2: false,
        ascent_em,
        descent_em,
        leading_em,
        read_at,
    };
    let avg = f32::from(face.os2().ok().map_or(0, |t| t.x_avg_char_width()));
    if avg <= 0.0 || (zero > 0.0 && avg > MAX_TRUSTED_AVG_PER_ZERO * zero) {
        return zero_fallback;
    }
    CharMetrics {
        avg_em: avg / upem * used_per_em,
        max_em: (f32::from(head.x_max()) - f32::from(head.x_min())).max(0.0) / upem * used_per_em,
        from_os2: true,
        ascent_em,
        descent_em,
        leading_em,
        read_at,
    }
}
