//! A text node's own run, drawn when it is not part of an IFC root's lines.

use super::*;

/// [`paint_node_unmasked`]'s text-leaf arm, out of line: that function
/// recurses once per level of the tree, so its frame is what a deep tree's
/// stack is made of, and this arm's locals (an on-demand Parley layout among
/// them) were part of every level's (#2296). The rest of that function's arms
/// went out of line too (#3177): see this module's parent.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_text_leaf(
    tree: &NodeTree,
    node: &Node,
    text_data: &crate::node::TextData,
    painter: &mut dyn Painter,
    scale: f64,
    x: f64,
    y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    parent_transform: Affine,
) {
    if text_data.content.is_empty() {
        return;
    }

    // Check visibility (inherited from parent)
    let parent_visibility = node
        .parent
        .and_then(|p| tree.get_live(p))
        .map(|p| &p.computed_style.visibility);
    if matches!(
        parent_visibility,
        Some(VisibilityValue::Hidden | VisibilityValue::Collapse)
    ) {
        return;
    }

    // Use cached layout if available (built after Taffy layout with final widths)
    if let Some(cached_layout) = &node.cached_text_parley {
        // A read-only selection in it, under its glyphs (#1692).
        contenteditable::paint_text_leaf_selection_highlight(
            tree,
            node,
            painter,
            scale,
            x,
            y,
            parent_transform,
        );
        // Layout is already aligned during caching, use it directly
        let text_shadows = node
            .parent
            .and_then(|p| tree.get_live(p))
            .map(|p| p.computed_style.text_shadow.as_slice())
            .unwrap_or(&[]);
        // Painted in the parent's **current** colour, not the brush
        // the layout was shaped with (#904): a leaf's layout is rebuilt
        // only by a compute, and a colour-only change — a hover, every
        // frame of a `transition: color` — must reach the glyphs
        // without one. The same default as the fallback below.
        let color = node
            .parent
            .and_then(|p| tree.get_live(p))
            .and_then(|p| p.computed_style.color)
            .unwrap_or_else(|| AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 255));
        // Filled and outlined in the parent's style (#2719).
        let paint = node
            .parent
            .and_then(|p| tree.get_live(p))
            .map_or(crate::computed_style::TextPaintValue::PLAIN, |p| {
                p.computed_style.text_paint
            });
        render_painted_text_with_shadow(
            painter,
            cached_layout,
            None,
            x,
            y,
            text_shadows,
            parent_transform,
            scale,
            None,
            Some(color),
            None,
            parent_weight_synthesis(tree, node),
            paint,
        );
        return;
    }

    // Fallback: build layout on demand (should not happen with caching)
    let parent_node = node.parent.and_then(|p| tree.get_live(p));
    let parent_computed = parent_node.map(|p| &p.computed_style);

    let font_size = parent_computed.map(|s| s.font_size).unwrap_or(16.0);
    let font_weight = parent_computed.map(|s| s.font_weight).unwrap_or(400.0);
    let font_family = crate::fonts::parley_text_family(
        font_cx,
        parent_computed.map_or("", |s| s.font_family.as_str()),
        &text_data.content,
    );

    let color = parent_computed
        .and_then(|s| s.color)
        .unwrap_or_else(|| AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 255));

    // Build the Parley layout at the *logical* font size (scale 1.0) — the
    // same space `measure_inline_blocks` sized the box in and the same space
    // the cached IFC path (`build_inline_layout(..., 1.0, ...)`) uses. The
    // painter re-applies `scale` in `render_text`. (Building at `font_size *
    // scale` here would both double-scale the glyphs at render *and*, because
    // glyph advances don't scale perfectly linearly, make this layout's width
    // diverge from the width the box was measured at — breaking the wrap
    // constraint below at fractional scale factors.)
    tree.perf.bump(crate::perf::Counter::ShapePaint);
    let mut builder = layout_cx.ranged_builder(font_cx, &text_data.content, 1.0, true);
    builder.set_base_direction(
        parent_computed.map_or(parley::BaseDirection::Ltr, |s| s.base_direction()),
    );
    builder.set_line_break_override(Some(crate::ifc::CHROME_LINE_BREAKS));
    builder.push_default(parley::style::StyleProperty::FontSize(font_size));
    builder.push_default(parley::style::StyleProperty::Brush(Brush::Solid(color)));
    font_family.push_to(&mut builder);
    if (font_weight - 400.0).abs() > 1.0 {
        builder.push_default(parley::style::StyleProperty::FontWeight(
            parley::style::FontWeight::new(font_weight),
        ));
    }
    if let Some(lh) = parent_computed.and_then(|s| s.line_height.to_parley()) {
        builder.push_default(parley::style::StyleProperty::LineHeight(lh));
    }
    // letter-/word-spacing (#698) — in CSS pixels, like everything else
    // on this builder, which was made at scale 1.0 for the reason above.
    // Without these two the box this fallback paints into was measured
    // with the spacing and the glyphs would be drawn without it.
    let (letter_spacing, word_spacing) = parent_computed
        .map(|s| (s.letter_spacing, s.word_spacing))
        .unwrap_or((0.0, 0.0));
    builder.push_default(parley::style::StyleProperty::LetterSpacing(letter_spacing));
    builder.push_default(parley::style::StyleProperty::WordSpacing(word_spacing));
    if let Some(s) = parent_computed {
        // OpenType features and variations (#3305), as the box was measured.
        s.font_settings.push_to(&mut builder);
        builder.push_default(parley::style::StyleProperty::WordBreak(
            s.word_break.to_parley(),
        ));
        builder.push_default(parley::style::StyleProperty::LineBreak(
            s.line_break.to_parley(),
        ));
        builder.push_default(parley::style::StyleProperty::Hyphens(
            crate::ifc::hyphens_to_parley(s.hyphens_none),
        ));
    }

    let mut text_layout = builder.build(&text_data.content);

    // `text-indent` (#2628): a percentage counts 0 unwrapped (cyclic), and is
    // of the content width when the lines wrap to it below.
    let text_indent = parent_computed.map(|s| s.text_indent).unwrap_or_default();
    if !text_indent.is_zero() {
        text_layout.set_text_indent(text_indent.resolve(0.0), text_indent.options());
    }

    // Lay out unwrapped first to get the natural (single-line) width & height.
    text_layout.break_all_lines(None);

    // This fallback fires for text that is not part of a cached IFC layout —
    // notably the sole text child of an `inline-block`, which is not an IFC
    // root (so it never gets a `cached_text_parley`). Such text was measured
    // at the parent's max-content width, so for an *auto*-width box painting
    // it unwrapped is correct. But once the box is clamped
    // (`width`/`max-width`/`min-width` narrower than the content) layout wraps
    // the text and sizes the box for the *wrapped* height, while these glyphs
    // would still paint one overflowing line (#127).
    //
    // We can't decide "is it clamped?" by comparing this layout's width to the
    // box: this on-demand layout's width drifts a pixel or two from the width
    // the box was measured at (a different Parley build path), so a width test
    // spuriously wraps auto-width boxes. Instead compare *heights*: layout
    // records this text node's wrapped height, and line counts are discrete —
    // if the node is more than ~1.5 single lines tall, layout wrapped it, so
    // the box is clamped and paint must wrap to the content box too.
    let one_line_h = text_layout.height();
    let clamped = one_line_h > 0.0 && node.layout.height > one_line_h * 1.5;
    if clamped && let Some(p) = parent_node {
        let cs = &p.computed_style;
        let padding_h = cs.padding_left.to_px() + cs.padding_right.to_px();
        let border_h = cs.border_left_width.to_px() + cs.border_right_width.to_px();
        let content_width = p.layout.width - padding_h - border_h;
        if content_width > 0.0 {
            // Wrap to the content box, but 2% wider. This on-demand layout is a
            // hair wider per glyph run than the one layout wrapped the box with,
            // so breaking at exactly `content_width` fits fewer words per line
            // and can spill one extra line past the box's reserved height. The
            // small proportional slack reproduces layout's line breaks; any
            // residual right overflow stays within the element's padding.
            if text_indent.has_percentage() {
                text_layout
                    .set_text_indent(text_indent.resolve(content_width), text_indent.options());
            }
            text_layout.break_all_lines(Some(content_width * 1.02));
        }
    }

    // Read text-align from parent's computed style
    let alignment = parent_computed
        .map(|s| s.text_align.to_parley())
        .unwrap_or(parley::layout::Alignment::Start);
    text_layout.align(alignment, parley::layout::AlignmentOptions::default());

    // Render text glyphs
    let text_shadows = parent_computed
        .map(|s| s.text_shadow.as_slice())
        .unwrap_or(&[]);
    render_text_with_shadow(
        painter,
        &text_layout,
        x,
        y,
        text_shadows,
        parent_transform,
        scale,
        None,
        None,
        None,
        parent_weight_synthesis(tree, node),
    );
}
