//! Text rendering functions.
//!
//! This module holds the entry point that paints an inline formatting
//! context ([`paint_inline_layout`]) and its ellipsis; the rest is split by
//! responsibility:
//!
//! - `backgrounds`: inline elements' backgrounds and borders, and the
//!   fragment rects they and the clip proof are built from.
//! - `outlines`: inline elements' outlines, drawn round their fragments.
//! - `hit_test`: which inline element of an IFC holds a point, and how far
//!   an inline box's padding and border reach.
//! - `decorations`: wavy underlines and the editor's marks.
//! - `ink_reach`: how far an IFC's ink reaches past its lines.
//! - `fragments`: the `text-shadow` lists an IFC's text casts, as groups and
//!   paint-ordered fragments.
//! - `layered`: `position: relative` inline elements painted in their own
//!   stacking entry.
//! - `mask`: which laid-out text is `visibility: hidden` or cut by an
//!   ellipsis.
//! - `live_colours`: text drawn in another colour than it was shaped in.
//! - `paint_text`: [`PaintText`], the shared per-line glyph collection, and
//!   the per-element fill, stroke and weight-synthesis styles.
//! - `draw`: [`draw_text`] and the glyph runs it fills and strokes.
//! - `cull`: which lines a paint skips because their ink misses the damage.
//! - `passes`: the passes over a text (shadows, strokes under, main) and the
//!   entry points that draw a text with its shadows.

mod backgrounds;
mod cull;
mod decorations;
mod draw;
mod fragments;
mod hit_test;
mod ink_reach;
mod layered;
mod live_colours;
mod mask;
mod outlines;
mod paint_text;
mod passes;
mod reuse;

pub(super) use backgrounds::{inline_border_widths, layered_background_path};
pub(super) use cull::take_text_lines_culled;
pub(crate) use decorations::{MarkLine, paint_layout_mark};
pub(super) use draw::draw_text;
pub use hit_test::{inline_box_reach, inline_element_at, inline_element_at_where};
pub(super) use ink_reach::line_reach;
pub(crate) use ink_reach::{inline_ink_past_lines, take_held_box_visits, take_span_line_visits};
#[cfg(feature = "filter-raster")]
pub(crate) use layered::layered_span_extent;
pub use layered::paints_in_own_entry;
pub(crate) use layered::{InlineScope, LayeredSpans};
pub(super) use mask::TextMask;
// Only `evicted_ink`'s tests reach this from outside `text` (#3172).
#[cfg(test)]
pub(super) use outlines::inline_outline_fragments;
pub(super) use paint_text::{PaintText, TextEffects, WeightSynthesisOff};
pub use paint_text::{set_reference_text_walk, take_text_glyphs_collected, take_text_line_walks};
pub(super) use passes::{
    TextPass, decoration_rows, draw_shadow_copy, render_painted_text_with_shadow,
    render_text_with_shadow,
};

use backgrounds::paint_inline_backgrounds;
use decorations::{WavyBrush, paint_wavy_decorations};
use fragments::{ShadowGroup, TextFragment};
use layered::touches;
use live_colours::LiveColours;
use outlines::paint_inline_outlines;
use passes::{render_text_shadows, text_passes};

use peniko::Brush;
use peniko::kurbo::Affine;

use super::paint_node;
use super::painter::Painter;
use crate::computed_style::{TextShadowValue, VisibilityValue};
use crate::node::{Node, NodeTree, RawNodeId};

/// What an IFC paints between its inline backgrounds and its text: its
/// highlights (#2666), given the painter and the text contexts.
pub(super) type UnderText<'a> = &'a mut dyn FnMut(
    &mut dyn Painter,
    &mut parley::FontContext,
    &mut parley::LayoutContext<Brush>,
);

