//! The debug check that a text layout was shaped at the size its style asks
//! for ([`ComputedStyle::text_layout_drift`]), which
//! `build_parley_layout_directed` runs on every layout it builds in a debug
//! build.
//!
//! Without `font-size-adjust` every run is at the computed font size. Under
//! one, each font is drawn at its own adjusted size (#3700), fallback fonts
//! included, so there is no single size to compare against. Each run is
//! checked against the size the adjustment gives that run's own font
//! (#3733): before this the check was skipped whenever an adjustment applied
//! (#3732), so a run at the computed size under an adjustment, or at another
//! font's adjusted size, went unseen.

use super::ComputedStyle;

/// How far a run's size may be from the expected one, in device px. The
/// expected size is computed by the function parley sized the run with, so
/// the two agree to rounding.
const TOLERANCE: f32 = 0.01;

impl ComputedStyle {
    /// The first glyph run on `layout`'s first line whose font size is not
    /// the one this style gives its font at `scale` (the layout's), as
    /// `(expected, actual)` in device px; `None` when every run on the line
    /// agrees.
    ///
    /// Without an adjustment the size is the computed one; under one it is
    /// [`parley::style::FontSizeAdjust::used_size`] of the run's own font, at
    /// the synthesis the run was shaped with, the author's variations and the
    /// style's optical sizing, as parley sizes each run. The run's synthesis
    /// already holds the optical size it was shaped at, which the fixed point
    /// reproduces: the aspect read there is the used size's own.
    pub(crate) fn text_layout_drift<B: parley::style::Brush>(
        &self,
        layout: &parley::layout::Layout<B>,
        scale: f32,
    ) -> Option<(f32, f32)> {
        use parley::layout::PositionedLayoutItem;
        let line = layout.lines().next()?;
        let adjust = self.font_settings.size_adjust();
        let optical = matches!(
            self.font_settings.optical_sizing(),
            parley::style::FontOpticalSizing::Auto
        );
        line.items().find_map(|item| {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                return None;
            };
            let run = glyph_run.run();
            let expected = match adjust {
                None => self.font_size * scale,
                Some(adjust) => {
                    adjust
                        .used_size(
                            run.font(),
                            run.synthesis(),
                            self.font_settings.variations(),
                            // As parley has it: the size scaled, then unscaled
                            // (`ResolvedStyle::font_at`), which can be an ulp
                            // off the CSS size and flip the 1/64 px floor.
                            self.font_size * scale / scale,
                            scale,
                            optical,
                        )
                        .size
                        * scale
                }
            };
            let actual = run.font_size();
            ((actual - expected).abs() >= TOLERANCE).then_some((expected, actual))
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::computed_style::{ComputedStyle, FontSettings};
    use parley::fontique::{Blob, FontInfoOverride};
    use parley::style::{FontOpticalSizing, FontSizeAdjust, FontWidth};

    const AXIS: &[u8] = include_bytes!("../../assets/fonts/axis-test/RinchAxisTest.ttf");
    const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

    fn font_cx() -> parley::FontContext {
        let mut font_cx = parley::FontContext::new();
        for (bytes, family) in [(AXIS, "AxisFace"), (INTER, "InterT")] {
            font_cx.collection.register_fonts(
                Blob::new(std::sync::Arc::new(bytes)),
                Some(FontInfoOverride {
                    family_name: Some(family),
                    ..Default::default()
                }),
            );
        }
        font_cx
    }

    /// 20px text in the axis face, falling back to Inter, under `adjust`.
    fn style(adjust: Option<FontSizeAdjust>, optical: FontOpticalSizing) -> ComputedStyle {
        ComputedStyle {
            font_size: 20.0,
            font_family: "AxisFace, InterT".into(),
            font_settings: FontSettings::with_size_adjust(
                Vec::new(),
                Vec::new(),
                optical,
                FontWidth::NORMAL,
                adjust,
            ),
            ..ComputedStyle::default()
        }
    }

    /// `text` laid out by `built`'s builder at `scale`, checked against
    /// `checked`. Building runs the debug check against `built` itself, which
    /// must not panic.
    fn drift(
        built: &ComputedStyle,
        checked: &ComputedStyle,
        text: &str,
        scale: f32,
    ) -> Option<(f32, f32)> {
        let mut font_cx = font_cx();
        let mut layout_cx = parley::LayoutContext::new();
        let layout = built.build_parley_layout(text, scale, &mut font_cx, &mut layout_cx, None);
        checked.text_layout_drift(&layout, scale)
    }

    const ADJUST: Option<FontSizeAdjust> = Some(FontSizeAdjust::ExHeight(0.6));

    /// The axis face has no `b`, so `xb` is two runs: the axis face's `x` at
    /// its adjusted size and Inter's `b` at Inter's (22.046875 and 21.96875
    /// at 20px, Chrome 159's, `font_size_adjust_text_3700_tests`). Each is
    /// checked against its own font's size, at both scales and with optical
    /// sizing on and off.
    #[test]
    fn each_run_under_an_adjustment_is_at_its_fonts_size() {
        for optical in [FontOpticalSizing::Auto, FontOpticalSizing::None] {
            let adjusted = style(ADJUST, optical);
            for scale in [1.0, 2.0] {
                assert_eq!(drift(&adjusted, &adjusted, "xb", scale), None);
                assert_eq!(drift(&adjusted, &adjusted, "bx", scale), None);
            }
        }
    }

    /// A layout shaped without the adjustment, checked against a style that
    /// has one, is drift: its axis-face run is at 20px where the adjustment
    /// gives 22.046875. Before #3733 nothing was checked under an
    /// adjustment.
    #[test]
    fn a_run_at_the_computed_size_under_an_adjustment_is_drift() {
        let plain = style(None, FontOpticalSizing::Auto);
        let adjusted = style(ADJUST, FontOpticalSizing::Auto);
        let (expected, actual) = drift(&plain, &adjusted, "x", 1.0).expect("drift");
        assert_eq!(actual, 20.0);
        assert_eq!(expected, 22.046875);
        assert_eq!(drift(&plain, &adjusted, "x", 2.0), Some((44.09375, 40.0)));
        // And the other way: an adjusted run where the style has none.
        assert_eq!(drift(&adjusted, &plain, "x", 1.0), Some((20.0, 22.046875)));
    }

    /// A fallback run is checked against its own font, not the first one's:
    /// Inter's `b`, shaped at Inter's adjusted size, is drift against a style
    /// whose adjustment gives Inter another size.
    #[test]
    fn a_fallback_run_is_checked_against_its_own_font() {
        let adjusted = style(ADJUST, FontOpticalSizing::Auto);
        let other = style(Some(FontSizeAdjust::ExHeight(0.5)), FontOpticalSizing::Auto);
        let (expected, actual) = drift(&adjusted, &other, "b", 1.0).expect("drift");
        assert_eq!(actual, 21.96875);
        assert!((expected - 0.5 * 20.0 / 0.545_898).abs() < 1.0 / 32.0);
    }
}
