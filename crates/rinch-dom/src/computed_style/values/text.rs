//! Text values: fonts, line height, alignment, decoration, transform,
//! white space, indentation, line breaking, shadows and text paint.

use serde::Serialize;

use super::LengthPercentageValue;

use super::color_serde;

/// CSS text-overflow property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum TextOverflowValue {
    #[default]
    Clip,
    Ellipsis,
}

/// `tab-size` (css-text-3 §4.2, #1584). Inherited; the initial value is
/// `8`. Stylo 0.11 parsed it for Gecko only; since stylo 0.21 the servo build
/// parses and cascades it too.
///
/// What Chrome 155 does with it (`tests/it/line_breaking/tab_stop_1122_tests.rs`): each tab
/// takes the `tab-size` of the element its text is in, while a number counts
/// spaces of the **block container's** font, its `letter-spacing` and
/// `word-spacing` included; a length is the interval itself, spacing not
/// added. `0` lays a tab out zero wide.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum TabSizeValue {
    /// A `<number>`: that many spaces.
    Spaces(f32),
    /// A `<length>`, in CSS px.
    Length(f32),
}

impl Default for TabSizeValue {
    fn default() -> Self {
        Self::Spaces(8.0)
    }
}

/// CSS font-style property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum FontStyleValue {
    #[default]
    Normal,
    Italic,
    Oblique,
}

impl FontStyleValue {
    /// Convert to Parley FontStyle.
    pub fn to_parley(&self) -> parley::style::FontStyle {
        match self {
            Self::Normal => parley::style::FontStyle::Normal,
            Self::Italic => parley::style::FontStyle::Italic,
            Self::Oblique => parley::style::FontStyle::Oblique(None),
        }
    }
}

/// CSS line-height property values.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub enum LineHeightValue {
    #[default]
    Normal,
    /// Absolute value in pixels.
    Absolute(f32),
    /// Relative multiplier of font-size.
    Relative(f32),
}

impl LineHeightValue {
    /// Convert to Parley LineHeight.
    pub fn to_parley(&self) -> Option<parley::style::LineHeight> {
        match self {
            Self::Normal => None,
            Self::Absolute(v) => Some(parley::style::LineHeight::Absolute(*v)),
            Self::Relative(v) => Some(parley::style::LineHeight::FontSizeRelative(*v)),
        }
    }
}

/// The primary font's vertical metrics that `line-height: normal` is made
/// of (#3731): its ascent, descent and line gap, **per em of the computed
/// `font-size`'s effective size** ([`EffectiveFontSize`], where Chrome
/// reads them, #3860). Under a `font-size-adjust` they are the font's at the
/// size the adjustment gives, still per em of that size, not of the size the
/// font is used at; for a variable face, at the optical size and variations
/// its text is read at (`crate::font_metrics`).
///
/// Per em rather than in px so a `font-size` written after the cascade (a
/// transition sample) still reads the font's line at that size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct NormalLine {
    pub ascent: f32,
    /// Positive below the baseline.
    pub descent: f32,
    pub line_gap: f32,
}

impl NormalLine {
    /// The used `line-height: normal` at a computed `font_size` px: the
    /// ascent, descent and line gap at its effective size
    /// ([`EffectiveFontSize`]), each rounded to whole pixels, then summed.
    /// Chrome 159's `SimpleFontData::LineSpacing`, and the line parley gives
    /// a line of the font in rinch's quantized layout (`LineHeight::
    /// MetricsRelative`): Inter's 1984 and 494 units of 2048 are 24px at
    /// 20px and 16px at 13px, Space Grotesk 26px at 20px, the axis face's
    /// `opsz`-moved metrics 40px at 37.5px.
    pub fn line_px(&self, font_size: f32) -> f32 {
        let at = EffectiveFontSize::of(font_size);
        at.px(self.ascent).round() + at.px(self.descent).round() + at.px(self.line_gap).round()
    }
}