/// Paint inline content from a cached InlineLayout (IFC root).
///
/// Renders glyph runs directly from the Parley layout. Inline boxes
/// (inline-block elements) are painted by looking up the child node
/// and painting it at the Parley-computed position.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_inline_layout(
    tree: &NodeTree,
    painter: &mut dyn Painter,
    scale: f64,
    parent_x: f64,
    parent_y: f64,
    inline_layout: &crate::node::InlineLayout,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    text_shadows: &[TextShadowValue],
    transform: Affine,
    root: &Node,
    root_hidden: bool,
    under_text: Option<UnderText<'_>>,
    only: Option<RawNodeId>,
) {
    // What this paint draws (#2819): the root's own paint (`only: None`)
    // leaves out the content of each `position: relative` inline element,
    // which that element's own entry of the stacking sequence draws
    // (`only: Some(span)`), in its place among the positioned boxes.
    let layered = LayeredSpans::of(tree, inline_layout);
    let scope = match (only, layered.as_ref()) {
        (None, None) => InlineScope::All,
        (None, Some(spans)) => InlineScope::Root(spans, root.id),
        (Some(span), Some(spans)) => match spans.range(span) {
            Some(range) => InlineScope::Span(spans, root.id, span, range),
            None => return,
        },
        (Some(_), _) => return,
    };
    // The tints over the `<img>`s the root's read-only selection holds,
    // drawn over each image after it (#3853): by whichever paint draws the
    // image, the root's or a layered span's.
    let image_tints = if root_hidden {
        Vec::new()
    } else {
        super::contenteditable::selected_image_tints(root, inline_layout)
    };
    // A span's paint draws nothing of the root's own.
    let root_hidden = root_hidden || !scope.shows_root();
    // Which of the laid-out text is `visibility: hidden` (#829). `None` — the
    // common case — means all of it is shown and nothing below changes.
    let mask = TextMask::for_ifc(tree, inline_layout, root_hidden, scope);
    let mask = mask.as_ref();
    // Which of it is no longer the colour it was shaped in (#679). `None` —
    // the common case — means the layout's own brushes are current.
    let live = LiveColours::for_ifc(tree, inline_layout, root);
    let live = live.as_ref();
    // Every pass below draws from the same lines (#1066). Set up as shared
    // below when there are passes per fragment or per span list.
    let mut text = PaintText::of_ifc(inline_layout);
    // Where `font-synthesis-weight: none` keeps faux bold off (#2296).
    text.set_weight_synthesis_off(WeightSynthesisOff::for_ifc(tree, inline_layout, root));
    // Where text is filled in another colour or outlined (#2719).
    text.set_effects(TextEffects::for_ifc(tree, inline_layout, root));

    // Paint inline element backgrounds BEFORE text so text renders on top
    if !inline_layout.background_spans.is_empty() {
        paint_inline_backgrounds(
            tree,
            painter,
            scale,
            parent_x,
            parent_y,
            inline_layout,
            transform,
            &text,
            scope,
        );
    }

    // The highlights of this text — over the backgrounds above, inline ones
    // included, and under every glyph, shadow and decoration below (#2666).
    // A span's entry passes its own, which draws the root's highlights again
    // over the span's background (#2819).
    if let Some(under_text) = under_text {
        under_text(painter, font_cx, layout_cx);
    }

    // Chrome paints each text fragment's shadows and then its text before
    // the next fragment's (#1060). `None` — the common case — is where that
    // order and the one-pass order below paint the same pixels.
    if let Some(fragments) = TextFragment::in_paint_order(
        tree,
        inline_layout,
        text_shadows,
        root_hidden,
        crate::ifc::root_text_color(&root.computed_style),
        scope,
    ) {
        text.share();
        let (under, main) = text_passes(&text);
        for fragment in &fragments {
            if let Some(under) = under {
                draw_text(
                    painter,
                    &text,
                    transform * Affine::translate((parent_x, parent_y)),
                    scale,
                    Some(&fragment.mask),
                    None,
                    None,
                    Some(inline_layout),
                    live,
                    under,
                );
            }
            render_text_shadows(
                painter,
                &text,
                parent_x,
                parent_y,
                fragment.shadows,
                transform,
                scale,
                Some(&fragment.mask),
                Some(inline_layout),
            );
            draw_text(
                painter,
                &text,
                transform * Affine::translate((parent_x, parent_y)),
                scale,
                Some(&fragment.mask),
                None,
                None,
                Some(inline_layout),
                live,
                main,
            );
            if !inline_layout.decoration_spans.is_empty() {
                paint_wavy_decorations(
                    painter,
                    parent_x,
                    parent_y,
                    inline_layout,
                    transform,
                    scale,
                    Some(&fragment.mask),
                    WavyBrush::Live(tree),
                );
            }
        }
    } else {
        let (under, main) = text_passes(&text);
        if let Some(under) = under {
            draw_text(
                painter,
                &text,
                transform * Affine::translate((parent_x, parent_y)),
                scale,
                mask,
                None,
                None,
                Some(inline_layout),
                live,
                under,
            );
        }
        // Each text run casts the `text-shadow` its own element computed
        // (#1048); `None` — the common case — means every run casts the
        // root's list.
        match ShadowGroup::for_ifc(tree, inline_layout, text_shadows, root_hidden, scope) {
            None => render_text_shadows(
                painter,
                &text,
                parent_x,
                parent_y,
                text_shadows,
                transform,
                scale,
                mask,
                Some(inline_layout),
            ),
            Some(groups) => {
                text.share();
                // Every shadow under every glyph, as for one list: each
                // group's passes through a mask that keeps them to the text
                // casting them.
                for group in &groups {
                    render_text_shadows(
                        painter,
                        &text,
                        parent_x,
                        parent_y,
                        group.shadows,
                        transform,
                        scale,
                        Some(&group.mask),
                        Some(inline_layout),
                    );
                }
            }
        }
        draw_text(
            painter,
            &text,
            transform * Affine::translate((parent_x, parent_y)),
            scale,
            mask,
            None,
            None,
            Some(inline_layout),
            live,
            main,
        );

        // Wavy underlines (`text-decoration-style: wavy` — the spellcheck
        // squiggle) paint AFTER the text, so the wave reads over the glyph
        // descenders rather than being hidden by them.
        if !inline_layout.decoration_spans.is_empty() {
            paint_wavy_decorations(
                painter,
                parent_x,
                parent_y,
                inline_layout,
                transform,
                scale,
                mask,
                WavyBrush::Live(tree),
            );
        }
    }

    // The "…" of each line `text-overflow: ellipsis` cuts (#1100), after the
    // text it ends, in the style of the block container whose ellipsis it is:
    // an anonymous block box's own style is a copy of its container's
    // inherited properties, made when the box was (#1071).
    if let Some(cut) = inline_layout.ellipsis.as_deref()
        && !root_hidden
    {
        let owner = root
            .parent
            .filter(|_| root.is_anonymous_block_box)
            .and_then(|p| tree.get_live(p))
            .unwrap_or(root);
        paint_ellipsis(
            painter,
            cut,
            parent_x,
            parent_y,
            transform,
            scale,
            &owner.computed_style.text_shadow,
            crate::ifc::root_text_color(&owner.computed_style),
            owner.computed_style.font_synthesis_weight,
        );
    }

    // Paint inline-block boxes by looking them up in tree and painting
    let hidden_boxes = inline_layout
        .ellipsis
        .as_deref()
        .map_or(&[][..], |c| c.hidden_boxes.as_slice());
    // Walking a line's items walks its clusters; a layout with no inline box
    // has nothing to find.
    let lines = if inline_layout.layout.inline_boxes().len() == 0 {
        None
    } else {
        Some(inline_layout.layout.lines())
    };
    let window = scope.window();
    for line in lines.into_iter().flatten() {
        let lr = line.text_range();
        if !touches(window, lr.start, lr.end) {
            continue;
        }
        for item in line.items() {
            if let parley::layout::PositionedLayoutItem::InlineBox(positioned_box) = item {
                if crate::ifc::is_edge_box(positioned_box.id) {
                    continue;
                }
                let child_id = positioned_box.id as RawNodeId;
                // An atomic inline past an ellipsis cut is hidden whole; one
                // in a layered span is drawn by the span's entry (#2819).
                if hidden_boxes.contains(&child_id) || !scope.shows(tree, child_id) {
                    continue;
                }
                paint_node(
                    tree, child_id, painter, scale, parent_x, parent_y, font_cx, layout_cx,
                    transform,
                );
                let tints = image_tints.iter().filter(|t| t.0 == child_id);
                let rects: Vec<_> = tints.map(|t| t.1).collect();
                if !rects.is_empty() && image_shown(tree, child_id) {
                    super::contenteditable::paint_selection_rects(
                        painter, transform, rects, parent_x, parent_y, scale,
                    );
                }
            }
        }
    }

    // The outlines of its inline elements, over everything they hold
    // (#2973). Nothing to look for until an inline element has had one.
    if tree.paint_features.inline_outlines {
        paint_inline_outlines(
            tree,
            painter,
            scale,
            parent_x,
            parent_y,
            inline_layout,
            transform,
            scope,
        );
    }
}

