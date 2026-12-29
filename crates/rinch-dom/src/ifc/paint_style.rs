//! Inline paint style helpers: text colours, inline backgrounds, borders and outlines, the ellipsis
//! style, and letter/word spacing.

use super::*;

/// The IFC root's own text style, which the `text-overflow: ellipsis` "…"
/// is shaped in (#1100).
pub(crate) struct EllipsisStyle {
    font_size: f32,
    font_family: std::borrow::Cow<'static, str>,
    font_weight: parley::style::FontWeight,
    font_style: parley::style::FontStyle,
    color: peniko::Color,
    line_height: Option<parley::style::LineHeight>,
    letter_spacing: f32,
    word_spacing: f32,
    font_settings: crate::computed_style::FontSettings,
    pub(super) underline: bool,
    pub(super) strikethrough: bool,
    decoration_color: Option<peniko::Color>,
}

/// The colour an IFC root's own style gives its text: the default brush of
/// its layout, and of the flat `text-overflow: ellipsis` rebuild.
pub(crate) fn root_text_color(cs: &crate::computed_style::ComputedStyle) -> peniko::Color {
    cs.color.unwrap_or(peniko::Color::BLACK)
}

/// The colour a text node's glyphs are drawn in: its element's `color`.
///
/// A text node has no style of its own. `walk_inline_children` pushes each
/// inline element's colour as a span around its text, a styled `display:
/// contents` wrapper's (#574) and the DOM parent's for a member of an
/// anonymous box, so in every case the brush a run gets is its text node's DOM
/// parent's colour — which is what this answers, at the build (recorded as
/// [`crate::node::IfcTextRange::color`]) and again at every paint (#679).
pub(crate) fn text_color(
    nodes: &crate::node_slab::NodeSlab,
    text_node: RawNodeId,
) -> peniko::Color {
    let mut cur = nodes.get(text_node).and_then(|t| t.parent);
    while let Some(node) = cur.and_then(|id| nodes.get(id)) {
        if let Some(color) = node.computed_style.color {
            return color;
        }
        cur = node.parent;
    }
    peniko::Color::BLACK
}

/// The colour of an element's wavy underline: its `text-decoration-color`,
/// or its `color` for `currentcolor`.
pub(crate) fn wavy_underline_color(cs: &crate::computed_style::ComputedStyle) -> peniko::Color {
    cs.text_decoration
        .color
        .or(cs.color)
        .unwrap_or(peniko::Color::BLACK)
}

/// Whether a `position: static` inline element is a stacking context (#2869):
/// a `filter`, an `opacity` below 1 or a `mask-image` (a `transform` does not
/// apply to it, #1080, and a `z-index` does nothing). Its IFC records its
/// byte range with the relative ones (`InlineLayout::relative_spans_resting`,
/// at a zero offset), and its own entry of the stacking sequence paints it
/// (`paint::paints_in_own_entry`).
pub(crate) fn is_static_inline_layer(cs: &crate::computed_style::ComputedStyle) -> bool {
    cs.position == crate::computed_style::PositionValue::Static
        && (cs.opacity < 1.0 || cs.has_filter() || !cs.mask_image.is_empty())
}

/// Whether an inline element is a layer of its own: positioned (`relative`
/// or `sticky`; the other values make it a block) or a static stacking context
/// ([`is_static_inline_layer`]). The **one** question behind both halves of
/// painting it: the IFC walk records its byte range when it is, and its own
/// entry of the stacking sequence paints that range while its root leaves it
/// out (`paint::paints_in_own_entry`).
pub(crate) fn is_inline_layer(cs: &crate::computed_style::ComputedStyle) -> bool {
    use crate::computed_style::PositionValue::{Relative, Sticky};
    matches!(cs.position, Relative | Sticky) || is_static_inline_layer(cs)
}

/// Whether an inline element has a background to draw: a colour that is not
/// fully transparent, or an image layer (a gradient, a `url()`, #2884). The
/// one test [`inline_background_span`] makes, asked on its own by the
/// transition and animation ticks (#679).
pub(crate) fn has_inline_background(cs: &crate::computed_style::ComputedStyle) -> bool {
    cs.background_color().is_some_and(|c| c.components[3] > 0.0) || has_inline_image(cs)
}

/// Whether an inline element's background has an image layer (#2884): paint
/// draws its fragments through the block background painter then, the layer
/// laid out over the fragments side by side (`box-decoration-break: slice`).
pub(crate) fn has_inline_image(cs: &crate::computed_style::ComputedStyle) -> bool {
    use crate::computed_style::BackgroundValue as B;
    !matches!(cs.background, B::None | B::Color(_))
}

/// Whether an inline element draws a border of its own on its fragments.
pub(crate) fn has_inline_border(cs: &crate::computed_style::ComputedStyle) -> bool {
    use crate::computed_style::BorderStyleValue as S;
    let on = |w: f32, s: S| w > 0.0 && !matches!(s, S::None | S::Hidden);
    on(cs.border_left_width.to_px(), cs.border_left_style)
        || on(cs.border_right_width.to_px(), cs.border_right_style)
        || on(cs.border_top_width.to_px(), cs.border_top_style)
        || on(cs.border_bottom_width.to_px(), cs.border_bottom_style)
}