/// Chrome's **effective** font size for a computed `font-size` (#3860): whole
/// hundredths of a px, rounded down (`parley::style::UsedSize::made_at`). Chrome
/// 159 reads a font's ascent, descent and text-control widths there: Inter's
/// line and `<input size=20>` agree with it at all of 433 sizes measured
/// around the ones they round over at, and miss by a pixel at 95 and 17 of
/// them at the computed size, 103 and 32 at the 1/64 px size its glyphs are
/// drawn at.
///
/// A type of its own because a font metric is per em of **this** size: divided
/// by the computed one and multiplied by it again at another size, Inter's
/// 15.5px ascent at 16px rounded to 15.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EffectiveFontSize(f32);

impl EffectiveFontSize {
    pub(crate) fn of(computed_font_size: f32) -> Self {
        Self(parley::style::UsedSize::made_at(computed_font_size).effective)
    }

    /// The size in px. `0` for a computed size under 0.01px too.
    pub(crate) fn get(self) -> f32 {
        self.0
    }

    /// Whether a font has metrics at this size: it is above 0.
    pub(crate) fn has_metrics(self) -> bool {
        self.0.is_finite() && self.0 > 0.0
    }

    /// A metric of `em` ems, in px at this size.
    pub(crate) fn px(self, em: f32) -> f32 {
        em * self.0
    }

    /// A metric read as `px` at this size, in ems; `None` where a font
    /// has none ([`Self::has_metrics`]).
    pub(crate) fn em(self, px: f32) -> Option<f32> {
        self.has_metrics().then(|| px / self.0)
    }
}

/// CSS text-align property values.
///
/// `left` and `right` are their own values, not `start` and `end`: they are
/// the same only in a left-to-right paragraph, and rinch hands parley a
/// `direction: rtl` block's direction (parley 0.12's base direction).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum TextAlignValue {
    #[default]
    Start,
    Center,
    End,
    Left,
    Right,
    Justify,
}

impl TextAlignValue {
    /// Convert to Parley Alignment.
    pub fn to_parley(&self) -> parley::layout::Alignment {
        match self {
            Self::Start => parley::layout::Alignment::Start,
            Self::Center => parley::layout::Alignment::Center,
            Self::End => parley::layout::Alignment::End,
            Self::Left => parley::layout::Alignment::Left,
            Self::Right => parley::layout::Alignment::Right,
            Self::Justify => parley::layout::Alignment::Justify,
        }
    }
}

/// CSS `vertical-align` property (#724). Non-inherited; the initial value is
/// `baseline`.
///
/// Only [`Baseline`](Self::Baseline), [`Sub`](Self::Sub), [`Super`](Self::Super)
/// and [`LengthPercentage`](Self::LengthPercentage) have a layout consumer
/// today — see `ifc::vertical_align_shift_px` and its module doc.
/// `Top`/`TextTop`/`Middle`/`Bottom`/`TextBottom` parse and round-trip through
/// `get_computed_styles` so an author's declaration is reported faithfully,
/// but lay out on a text span identically to `Baseline` (no shift) — #1357.
/// An atomic inline honours all of them (`ifc::atomic_vertical_align`), and
/// a table cell's is its own alignment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum VerticalAlignValue {
    #[default]
    Baseline,
    Sub,
    Super,
    Top,
    TextTop,
    Middle,
    Bottom,
    TextBottom,
    /// `<length>` or `<percentage>`. A percentage resolves against the
    /// element's own `line-height` (CSS 2.1 §10.8.1, measured in Chrome 153);
    /// a length is absolute. Positive raises the box, matching
    /// [`LengthPercentageValue::resolve`]'s sign.
    LengthPercentage(LengthPercentageValue),
}

/// CSS `text-decoration-style` — how the decoration line is drawn.
///
/// Only [`Solid`](Self::Solid) and [`Wavy`](Self::Wavy) are distinguished when
/// painting: a wavy underline is the spellcheck squiggle and is drawn by
/// `paint::text` as a zigzag path, everything else falls back to the straight
/// line Parley draws from the run metrics. `double`/`dotted`/`dashed` are
/// **parsed** (so the cascade and `get_computed_styles` report them faithfully)
/// but render solid until someone needs them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum TextDecorationStyleValue {
    #[default]
    Solid,
    Double,
    Dotted,
    Dashed,
    Wavy,
}