/// Whether atomic inline `id` is drawn: a `visibility: hidden` image is not,
/// and neither is its selection's tint (#3853).
fn image_shown(tree: &NodeTree, id: RawNodeId) -> bool {
    tree.get_live(id).is_some_and(|n| {
        !matches!(
            n.computed_style.visibility,
            VisibilityValue::Hidden | VisibilityValue::Collapse
        )
    })
}

/// Draw the "…" of every line a `text-overflow: ellipsis` cut ends (#1100):
/// the root's `text-shadow` list under it, then the glyph in the root's
/// colour as it is now (a transition frame writes it with no re-shape).
#[allow(clippy::too_many_arguments)]
fn paint_ellipsis(
    painter: &mut dyn Painter,
    cut: &crate::node::EllipsisCut,
    parent_x: f64,
    parent_y: f64,
    transform: Affine,
    scale: f64,
    text_shadows: &[TextShadowValue],
    color: peniko::Color,
    weight_synthesis: bool,
) {
    let mut text = PaintText::new(&cut.glyph);
    text.set_weight_synthesis_off(WeightSynthesisOff::uniform(weight_synthesis));
    let brush = Brush::Solid(color);
    for mark in &cut.marks {
        let x = parent_x + mark.x as f64 * scale;
        let y = parent_y + mark.y as f64 * scale;
        render_text_shadows(
            painter,
            &text,
            x,
            y,
            text_shadows,
            transform,
            scale,
            None,
            None,
        );
        draw_text(
            painter,
            &text,
            transform * Affine::translate((x, y)),
            scale,
            None,
            Some(&brush),
            None,
            None,
            None,
            TextPass::Main,
        );
    }
}

/// Whether `node` is `visibility: hidden` or `collapse` — nothing of its own is
/// drawn. `visibility` inherits, so an element under a hidden ancestor answers
/// `true` too unless it declared `visible` itself.
pub(super) fn is_hidden(node: &Node) -> bool {
    matches!(
        node.computed_style.visibility,
        VisibilityValue::Hidden | VisibilityValue::Collapse
    )
}

/// The element whose computed style a text range is drawn with: its text
/// node's DOM parent.
fn range_element<'a>(tree: &'a NodeTree, range: &crate::node::IfcTextRange) -> Option<&'a Node> {
    tree.get(range.node_id)
        .and_then(|t| t.parent)
        .and_then(|p| tree.get_live(p))
}