/// Whether an element draws an outline (#2973): a width, a style that is
/// not `none` or `hidden`, and a colour.
pub(crate) fn has_outline(cs: &crate::computed_style::ComputedStyle) -> bool {
    use crate::computed_style::BorderStyleValue as S;
    cs.outline_width > 0.0
        && !matches!(cs.outline_style, S::None | S::Hidden)
        && cs.outline_color.is_some()
}

/// The background span inline element `owner` draws over `start..end`, from
/// its style as it is now; `None` when it has neither a background nor a
/// border to draw (a border alone gives a span of transparent colour, #1426).
///
/// Called at the build, which records one span per element that has one, and
/// by paint for each recorded span, so the rectangle follows a colour,
/// padding or radius written with no re-shape (#679).
pub(crate) fn inline_background_span(
    owner: &Node,
    start: usize,
    end: usize,
) -> Option<crate::node::InlineBackgroundSpan> {
    let cs = &owner.computed_style;
    // An image layer's colour is the one under it (`background_underlay`),
    // which paint draws with the layers; the span's own is transparent.
    let color = cs
        .background_color()
        .filter(|c| c.components[3] > 0.0)
        .or_else(|| {
            (has_inline_image(cs) || has_inline_border(cs)).then_some(peniko::Color::TRANSPARENT)
        })?;
    Some(crate::node::InlineBackgroundSpan {
        owner: owner.id,
        start,
        end,
        color,
        padding_left: cs.padding_left.to_px(),
        padding_right: cs.padding_right.to_px(),
        padding_top: cs.padding_top.to_px(),
        padding_bottom: cs.padding_bottom.to_px(),
        border_radius: cs.border_radius_top_left.to_px(),
    })
}

impl EllipsisStyle {
    pub(crate) fn of(cs: &crate::computed_style::ComputedStyle, scale: f32) -> Self {
        Self {
            font_size: cs.font_size * scale,
            font_family: if cs.font_family.is_empty() {
                "sans-serif".into()
            } else {
                cs.font_family.clone().into()
            },
            font_weight: parley::style::FontWeight::new(cs.font_weight),
            font_style: cs.font_style.to_parley(),
            color: root_text_color(cs),
            line_height: cs.line_height.to_parley(),
            letter_spacing: cs.letter_spacing,
            word_spacing: cs.word_spacing,
            font_settings: cs.font_settings.clone(),
            underline: cs.text_decoration.underline && !cs.text_decoration.is_wavy_underline(),
            strikethrough: cs.text_decoration.strikethrough,
            decoration_color: cs.text_decoration.color,
        }
    }

    /// `text` shaped in this style, not yet broken into lines. `paint` adds
    /// what only the drawn layout needs (brush, line height, decorations);
    /// a measurement leaves them out.
    pub(crate) fn shape(
        &self,
        layout_cx: &mut parley::LayoutContext<Brush>,
        font_cx: &mut parley::FontContext,
        text: &str,
        scale: f32,
        paint: bool,
    ) -> parley::layout::Layout<Brush> {
        use parley::style::StyleProperty as P;
        let font_family = crate::fonts::parley_text_family(font_cx, &self.font_family, text);
        let mut b = layout_cx.ranged_builder(font_cx, text, scale, true);
        b.push_default(P::FontSize(self.font_size));
        b.push_default(P::FontWeight(self.font_weight));
        b.push_default(P::FontStyle(self.font_style));
        font_family.push_to(&mut b);
        push_spacing(&mut b, self.letter_spacing, self.word_spacing);
        // Shaped with the root's features, as its untruncated lines were.
        self.font_settings.push_to(&mut b);
        if paint {
            b.push_default(P::Brush(Brush::Solid(self.color)));
            if let Some(lh) = self.line_height {
                b.push_default(P::LineHeight(lh));
            }
            b.push_default(P::Underline(self.underline));
            b.push_default(P::Strikethrough(self.strikethrough));
            if let Some(c) = self.decoration_color {
                b.push_default(P::UnderlineBrush(Some(Brush::Solid(c))));
                b.push_default(P::StrikethroughBrush(Some(Brush::Solid(c))));
            }
        }
        b.build(text)
    }
}

/// Push the inherited `letter-spacing` / `word-spacing` onto a ranged builder,
/// in CSS pixels (#698).
///
/// The `text-overflow: ellipsis` rebuild shapes the ellipsis glyph, each
/// binary-search prefix of a whole-text cut and the final truncated layout,
/// and all of them have to shape the text the way the untruncated line was
/// shaped, or the prefix that "fits" is measured under one set of advances and
/// painted under another. They all go through [`EllipsisStyle::shape`], so
/// they cannot drift apart.
///
/// Unconditional, like the sibling pushes in
/// [`RinchDocument::inline_style_props`]: 0 is parley's own default, so a zero
/// push costs nothing and there is no guard to forget.
fn push_spacing(b: &mut parley::RangedBuilder<'_, Brush>, letter_spacing: f32, word_spacing: f32) {
    b.push_default(parley::style::StyleProperty::LetterSpacing(letter_spacing));
    b.push_default(parley::style::StyleProperty::WordSpacing(word_spacing));
}