/// CSS text-decoration property values: the lines (`text-decoration-line`), how
/// they are drawn (`text-decoration-style`) and in what colour
/// (`text-decoration-color`). The `text-decoration` shorthand expands to all
/// three in the cascade, so nothing here parses it separately.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TextDecorationValue {
    pub underline: bool,
    pub strikethrough: bool,
    /// How the line is drawn. `wavy` is the one that changes the painter's path.
    pub style: TextDecorationStyleValue,
    /// The line's colour. `None` is CSS's `currentcolor` — the text's own colour,
    /// which is what Parley uses when no decoration brush is set, so the painter
    /// needs no fallback of its own.
    #[serde(serialize_with = "color_serde::serialize")]
    pub color: Option<peniko::Color>,
}

impl TextDecorationValue {
    /// True when this decoration asks for a **wavy underline** — the one case the
    /// native painter draws itself instead of letting Parley stroke a straight
    /// line from the run metrics.
    pub fn is_wavy_underline(&self) -> bool {
        self.underline && self.style == TextDecorationStyleValue::Wavy
    }
}

/// CSS text-transform property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum TextTransformValue {
    #[default]
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

impl TextTransformValue {
    /// Apply the text transform to a string.
    pub fn apply(&self, text: &str) -> Option<String> {
        match self {
            Self::None => None,
            Self::Uppercase => Some(text.to_uppercase()),
            Self::Lowercase => Some(text.to_lowercase()),
            Self::Capitalize => {
                let mut result = String::with_capacity(text.len());
                let mut capitalize_next = true;
                for ch in text.chars() {
                    if capitalize_next && ch.is_alphabetic() {
                        for upper in ch.to_uppercase() {
                            result.push(upper);
                        }
                        capitalize_next = false;
                    } else {
                        result.push(ch);
                        if ch.is_whitespace() {
                            capitalize_next = true;
                        }
                    }
                }
                Some(result)
            }
        }
    }
}

/// CSS white-space property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum WhiteSpaceValue {
    #[default]
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
    /// `break-spaces`: preserved like `pre-wrap`, but its spaces and tabs
    /// never hang — one that does not fit starts the next line — and there is
    /// a break opportunity after each of them (#1043).
    BreakSpaces,
}

/// CSS `text-indent` (#2628): the indent of a block container's first
/// formatted line, inherited. With `each_line` every line after a forced
/// break is indented too; with `hanging` the lines that would not be are
/// indented instead. The length is the unclamped affine `px + pct * basis`
/// ([`LengthPercentageValue`]), its basis the block's own content width.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct TextIndentValue {
    pub length: LengthPercentageValue,
    pub hanging: bool,
    pub each_line: bool,
}

impl TextIndentValue {
    /// The indent in px, a percentage of `basis`.
    pub fn resolve(&self, basis: f32) -> f32 {
        self.length.resolve(basis)
    }

    /// Whether it indents nothing, whatever the basis.
    pub fn is_zero(&self) -> bool {
        match self.length {
            LengthPercentageValue::Zero => true,
            LengthPercentageValue::Length(v) | LengthPercentageValue::Percent(v) => v == 0.0,
            LengthPercentageValue::Calc { px, pct } => px == 0.0 && pct == 0.0,
        }
    }

    /// Whether a percentage is in it.
    pub fn has_percentage(&self) -> bool {
        match self.length {
            LengthPercentageValue::Percent(v) => v != 0.0,
            LengthPercentageValue::Calc { pct, .. } => pct != 0.0,
            _ => false,
        }
    }

    /// parley's options for it.
    pub fn options(&self) -> parley::IndentOptions {
        parley::IndentOptions {
            each_line: self.each_line,
            hanging: self.hanging,
        }
    }
}

/// CSS overflow-wrap (word-wrap) property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum OverflowWrapValue {
    #[default]
    Normal,
    BreakWord,
    Anywhere,
}

/// CSS `word-break` (#2388). Stylo's servo build has no `break-word`
/// (Gecko-only compat value).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
pub enum WordBreakValue {
    #[default]
    Normal,
    BreakAll,
    KeepAll,
}

impl WordBreakValue {
    /// Convert to parley's `WordBreak`.
    pub fn to_parley(self) -> parley::style::WordBreak {
        match self {
            Self::Normal => parley::style::WordBreak::Normal,
            Self::BreakAll => parley::style::WordBreak::BreakAll,
            Self::KeepAll => parley::style::WordBreak::KeepAll,
        }
    }
}

/// CSS `line-break` (#2388).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
pub enum LineBreakValue {
    #[default]
    Auto,
    Loose,
    Normal,
    Strict,
    Anywhere,
}

impl LineBreakValue {
    /// Convert to parley's `LineBreak`. `auto` is parley's default,
    /// `strict`: the strictness rinch laid every text out with before it
    /// read the property. For ASCII, Chrome's pair table decides under every
    /// value but `anywhere` (`ifc::CHROME_LINE_BREAKS`).
    pub fn to_parley(self) -> parley::style::LineBreak {
        match self {
            Self::Auto | Self::Strict => parley::style::LineBreak::Strict,
            Self::Loose => parley::style::LineBreak::Loose,
            Self::Normal => parley::style::LineBreak::Normal,
            Self::Anywhere => parley::style::LineBreak::Anywhere,
        }
    }
}

impl OverflowWrapValue {
    /// Convert to Parley's OverflowWrap type.
    pub fn to_parley(self) -> parley::style::OverflowWrap {
        match self {
            Self::Normal => parley::style::OverflowWrap::Normal,
            Self::BreakWord => parley::style::OverflowWrap::BreakWord,
            Self::Anywhere => parley::style::OverflowWrap::Anywhere,
        }
    }
}

/// A single text-shadow value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TextShadowValue {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur_radius: f32,
    #[serde(serialize_with = "color_serde::serialize")]
    pub color: Option<peniko::Color>,
}

/// How an element's text is filled and outlined beyond its `color` (#2719):
/// `-webkit-text-fill-color`, `-webkit-text-stroke-width`,
/// `-webkit-text-stroke-color` and `paint-order`, all inherited. Stylo's
/// servo build parses none of them; they reach the cascade as custom
/// properties (`crate::webkit_box::rewrite`) and are read back by
/// `ComputedStyle::from_stylo`. [`TextPaintValue::PLAIN`] (the default) is
/// text painted in its `color` alone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TextPaintValue {
    /// `-webkit-text-fill-color` where it is not `currentcolor`: what the
    /// glyphs are filled with instead of `color` (decorations keep `color`).
    #[serde(serialize_with = "color_serde::serialize")]
    pub fill: Option<peniko::Color>,
    /// `-webkit-text-stroke-width` in CSS px; `0` draws no stroke.
    pub stroke_width: f32,
    /// `-webkit-text-stroke-color`, `currentcolor` resolved against this
    /// element's `color`.
    #[serde(serialize_with = "color_serde::serialize")]
    pub stroke_color: Option<peniko::Color>,
    /// `-webkit-text-stroke-color` is `currentcolor` (#2870): a child that
    /// inherits it through a declaration invalid at computed-value time
    /// resolves it against its own `color`, not this element's.
    pub stroke_currentcolor: bool,
    /// `paint-order` puts `stroke` before `fill` (`stroke`, `stroke fill`,
    /// `markers stroke`, …): the outline is drawn under the glyphs.
    pub stroke_first: bool,
}

impl TextPaintValue {
    /// Text drawn in its `color` alone.
    pub const PLAIN: Self = Self {
        fill: None,
        stroke_width: 0.0,
        stroke_color: None,
        stroke_currentcolor: false,
        stroke_first: false,
    };

    /// Whether the glyphs are drawn just as `color` draws them.
    #[inline]
    pub fn is_plain(&self) -> bool {
        self.fill.is_none() && !self.strokes()
    }

    /// Whether an outline is drawn.
    #[inline]
    pub fn strokes(&self) -> bool {
        self.stroke_width > 0.0 && self.stroke_color.is_some_and(|c| c.components[3] > 0.0)
    }
}

impl Default for TextPaintValue {
    fn default() -> Self {
        Self::PLAIN
    }
}
