//! Text rendering functions.

use crate::node::RawNodeId;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, Rect, Stroke, Vec2};
use peniko::{Brush, Fill};

use super::painter::{GlyphSynthesis, PaintGlyph, Painter};
use crate::computed_style::{TextPaintValue, TextShadowValue, VisibilityValue};
use crate::node::{Node, NodeTree};

use super::paint_node;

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

/// Paint the background and border of inline elements (code, mark, etc.).
///
/// The rectangles are [`inline_background_rects`]'s, which the clip proof
/// (`layer_bounds`, #1762) reads too: they reach past the line box by the
/// element's padding and border, so a box whose text fits can still have
/// something to clip. The background covers the border box; the border is
/// drawn in its style by the block border painter, its left and right sides
/// on the fragments that close them (#1426, #2396).
///
/// An element with an image layer (a gradient, a `url()`, #2884) is drawn by
/// the block background painter, fragment by fragment, each fragment the
/// painting area and the positioning area the fragments laid side by side on
/// one line, in line order (`box-decoration-break: slice`, Chrome's default):
/// the second line's fragment continues the gradient where the first's
/// stopped.
#[allow(clippy::too_many_arguments)]
fn paint_inline_backgrounds(
    tree: &NodeTree,
    painter: &mut dyn Painter,
    scale: f64,
    parent_x: f64,
    parent_y: f64,
    inline_layout: &crate::node::InlineLayout,
    css_transform: Affine,
    text: &PaintText<'_>,
    scope: InlineScope<'_>,
) {
    use peniko::kurbo::RoundedRect;

    let transform = css_transform * Affine::translate((parent_x, parent_y));
    // The widths of the fragments of each element with an image layer, in
    // line order (#2884): where its layer is laid out from. Empty — no walk —
    // when no element has one.
    let mut slices: std::collections::HashMap<RawNodeId, (Vec<f64>, usize)> =
        std::collections::HashMap::new();
    let imaged = |id: RawNodeId| {
        tree.get(id)
            .is_some_and(|o| crate::ifc::has_inline_image(&o.computed_style))
    };
    if inline_layout
        .background_spans
        .iter()
        .any(|s| touches(scope.window(), s.start, s.end) && imaged(s.owner))
    {
        inline_background_rects(
            |id| tree.get(id),
            inline_layout,
            scale,
            scope.window(),
            |frag| {
                if imaged(frag.span.owner) {
                    let widths = &mut slices.entry(frag.span.owner).or_default().0;
                    widths.push(frag.rect.width());
                }
            },
        );
    }
    inline_background_rects(
        |id| tree.get(id),
        inline_layout,
        scale,
        scope.window(),
        |frag| {
            let bg_span = frag.span;
            // A layered span's box, and the boxes inside it, are drawn by
            // its entry (#2819).
            if !scope.shows(tree, bg_span.owner) {
                return;
            }
            let rect = frag.rect;
            // `background-clip: text` (#2719): the element's own text
            // (its byte range, descendants' included) cuts it.
            let clips_text = tree
                .get(bg_span.owner)
                .is_some_and(|o| o.computed_style.background_clip_text.last() == Some(&true));
            let shape_of = |rect: Rect| -> super::painter::PaintShape {
                if bg_span.border_radius > 0.0 {
                    let r = bg_span.border_radius as f64 * scale;
                    RoundedRect::from_rect(rect, r).into()
                } else {
                    rect.into()
                }
            };
            if let Some((widths, next)) = slices.get_mut(&bg_span.owner)
                && let Some(owner) = tree.get(bg_span.owner)
            {
                // The fragments side by side, this one at its place: the
                // positioning area it takes its piece of the layer from.
                let before: f64 = widths[..(*next).min(widths.len())].iter().sum();
                let total: f64 = widths.iter().sum();
                *next += 1;
                let x0 = rect.x0 - before;
                let area = Rect::new(x0, rect.y0, x0 + total.max(rect.width()), rect.y1);
                let shape = shape_of(rect);
                let only = TextMask::only(bg_span.start, bg_span.end);
                let black = Brush::Solid(peniko::Color::BLACK);
                let mut mask = |p: &mut dyn Painter| {
                    super::text_clip::draw_text_mask(
                        p,
                        text,
                        transform,
                        scale,
                        &only,
                        &black,
                        inline_layout,
                    )
                };
                super::background::paint_background(
                    painter,
                    tree,
                    &owner.computed_style,
                    scale,
                    area,
                    Fill::NonZero,
                    &shape,
                    transform,
                    clips_text.then_some(&mut mask as super::background::TextClip<'_>),
                );
            } else if bg_span.color.components[3] > 0.0 {
                let brush = Brush::Solid(bg_span.color);
                let shape = shape_of(rect);
                if clips_text {
                    let only = TextMask::only(bg_span.start, bg_span.end);
                    let black = Brush::Solid(peniko::Color::BLACK);
                    super::text_clip::clip_to_text(
                        painter,
                        transform,
                        &rect.into(),
                        |p| p.fill(Fill::NonZero, transform, &brush, &shape),
                        &mut |p: &mut dyn Painter| {
                            super::text_clip::draw_text_mask(
                                p,
                                text,
                                transform,
                                scale,
                                &only,
                                &black,
                                inline_layout,
                            )
                        },
                    );
                } else {
                    painter.fill(Fill::NonZero, transform, &brush, &shape);
                }
            }
            // The border: top and bottom on every fragment, the left and right
            // on the fragments that close them (`box-decoration-break:
            // slice`). Each fragment's sides go through the block border
            // painter (#2396), so a dashed, dotted, double or 3D style is
            // drawn as a box's is, its dashes fitted to the fragment's own
            // sides; an open end is a side of width 0.
            let Some(cs) = tree.get(bg_span.owner).map(|o| &o.computed_style) else {
                return;
            };
            let [bt, br, bb, bl] = inline_border_widths(cs);
            if bt + br + bb + bl <= 0.0 {
                return;
            }
            let current = cs.color.unwrap_or(peniko::Color::BLACK);
            let side =
                |w: f64, c: Option<peniko::Color>, s| (w as f32, Some(c.unwrap_or(current)), s);
            let sides = [
                side(bt, cs.border_top_color, cs.border_top_style),
                side(
                    if frag.closes_right { br } else { 0.0 },
                    cs.border_right_color,
                    cs.border_right_style,
                ),
                side(bb, cs.border_bottom_color, cs.border_bottom_style),
                side(
                    if frag.closes_left { bl } else { 0.0 },
                    cs.border_left_color,
                    cs.border_left_style,
                ),
            ];
            super::borders::paint_border_sides(
                painter,
                &sides,
                scale,
                rect.x0,
                rect.y0,
                rect.width(),
                rect.height(),
                super::radii::BorderRadii::ZERO,
                transform,
            );
        },
    );
}

/// The inline elements of these lines that draw an outline (#2973), each as
/// a span over its bytes with its padding, as its style is now: an outline
/// is drawn round its fragments' border boxes, which are a background's. A
/// focus ring is a restyle, which re-shapes nothing, so these are found at
/// paint rather than recorded with the lines' background spans.
///
/// Its bytes are those of its text and the places of its atomic inlines, so
/// a link holding only an `<img>`, an `<svg>` or an inline-block icon is
/// outlined round it (review of #2986). An element holding neither (an
/// empty `<a>`) and a split inline (#513, whose blocks are boxes of their
/// own) are left out.
/// Called only once some inline element has had an outline
/// ([`PaintFeatures::inline_outlines`](crate::PaintFeatures::inline_outlines)).
pub(crate) fn inline_outline_spans<'a>(
    get: impl Fn(RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
) -> Vec<crate::node::InlineBackgroundSpan> {
    let owners: Vec<&Node> = inline_layout
        .child_positions
        .iter()
        .filter_map(|&(id, _)| get(id))
        .filter(|n| {
            n.is_element()
                && n.display_mode == crate::node::DisplayMode::Inline
                && !n.is_split_inline()
                && crate::ifc::has_outline(&n.computed_style)
        })
        .collect();
    if owners.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for owner in owners {
        // Its bytes: those of every text node under it, and the place of
        // every atomic inline under it (an `<img>`, an `<svg>`, an
        // inline-block icon), whose box holds no text (review of #2986).
        let mut range: Option<(usize, usize)> = None;
        let mut take = |a: usize, b: usize| {
            let (x, y) = range.unwrap_or((a, b));
            range = Some((x.min(a), y.max(b)));
        };
        for r in &inline_layout.text_ranges {
            if is_inside(&get, r.node_id, owner.id) {
                take(r.flat_start, r.flat_end);
            }
        }
        // An evicted layout holds no inline box (`text_residency`), so its
        // glyphs are not needed to say so.
        if inline_layout.layout.inline_box_count() > 0 {
            for b in inline_layout.layout.inline_boxes() {
                if !crate::ifc::is_edge_box(b.id) && is_inside(&get, b.id as RawNodeId, owner.id) {
                    take(b.index, b.index);
                }
            }
        }
        let Some((start, end)) = range else {
            continue;
        };
        let cs = &owner.computed_style;
        out.push(crate::node::InlineBackgroundSpan {
            owner: owner.id,
            start,
            end,
            color: peniko::Color::TRANSPARENT,
            padding_left: cs.padding_left.to_px(),
            padding_right: cs.padding_right.to_px(),
            padding_top: cs.padding_top.to_px(),
            padding_bottom: cs.padding_bottom.to_px(),
            border_radius: cs.border_radius_top_left.to_px(),
        });
    }
    out
}

/// Whether node `id` is under element `owner` (not `owner` itself).
fn is_inside<'a>(
    get: impl Fn(RawNodeId) -> Option<&'a Node>,
    id: RawNodeId,
    owner: RawNodeId,
) -> bool {
    let mut up = get(id).and_then(|n| n.parent);
    for _ in 0..256 {
        match up {
            Some(p) if p == owner => return true,
            Some(p) => up = get(p).and_then(|n| n.parent),
            None => return false,
        }
    }
    false
}

/// Each outline [`paint_inline_outlines`] draws, as `(owner, fragment border
/// boxes)`, in device px relative to the IFC root's content origin, for the
/// elements `scope` shows. A fragment holding an atomic inline is as tall as
/// the line's content area, so it holds the box (Chrome outlines the box and
/// the element's own font box, review of #2986: the same where the box is
/// alone in the element).
///
/// The fragments are found in the glyphs. An evicted layout has none
/// (`text_residency`), and only paint shapes it again, so for one the walks
/// that measure outline ink without painting (the clip proof, damage ink)
/// get [`super::evicted_ink::outline_reach`] instead: one rect per element that holds
/// every fragment it could have. Paint itself reads a root only through
/// `ensure_drawn`, so it always draws the fragments.
pub(super) fn inline_outline_fragments<'a>(
    get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
    inline_layout: &crate::node::InlineLayout,
    scale: f64,
    window: Option<(usize, usize)>,
    mut shows: impl FnMut(RawNodeId) -> bool,
) -> Vec<(RawNodeId, Vec<Rect>)> {
    let spans = inline_outline_spans(get, inline_layout);
    if !spans.is_empty() && !inline_layout.layout.is_resident() {
        return spans
            .iter()
            .filter(|span| shows(span.owner))
            .filter_map(|span| {
                let rect = super::evicted_ink::outline_reach(get, inline_layout, span, scale)?;
                Some((span.owner, vec![rect]))
            })
            .collect();
    }
    let mut out: Vec<(RawNodeId, Vec<Rect>)> = Vec::new();
    span_box_rects(get, inline_layout, &spans, false, scale, window, |frag| {
        let owner = frag.span.owner;
        if !shows(owner) {
            return;
        }
        match out.last_mut() {
            Some((o, rects)) if *o == owner => rects.push(frag.rect),
            _ => out.push((owner, vec![frag.rect])),
        }
    });
    out
}

/// The outlines of the inline elements of these lines (#2973), round their
/// fragments as Chrome 158 draws them: a fragment whose outline meets no
/// other's is outlined on its own, as a box is (any style); fragments whose
/// outlines meet — lines close enough that the bands touch or overlap — are
/// outlined as one shape, the band round the union of the fragments grown by
/// `outline-offset`, with the gaps between them inside it
/// ([`outline_union_ring`]). Drawn after the lines' text and boxes.
#[allow(clippy::too_many_arguments)]
fn paint_inline_outlines(
    tree: &NodeTree,
    painter: &mut dyn Painter,
    scale: f64,
    parent_x: f64,
    parent_y: f64,
    inline_layout: &crate::node::InlineLayout,
    css_transform: Affine,
    scope: InlineScope<'_>,
) {
    let get = |id| tree.get(id);
    let outlines = inline_outline_fragments(get, inline_layout, scale, scope.window(), |id| {
        scope.shows(tree, id)
    });
    let transform = css_transform * Affine::translate((parent_x, parent_y));
    for (owner, rects) in outlines {
        let Some(node) = tree.get(owner) else {
            continue;
        };
        let cs = &node.computed_style;
        let Some(color) = cs.outline_color else {
            continue;
        };
        let reach = (cs.outline_offset + cs.outline_width) as f64 * scale;
        for group in outline_groups(&rects, reach) {
            if let [r] = group.as_slice() {
                super::borders::paint_outline(
                    painter,
                    node,
                    scale,
                    r.x0,
                    r.y0,
                    r.width(),
                    r.height(),
                    super::radii::BorderRadii::ZERO,
                    transform,
                );
            } else if let Some(ring) = outline_union_ring(
                &group,
                cs.outline_offset as f64 * scale,
                cs.outline_width as f64 * scale,
            ) {
                painter.fill_color(Fill::NonZero, transform, color, &ring.into());
            }
        }
    }
}

/// `rects` split into the groups whose outlines meet: two fragments are in
/// one group when their boxes grown by `reach` (the outline's offset and
/// width) touch or overlap, directly or through others.
fn outline_groups(rects: &[Rect], reach: f64) -> Vec<Vec<Rect>> {
    let grown: Vec<Rect> = rects.iter().map(|r| r.inflate(reach, reach)).collect();
    let meet = |a: &Rect, b: &Rect| a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1;
    let mut group: Vec<usize> = (0..rects.len()).collect();
    fn find(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for i in 0..rects.len() {
        for j in i + 1..rects.len() {
            if meet(&grown[i], &grown[j]) {
                let (a, b) = (find(&mut group, i), find(&mut group, j));
                group[a] = b;
            }
        }
    }
    let mut out: Vec<(usize, Vec<Rect>)> = Vec::new();
    for (i, r) in rects.iter().enumerate() {
        let g = find(&mut group, i);
        match out.iter_mut().find(|(k, _)| *k == g) {
            Some((_, v)) => v.push(*r),
            None => out.push((g, vec![*r])),
        }
    }
    out.into_iter().map(|(_, v)| v).collect()
}

/// The band an outline `width` wide draws round fragments `rects` grown by
/// `offset`, taken as one shape (#2973): the union `O` of the rects grown by
/// `offset + width`, less `O` shrunk by `width` — so a gap between two
/// fragments that the outer union closes is inside the shape and drawn
/// over by nothing, as Chrome 158 draws two lines' fragments whose outlines
/// meet (one band round both, none between them). As rectangles on the grid
/// of the shapes' edges, one path. `None` when it is empty.
fn outline_union_ring(rects: &[Rect], offset: f64, width: f64) -> Option<peniko::kurbo::BezPath> {
    use peniko::kurbo::{BezPath, Shape};
    const EPS: f64 = 1e-6;
    let outer: Vec<Rect> = rects
        .iter()
        .map(|r| r.inflate(offset + width, offset + width))
        .filter(|r| r.width() > 0.0 && r.height() > 0.0)
        .collect();
    if outer.is_empty() || width <= 0.0 {
        return None;
    }
    let sorted = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < EPS);
        v
    };
    // The grid of `O`'s own edges, and whether each of its cells is in `O`.
    let ox = sorted(outer.iter().flat_map(|r| [r.x0, r.x1]).collect());
    let oy = sorted(outer.iter().flat_map(|r| [r.y0, r.y1]).collect());
    let in_outer = |x: f64, y: f64| {
        outer
            .iter()
            .any(|r| x > r.x0 && x < r.x1 && y > r.y0 && y < r.y1)
    };
    let o_cell: Vec<Vec<bool>> = (0..oy.len().saturating_sub(1))
        .map(|j| {
            (0..ox.len().saturating_sub(1))
                .map(|i| in_outer((ox[i] + ox[i + 1]) / 2.0, (oy[j] + oy[j + 1]) / 2.0))
                .collect()
        })
        .collect();
    // Whether the square `width` round a point is inside `O`: every cell of
    // `O`'s grid that the square overlaps is in `O`.
    let square_inside = |x: f64, y: f64| {
        let (x0, x1, y0, y1) = (x - width, x + width, y - width, y + width);
        if x0 < ox[0] - EPS || x1 > ox[ox.len() - 1] + EPS {
            return false;
        }
        if y0 < oy[0] - EPS || y1 > oy[oy.len() - 1] + EPS {
            return false;
        }
        for j in 0..oy.len() - 1 {
            if oy[j + 1] <= y0 + EPS || oy[j] >= y1 - EPS {
                continue;
            }
            for i in 0..ox.len() - 1 {
                if ox[i + 1] <= x0 + EPS || ox[i] >= x1 - EPS {
                    continue;
                }
                if !o_cell[j][i] {
                    return false;
                }
            }
        }
        true
    };
    // The ring's grid: `O`'s edges and the same moved in by `width`, where
    // the shrunk shape's edges are.
    let gx = sorted(ox.iter().flat_map(|&x| [x, x - width, x + width]).collect());
    let gy = sorted(oy.iter().flat_map(|&y| [y, y - width, y + width]).collect());
    let mut path = BezPath::new();
    for j in 0..gy.len().saturating_sub(1) {
        let my = (gy[j] + gy[j + 1]) / 2.0;
        let mut run: Option<f64> = None;
        for i in 0..gx.len() {
            let ring = i + 1 < gx.len() && {
                let mx = (gx[i] + gx[i + 1]) / 2.0;
                in_outer(mx, my) && !square_inside(mx, my)
            };
            match (ring, run) {
                (true, None) => run = Some(gx[i]),
                (false, Some(x0)) => {
                    path.extend(Rect::new(x0, gy[j], gx[i], gy[j + 1]).path_elements(0.1));
                    run = None;
                }
                _ => {}
            }
        }
    }
    (!path.elements().is_empty()).then_some(path)
}

/// The union of the opaque backgrounds that layered span `span`'s entry fills
/// (its own, and those of the inline elements in it that it draws), in device px
/// relative to the IFC root's content origin: where its background covers
/// what the root drew under it (#2819). `None` when it fills none.
pub(super) fn layered_background_path(
    tree: &NodeTree,
    inline_layout: &crate::node::InlineLayout,
    scale: f64,
    root: RawNodeId,
    span: RawNodeId,
) -> Option<peniko::kurbo::BezPath> {
    let spans = LayeredSpans::of(tree, inline_layout)?;
    let range = spans.range(span)?;
    let scope = InlineScope::Span(&spans, root, span, range);
    let mut path = peniko::kurbo::BezPath::new();
    inline_background_rects(
        |id| tree.get(id),
        inline_layout,
        scale,
        scope.window(),
        |frag| {
            // Only an opaque fill hides what is under it; one clipped to its
            // text (#2719) covers the glyphs alone, which are drawn over the
            // highlight anyway.
            let clipped_to_text = tree
                .get(frag.span.owner)
                .is_some_and(|o| o.computed_style.background_clip_text.last() == Some(&true));
            if frag.span.color.components[3] >= 1.0
                && !clipped_to_text
                && scope.shows(tree, frag.span.owner)
            {
                let r = frag.rect;
                path.move_to((r.x0, r.y0));
                path.line_to((r.x1, r.y0));
                path.line_to((r.x1, r.y1));
                path.line_to((r.x0, r.y1));
                path.close_path();
            }
        },
    );
    (!path.elements().is_empty()).then_some(path)
}

/// An inline element's border widths, `[top, right, bottom, left]` in CSS
/// px: 0 for a side styled `none` or `hidden`.
pub(super) fn inline_border_widths(cs: &crate::computed_style::ComputedStyle) -> [f64; 4] {
    use crate::computed_style::BorderStyleValue as S;
    let border = |w: f32, s: S| {
        if matches!(s, S::None | S::Hidden) {
            0.0
        } else {
            w.max(0.0) as f64
        }
    };
    [
        border(cs.border_top_width.to_px(), cs.border_top_style),
        border(cs.border_right_width.to_px(), cs.border_right_style),
        border(cs.border_bottom_width.to_px(), cs.border_bottom_style),
        border(cs.border_left_width.to_px(), cs.border_left_style),
    ]
}

/// One line's piece of an inline element's box ([`inline_background_rects`]).
pub(super) struct InlineBoxFragment<'a> {
    /// The element's span, as it is styled now.
    pub span: &'a crate::node::InlineBackgroundSpan,
    /// The fragment's border box, in device px relative to the IFC root's
    /// content origin.
    pub rect: Rect,
    /// The fragment holds the element's left edge (its start on a
    /// left-to-right line, its end on a right-to-left one).
    pub closes_left: bool,
    /// The fragment holds the element's right edge.
    pub closes_right: bool,
}

/// Every fragment [`paint_inline_backgrounds`] fills, in device px relative
/// to the IFC root's content origin (before its CSS transform).
///
/// One per line the element is on: its glyphs' extent, by Parley's cluster
/// byte-to-position mapping, joined with its edge boxes on that line less
/// their margins (#1426) — the start padding and border on its first line,
/// the end ones on its last (CSS `box-decoration-break: slice`) — grown
/// vertically by its padding and border. An element `vertical-align` moved
/// ([`crate::node::InlineLayout::element_shift`], #1817) takes its own
/// text's content area where parley drew it, not the grown line's (#1357):
/// a `<sup>`'s background is around the raised text. It is moved by the
/// offset of the relative inline elements it is or is in
/// ([`crate::node::InlineLayout::element_relative_offset`], #1425).
///
/// The layout is built in CSS px, so everything here is multiplied by
/// `scale`, as [`render_text`] scales the glyphs drawn over it (#1762).
///
/// `get` looks a node up (the tree's own, or a slab borrowed elsewhere).
pub(super) fn inline_background_rects<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    scale: f64,
    window: Option<(usize, usize)>,
    f: impl FnMut(InlineBoxFragment<'_>),
) {
    span_box_rects(
        get,
        inline_layout,
        &inline_layout.background_spans,
        true,
        scale,
        window,
        f,
    );
}

/// [`inline_background_rects`] for the elements `spans` names: their
/// fragments' border boxes, snapped as a background's are. `live` re-reads
/// each recorded span from its owner's style as it is now (and skips an
/// owner that no longer draws a background or border), as a recorded
/// background span needs; `false` takes `spans` as they are, for spans
/// built from the styles of this paint ([`inline_outline_spans`]).
fn span_box_rects<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    spans: &[crate::node::InlineBackgroundSpan],
    live: bool,
    scale: f64,
    window: Option<(usize, usize)>,
    mut f: impl FnMut(InlineBoxFragment<'_>),
) {
    if spans.is_empty() {
        return;
    }
    // What each line holds, read in one pass over the lines: asking every
    // line's items again for every span made a paragraph of many pills
    // quadratic (500 pills in 1500 runs took a second a paint).
    let lines = FragmentLines::of(inline_layout);
    // The atomic inlines each element holds, by line (#2597).
    let held = atomic_boxes_held(&get, spans, &lines);

    for bg_span in spans {
        // Only the elements in a span's window, for its entry (#2819).
        if !touches(window, bg_span.start, bg_span.end) {
            continue;
        }
        // The background is the inline element's own visual, so it follows
        // that element's visibility — not the visibility of the text inside
        // it, which a `visibility: visible` child can override (#829).
        let owner = get(bg_span.owner);
        if owner.is_some_and(is_hidden) {
            continue;
        }
        // The rectangle is the element's as it is styled **now**: a
        // transition or animation frame writes its colour, padding and radius
        // with no re-shape (#679). A background faded out to nothing draws
        // nothing; only an owner that is gone falls back to what was recorded.
        let current;
        let bg_span = match owner {
            Some(_) if !live => bg_span,
            Some(owner) => {
                match crate::ifc::inline_background_span(owner, bg_span.start, bg_span.end) {
                    Some(span) => {
                        current = span;
                        &current
                    }
                    None => continue,
                }
            }
            None => bg_span,
        };
        let boxes = held.get(&bg_span.owner).map_or(&[][..], Vec::as_slice);
        let on = lines_of_span(&lines.ranges, bg_span.start, bg_span.end, true);
        note_span_line_visits(on.len());
        // Each edge on the nearest device pixel, as Chrome 156 snaps a
        // fragment's box (#2607): the IFC root's content origin is on the
        // device grid, so its own grid is the device's. The rule a block
        // box's edges snap by (#2368).
        let snap = |v: f64| super::pixel_snap::snap_edge(v * scale);
        span_fragment_rects(
            &get,
            inline_layout,
            &lines,
            boxes,
            owner,
            bg_span,
            on,
            |rect, closes_left, closes_right| {
                f(InlineBoxFragment {
                    span: bg_span,
                    rect: Rect::new(snap(rect.x0), snap(rect.y0), snap(rect.x1), snap(rect.y1)),
                    closes_left,
                    closes_right,
                });
            },
        );
    }
}

/// The border box of each of an element's fragments, in CSS px relative to
/// the IFC root's content origin, with whether it closes its left and its
/// right side: what [`inline_background_rects`] draws, and what a point over
/// an element's padding or border finds ([`inline_element_at`], #2618).
/// `owner` is the element (`None` once it is gone), `span` its bytes and
/// padding, `boxes` the atomic inlines it holds by line
/// ([`atomic_boxes_held`]), `on` the lines it may be on.
#[allow(clippy::too_many_arguments)]
fn span_fragment_rects<'a>(
    get: &impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    lines: &FragmentLines,
    boxes: &[(usize, f64, f64)],
    owner: Option<&Node>,
    bg_span: &crate::node::InlineBackgroundSpan,
    on: std::ops::Range<usize>,
    mut f: impl FnMut(Rect, bool, bool),
) {
    let layout = &inline_layout.layout;
    {
        let style = owner.map(|o| &*o.computed_style);
        let ltr = owner.is_none_or(crate::ifc::element_is_ltr);
        let px = |v: crate::computed_style::LengthPercentageAutoValue| match v {
            crate::computed_style::LengthPercentageAutoValue::Length(px) => px as f64,
            _ => 0.0,
        };
        let (margin_left, margin_right) =
            style.map_or((0.0, 0.0), |cs| (px(cs.margin_left), px(cs.margin_right)));
        let [bt, _, bb, _] = style.map_or([0.0; 4], inline_border_widths);
        let shift = inline_layout.element_shift(bg_span.owner, get) as f64;
        // And the offset of the relative inline elements it is or is in
        // (#1425): its box moves with its text.
        let (mdx, mdy) = inline_layout.element_relative_offset(bg_span.owner, get);
        let (mdx, mdy) = (mdx as f64, mdy as f64);

        for i in on {
            let (Some(line), Some(content)) = (layout.get(i), lines.lines.get(i)) else {
                continue;
            };
            let line_range = lines.ranges[i].clone();

            // The element's edge boxes on this line, as `(x, width)`.
            let (mut start_box, mut end_box) = (None, None);
            for &(o, end, x, w) in &content.edges {
                if o == bg_span.owner {
                    let slot = if end { &mut end_box } else { &mut start_box };
                    *slot = Some((x, w));
                }
            }

            // The element's content on this line: its glyphs' extent, less
            // the white space the line hangs at its end (#2607), and the
            // atomic inlines it holds (#2597).
            let mut text_extent = content.extent(bg_span.start, bg_span.end);
            for &(_, x0, x1) in boxes.iter().filter(|b| b.0 == i) {
                text_extent = Some(text_extent.map_or((x0, x1), |(a, b)| (a.min(x0), b.max(x1))));
            }
            if start_box.is_none() && end_box.is_none() && text_extent.is_none() {
                continue;
            }

            // Each edge box without its margin, which is on its outer side:
            // the left of a left-to-right start box and of a right-to-left
            // end box.
            let inner = |(x, w): (f64, f64), outer_left: bool| {
                if outer_left {
                    (x + margin_left, x + w)
                } else {
                    (x, x + w - margin_right)
                }
            };
            let mut pieces: Vec<(f64, f64)> = Vec::with_capacity(3);
            pieces.extend(text_extent);
            pieces.extend(start_box.map(|b| inner(b, ltr)));
            pieces.extend(end_box.map(|b| inner(b, !ltr)));
            let left = pieces.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
            let right = pieces.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
            let (closes_left, closes_right) = if ltr {
                (start_box.is_some(), end_box.is_some())
            } else {
                (end_box.is_some(), start_box.is_some())
            };

            let line_metrics = line.metrics();
            let baseline = line_metrics.baseline as f64;
            // The content area: the line's ascent and descent, or, for an
            // element `vertical-align` moved, its own text's where parley put
            // it. The line grows to hold the moved span (#1357), so its
            // extent moved by the shift would count it twice.
            let moved = (shift != 0.0)
                .then(|| {
                    let at = bg_span.start.max(line_range.start);
                    crate::ifc::span_content_box(layout, &line, at)
                })
                .flatten();
            let (top, bottom) = match moved {
                Some((t, b)) => (t as f64, b as f64),
                None => (
                    baseline - crate::ifc::line_ascent(line_metrics) as f64,
                    baseline + crate::ifc::line_descent(line_metrics) as f64,
                ),
            };
            let pt = bg_span.padding_top as f64;
            let pb = bg_span.padding_bottom as f64;

            // The border box: the content area grown by the padding and the
            // border (those of the sides it closes are in its edge boxes),
            // moved by any relative offset (#1425).
            let rect = Rect::new(
                left + mdx,
                top - pt - bt + mdy,
                right.max(left) + mdx,
                bottom + pb + bb + mdy,
            );
            f(rect, closes_left, closes_right);
        }
    }
}

/// What [`inline_background_rects`] reads of each line, gathered in one pass
/// over the lines.
struct FragmentLines {
    /// Each line's bytes of the text. A line holding no text (only atomic
    /// inlines or edge boxes) is the empty range where the text before it
    /// ends: parley answers `usize::MAX..0` for it, which no byte search
    /// finds, so an element holding only an atomic inline drew nothing
    /// (#2597).
    ranges: Vec<std::ops::Range<usize>>,
    lines: Vec<crate::ifc::LineContent>,
}

impl FragmentLines {
    fn of(inline: &crate::node::InlineLayout) -> Self {
        Self::of_lines(inline, 0..usize::MAX)
    }

    /// [`Self::of`], with the content of the lines in `read` only: every
    /// line's text range, and an empty content elsewhere.
    fn of_lines(inline: &crate::node::InlineLayout, read: std::ops::Range<usize>) -> Self {
        let layout = &inline.layout;
        let mut ranges = Vec::with_capacity(layout.len());
        let mut lines = Vec::with_capacity(layout.len());
        let mut text_end = 0;
        for (i, line) in layout.lines().enumerate() {
            let range = line.text_range();
            let range = if range.start > range.end {
                text_end..text_end
            } else {
                range
            };
            text_end = range.end;
            ranges.push(range);
            lines.push(if read.contains(&i) {
                crate::ifc::LineContent::of(&line, inline)
            } else {
                crate::ifc::LineContent::default()
            });
        }
        Self { ranges, lines }
    }
}

/// The atomic inlines each element with a background span holds, as `(line,
/// left, right)`: every inline element an atomic inline stands in, up to the
/// first ancestor that is not one (#2597). An element's box takes in the
/// atomic inlines it holds as it takes in its text.
fn atomic_boxes_held<'a>(
    get: &impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    spans: &[crate::node::InlineBackgroundSpan],
    lines: &FragmentLines,
) -> std::collections::HashMap<crate::node::RawNodeId, Vec<(usize, f64, f64)>> {
    let mut held: std::collections::HashMap<_, Vec<(usize, f64, f64)>> =
        std::collections::HashMap::new();
    if lines.lines.iter().all(|l| l.atomics.is_empty()) {
        return held;
    }
    let owners: std::collections::HashSet<crate::node::RawNodeId> =
        spans.iter().map(|s| s.owner).collect();
    for (i, line) in lines.lines.iter().enumerate() {
        for &(id, x0, x1) in &line.atomics {
            let mut at = get(id).and_then(|n| n.parent);
            while let Some(node) = at.and_then(get) {
                let inline = node.is_element()
                    && (node.display_mode == crate::node::DisplayMode::Inline
                        || node.inline_flow_role() == crate::node::InlineFlowRole::Contents);
                if !inline {
                    break;
                }
                if owners.contains(&node.id) {
                    held.entry(node.id).or_default().push((i, x0, x1));
                }
                at = node.parent;
            }
        }
    }
    held
}

/// The inline element of `inline_layout`'s lines whose box holds the point
/// `(x, y)`, in CSS px relative to the IFC root's content origin (the space
/// its glyphs are looked up in): the border box of one of its fragments,
/// where `inline_background_rects` draws it, its padding and border
/// included and its margin not. Chrome 157's `elementFromPoint` answers the
/// element over its padding and border, where no glyph is (#2618).
///
/// The elements asked are those whose box reaches past their glyphs: one
/// with a background or a border (each recorded span, as styled now) or a
/// padding; not a hidden one, which paint draws no box for. Of those that
/// hold the point the last in document order answers, as the last painted
/// is the first hit: a nested element before the one around it.
///
/// `get` looks a node up. Read from the lines as they stand and the styles
/// as they are, so it keeps nothing to go stale. Every pointer move off a
/// glyph asks it (#2648), so it measures only the elements on the lines
/// near the point, unless one is moved off its line.
pub fn inline_element_at<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    x: f32,
    y: f32,
) -> Option<crate::node::RawNodeId> {
    inline_element_at_where(get, inline_layout, x, y, |_| true)
}

/// A rectangle, in CSS px relative to the IFC root's content origin, that
/// holds every fragment [`inline_element_at`] can find in `inline_layout`:
/// each line's content area and line box, grown by the largest padding and
/// border above and below of its inline elements, as wide as the line's
/// reach, moved as far as any relative inline element is. `None` when no
/// inline element has a box (a padding, a border or a background).
///
/// An inline element's padding reaches past its block's box where its line
/// is near the box's edge, and is hit there in Chrome 157 (#2647): hit
/// testing grows an IFC root's extent by this, so the walk reaches the root
/// for a point outside its box.
pub fn inline_box_reach<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
) -> Option<[f32; 4]> {
    let mut any = !inline_layout.background_spans.is_empty();
    let (mut above, mut below) = (0.0f64, 0.0f64);
    for &(id, _) in &inline_layout.child_positions {
        let Some(node) = get(id) else { continue };
        if !(node.is_element() && node.display_mode == crate::node::DisplayMode::Inline)
            || is_hidden(node)
        {
            continue;
        }
        let cs = &node.computed_style;
        let [bt, br, bb, bl] = inline_border_widths(cs);
        let (pt, pb) = (
            cs.padding_top.to_px() as f64,
            cs.padding_bottom.to_px() as f64,
        );
        let (pl, pr) = (cs.padding_left.to_px(), cs.padding_right.to_px());
        any |= pt > 0.0 || pb > 0.0 || pl > 0.0 || pr > 0.0 || bt + br + bb + bl > 0.0;
        above = above.max(pt + bt);
        below = below.max(pb + bb);
    }
    if !any {
        return None;
    }
    let mut r: Option<[f64; 4]> = None;
    // The line metrics, which an evicted layout keeps (`text_residency`):
    // hit testing's extent walk asks this of every root it meets.
    for m in &inline_layout.layout.lines_metrics() {
        let baseline = m.baseline as f64;
        let top = (baseline - crate::ifc::line_ascent(m) as f64).min(m.block_min_coord as f64);
        let bottom = (baseline + crate::ifc::line_descent(m) as f64).max(m.block_max_coord as f64);
        let (x0, x1) = line_reach(m);
        let l = [x0, top - above, x1, bottom + below];
        r = Some(r.map_or(l, |r| {
            [
                r[0].min(l[0]),
                r[1].min(l[1]),
                r[2].max(l[2]),
                r[3].max(l[3]),
            ]
        }));
    }
    let r = r?;
    // Nested relative elements compose (`relative_offset_at`): the sum of
    // each direction's offsets bounds them.
    let d = inline_layout.relative_reach();
    Some([r[0] + d[0], r[1] + d[1], r[2] + d[2], r[3] + d[3]].map(|v| v as f32))
}

/// [`inline_element_at`], of the elements `accept` takes: the last in
/// document order whose box holds the point and that `accept` answers
/// `true` for. A pointer event passes over an element that takes none
/// (`pointer-events: none`) to the one around it **whose box holds the
/// point** (Chrome 157, #2647), not to the one around it wherever the point
/// is.
pub fn inline_element_at_where<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    x: f32,
    y: f32,
    accept: impl Fn(&Node) -> bool,
) -> Option<crate::node::RawNodeId> {
    use std::collections::HashSet;
    // An element's box, as it is styled now: its recorded span, or for an
    // element with a padding and neither a background nor a border, one of
    // no colour.
    let span_of = |owner: &Node, start: usize, end: usize| {
        crate::ifc::inline_background_span(owner, start, end).or_else(|| {
            let cs = &owner.computed_style;
            let padded = [
                cs.padding_left,
                cs.padding_right,
                cs.padding_top,
                cs.padding_bottom,
            ]
            .iter()
            .any(|p| p.to_px() > 0.0);
            padded.then(|| crate::node::InlineBackgroundSpan {
                owner: owner.id,
                start,
                end,
                color: peniko::Color::TRANSPARENT,
                padding_left: cs.padding_left.to_px(),
                padding_right: cs.padding_right.to_px(),
                padding_top: cs.padding_top.to_px(),
                padding_bottom: cs.padding_bottom.to_px(),
                border_radius: 0.0,
            })
        })
    };
    let mut spans: Vec<crate::node::InlineBackgroundSpan> = Vec::new();
    let mut recorded: Vec<crate::node::RawNodeId> = inline_layout
        .background_spans
        .iter()
        .map(|s| s.owner)
        .collect();
    recorded.sort_unstable();
    for s in &inline_layout.background_spans {
        if let Some(owner) = get(s.owner).filter(|o| !is_hidden(o))
            && let Some(span) = span_of(owner, s.start, s.end)
        {
            spans.push(span);
        }
    }
    // The elements with no recorded span, from the text they hold: the
    // inline elements above each text node, its bytes joined to theirs.
    // Only those with a box to find. An element's text is one run of the
    // ranges, each of which it is above, so the ones met on the last
    // range's walk (`open`) are the only ones a range can extend; nothing
    // is hashed (#2648: a pointer move off the glyphs of a paragraph of a
    // thousand padded links hashed each link twice).
    let mut open: Vec<(crate::node::RawNodeId, usize)> = Vec::new();
    let mut still_open: Vec<(crate::node::RawNodeId, usize)> = Vec::new();
    for range in inline_layout.text_ranges.iter().filter(|r| !r.is_br) {
        still_open.clear();
        let mut at = get(range.node_id).and_then(|n| n.parent);
        while let Some(node) = at.and_then(&get) {
            if !(node.is_element() && node.display_mode == crate::node::DisplayMode::Inline) {
                if node.is_element()
                    && node.inline_flow_role() == crate::node::InlineFlowRole::Contents
                {
                    at = node.parent;
                    continue;
                }
                break;
            }
            if let Some(&(id, i)) = open.iter().find(|(id, _)| *id == node.id) {
                let e = &mut spans[i];
                e.start = e.start.min(range.flat_start);
                e.end = e.end.max(range.flat_end);
                still_open.push((id, i));
            } else if !is_hidden(node)
                && recorded.binary_search(&node.id).is_err()
                && let Some(span) = span_of(node, range.flat_start, range.flat_end)
            {
                still_open.push((node.id, spans.len()));
                spans.push(span);
            }
            at = node.parent;
        }
        std::mem::swap(&mut open, &mut still_open);
    }
    // The elements around an atomic inline (#2647): one holding only an
    // image has no text to be met by above, and its box is around the
    // image (#2597). Each is its bytes joined to the image's position, or a
    // new span there. Looked up through an index of the spans by owner,
    // built only when the paragraph holds an atomic inline.
    let mut by_owner: Option<Vec<(crate::node::RawNodeId, usize)>> = None;
    for b in inline_layout.layout.inline_boxes() {
        if b.kind != parley::InlineBoxKind::InFlow {
            continue;
        }
        // An edge box (#1426) is its own inline element's: it has text, or
        // has nothing to be found by.
        let Some(atomic) = get(b.id)
            .filter(|n| !(n.is_element() && n.display_mode == crate::node::DisplayMode::Inline))
        else {
            continue;
        };
        let index = by_owner.get_or_insert_with(|| {
            let mut v: Vec<_> = spans
                .iter()
                .enumerate()
                .map(|(i, s)| (s.owner, i))
                .collect();
            v.sort_unstable();
            v
        });
        let mut at = atomic.parent;
        while let Some(node) = at.and_then(&get) {
            if !(node.is_element() && node.display_mode == crate::node::DisplayMode::Inline) {
                if node.is_element()
                    && node.inline_flow_role() == crate::node::InlineFlowRole::Contents
                {
                    at = node.parent;
                    continue;
                }
                break;
            }
            match index.binary_search_by_key(&node.id, |&(id, _)| id) {
                Ok(k) => {
                    let e = &mut spans[index[k].1];
                    e.start = e.start.min(b.index);
                    e.end = e.end.max(b.index);
                }
                Err(k) => {
                    if !is_hidden(node)
                        && recorded.binary_search(&node.id).is_err()
                        && let Some(span) = span_of(node, b.index, b.index)
                    {
                        index.insert(k, (node.id, spans.len()));
                        spans.push(span);
                    }
                }
            }
            at = node.parent;
        }
    }
    if spans.is_empty() {
        return None;
    }

    let (x, y) = (x as f64, y as f64);
    // The lines a fragment holding the point can be on (#2648): a fragment
    // is its line's content area grown by its element's padding and border
    // (`span_fragment_rects`), so only a line whose content area grown by
    // the largest of those reaches `y`. Not when an element is moved off
    // its line's content area, by `vertical-align` or `position: relative`.
    let near = if inline_layout.vertical_align_spans.is_empty()
        && inline_layout.relative_spans.is_empty()
    {
        let (mut above, mut below) = (0.0f64, 0.0f64);
        for span in &spans {
            let [bt, _, bb, _] =
                get(span.owner).map_or([0.0; 4], |o| inline_border_widths(&o.computed_style));
            above = above.max(span.padding_top as f64 + bt);
            below = below.max(span.padding_bottom as f64 + bb);
        }
        let mut near = 0..0;
        for (i, line) in inline_layout.layout.lines().enumerate() {
            let m = line.metrics();
            let baseline = m.baseline as f64;
            let top = baseline - crate::ifc::line_ascent(m) as f64 - above;
            let bottom = baseline + crate::ifc::line_descent(m) as f64 + below;
            if (top..bottom).contains(&y) {
                if near.is_empty() {
                    near = i..i + 1;
                } else {
                    near.end = i + 1;
                }
            }
        }
        if near.is_empty() {
            return None;
        }
        near
    } else {
        0..usize::MAX
    };

    let lines = FragmentLines::of_lines(inline_layout, near.clone());
    // The bytes of those lines: an element whose bytes end before them or
    // start after them has no fragment on them, its edge boxes included
    // (each stands at one of its ends).
    let near_bytes = lines
        .ranges
        .get(near.start)
        .zip(
            lines
                .ranges
                .get(near.end.min(lines.ranges.len()).saturating_sub(1)),
        )
        .map(|(first, last)| first.start..last.end);
    spans.retain(|span| {
        if let Some(b) = &near_bytes
            && (span.end < b.start || span.start > b.end)
        {
            return false;
        }
        let on = lines_of_span(&lines.ranges, span.start, span.end, true);
        on.start < near.end && near.start < on.end
    });
    let held = atomic_boxes_held(&get, &spans, &lines);
    let mut over: HashSet<crate::node::RawNodeId> = HashSet::new();
    for span in &spans {
        let boxes = held.get(&span.owner).map_or(&[][..], Vec::as_slice);
        let on = lines_of_span(&lines.ranges, span.start, span.end, true);
        let on = on.start.max(near.start)..on.end.min(near.end);
        let mut holds = false;
        span_fragment_rects(
            &get,
            inline_layout,
            &lines,
            boxes,
            get(span.owner),
            span,
            on,
            |r, _, _| holds |= (r.x0..r.x1).contains(&x) && (r.y0..r.y1).contains(&y),
        );
        if holds {
            over.insert(span.owner);
        }
    }
    // The last in document order: the elements are met in it, each before
    // what it holds.
    inline_layout
        .child_positions
        .iter()
        .rev()
        .map(|&(id, _)| id)
        .find(|id| over.contains(id) && get(*id).is_some_and(&accept))
}

/// Paint the wavy underlines recorded as [`InlineDecorationSpan`]s.
///
/// Parley's decoration styles are a straight line of a given brush, offset and
/// size — there is no wavy variant — so `text-decoration-style: wavy` is carried
/// out of the cascade as a byte range (see
/// `RinchDocument::push_inline_spans`) and drawn here as a zigzag under the
/// run, the same way an inline background is drawn as a rectangle under one.
///
/// The wave is a polyline rather than a curve: at a ~1px amplitude over a ~5px
/// period the difference is below a pixel, and a polyline costs no curve
/// flattening in the software painter, where this runs on every repaint of a
/// document with squiggles in it. Geometry is in the same **scaled** space
/// [`render_text`] draws glyphs in, so the underline tracks the text on a HiDPI
/// display.
///
/// `mask` cuts the wave under hidden text cluster by cluster, as
/// [`render_text`] cuts the straight underline under hidden glyphs (#829).
///
/// `brush` says whose colour the wave takes: each span's own element's, read
/// from the tree as it is now (#679), or one brush for all of them — a
/// `text-shadow` pass draws the wave in the shadow's colour (#981).
///
/// [`InlineDecorationSpan`]: crate::node::InlineDecorationSpan
#[allow(clippy::too_many_arguments)]
fn paint_wavy_decorations(
    painter: &mut dyn Painter,
    parent_x: f64,
    parent_y: f64,
    inline_layout: &crate::node::InlineLayout,
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    brush: WavyBrush<'_>,
) {
    use peniko::kurbo::BezPath;

    let sf = scale as f32;
    let layout = &inline_layout.layout;
    let transform = css_transform * Affine::translate((parent_x, parent_y));

    for span in &inline_layout.decoration_spans {
        let brush = match brush {
            WavyBrush::All(brush) => brush.clone(),
            WavyBrush::Live(tree) => Brush::Solid(
                tree.get(span.owner)
                    .map(|o| crate::ifc::wavy_underline_color(&o.computed_style))
                    .unwrap_or(span.color),
            ),
        };
        for line in layout.lines() {
            let line_range = line.text_range();
            if line_range.end <= span.start
                || line_range.start >= span.end
                || mask.is_some_and(|m| !m.may_show(line_range.clone()))
            {
                continue;
            }
            let start = span.start.max(line_range.start);
            let end = span.end.min(line_range.end);
            let segments = visual_segments(&line, start, end, mask);
            if segments.is_empty() {
                continue;
            }
            let (mid, amp) = wavy_wave(&line, scale);
            let half = (PERIOD * scale) / 2.0;
            // Moved with its text by a relative inline element (#1425).
            let (mdx, mdy) = inline_layout.relative_offset_at(start);
            let mid = mid + (mdy * sf) as f64;

            let mut path = BezPath::new();
            for (x0, x1) in segments {
                let (x0, x1) = (((x0 + mdx) * sf) as f64, ((x1 + mdx) * sf) as f64);
                push_wave(&mut path, x0, x1, mid, amp, half);
            }
            painter.stroke(
                &Stroke::new(THICKNESS * scale),
                transform,
                &brush,
                &path.into(),
            );
        }
    }
}

/// One zigzag from `x0` to `x1` about `mid`, `amp` either side, a half
/// period `half` per stroke.
fn push_wave(path: &mut peniko::kurbo::BezPath, x0: f64, x1: f64, mid: f64, amp: f64, half: f64) {
    path.move_to((x0, mid + amp));
    let mut x = x0;
    let mut up = true;
    while x < x1 {
        x = (x + half).min(x1);
        path.line_to((x, if up { mid - amp } else { mid + amp }));
        up = !up;
    }
}

/// How a text control draws its spelling marks (#2862): the
/// `--rinch-spellcheck-style` custom property, `wavy` unless it says `solid`
/// or `none`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarkLine {
    Wavy,
    Solid,
}

/// Paint a spelling mark under bytes `start..end` of `layout` (a text
/// control's [`crate::form_control::field_text_layout`], whose geometry is
/// already device px), its origin at `(x, y)`: the wave
/// [`paint_wavy_decorations`] draws for `text-decoration-style: wavy`, at the
/// same place under each line, or a straight line of its thickness.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_layout_mark(
    painter: &mut dyn Painter,
    layout: &parley::layout::Layout<Brush>,
    x: f64,
    y: f64,
    transform: Affine,
    start: usize,
    end: usize,
    brush: &Brush,
    scale: f64,
    line_kind: MarkLine,
) {
    use peniko::kurbo::BezPath;
    let transform = transform * Affine::translate((x, y));
    for line in layout.lines() {
        let line_range = line.text_range();
        if line_range.end <= start || line_range.start >= end {
            continue;
        }
        let segments = visual_segments(
            &line,
            start.max(line_range.start),
            end.min(line_range.end),
            None,
        );
        if segments.is_empty() {
            continue;
        }
        // The layout is device px already: its metrics take no scale, the
        // wave's size does.
        let (mid, amp) = wavy_wave_in(&line, 1.0, scale);
        let mut path = BezPath::new();
        for (x0, x1) in segments {
            let (x0, x1) = (x0 as f64, x1 as f64);
            match line_kind {
                MarkLine::Wavy => push_wave(&mut path, x0, x1, mid, amp, (PERIOD * scale) / 2.0),
                MarkLine::Solid => {
                    path.move_to((x0, mid));
                    path.line_to((x1, mid));
                }
            }
        }
        painter.stroke(
            &Stroke::new(THICKNESS * scale),
            transform,
            brush,
            &path.into(),
        );
    }
}

// A wavy underline's geometry, in CSS px scaled with everything else.
const PERIOD: f64 = 5.0;
const AMPLITUDE: f64 = 1.0;
const THICKNESS: f64 = 1.0;

/// Where [`paint_wavy_decorations`] draws a line's wave: its centre line and
/// its amplitude, in device px relative to the content origin. The stroke
/// reaches `amp` and half a [`THICKNESS`] either side of the centre.
fn wavy_wave(line: &parley::layout::Line<'_, Brush>, scale: f64) -> (f64, f64) {
    wavy_wave_in(line, scale, scale)
}

/// [`wavy_wave`] for a layout whose metrics are scaled by `metric_scale`
/// and a wave sized by `scale` (a text control's layout is shaped at the
/// device size, so its metrics take 1).
fn wavy_wave_in(
    line: &parley::layout::Line<'_, Brush>,
    metric_scale: f64,
    scale: f64,
) -> (f64, f64) {
    let sf = metric_scale as f32;
    let metrics = line.metrics();
    let baseline = (metrics.baseline * sf) as f64;
    // Parley's `underline_offset` is measured **up** from the baseline (the
    // sign `render_text` subtracts with), and is per-run, so take it from the
    // line's first run and fall back to a fraction of the descent for a line
    // that somehow has none.
    let offset = line
        .runs()
        .next()
        .map(|r| r.font_metrics().underline_offset)
        .unwrap_or(-crate::ifc::line_descent(metrics) * 0.4);
    // Sit the *top* of the wave where a straight underline would be, so a
    // squiggle never rides up into the glyphs.
    let mid = baseline - (offset * sf) as f64 + AMPLITUDE * scale;
    (mid, AMPLITUDE * scale)
}

thread_local! {
    /// (span, line) pairs the inline-ink walks looked at
    /// ([`inline_background_rects`], [`inline_ink_past_lines`]), folded into
    /// a tree's `inline_span_line_visits` counter by [`take_span_line_visits`].
    static SPAN_LINE_VISITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The (span, line) pairs the inline-ink walks looked at on this thread since
/// the last call, which it resets.
pub(crate) fn take_span_line_visits() -> u64 {
    SPAN_LINE_VISITS.with(|v| v.replace(0))
}

fn note_span_line_visits(n: usize) {
    if n > 0 {
        SPAN_LINE_VISITS.with(|v| v.set(v.get() + n as u64));
    }
}

/// The indices of the lines (whose text ranges are `ranges`, in order) that a
/// span over bytes `start..end` is on: those whose range overlaps it, and
/// with `edges`, also those that merely touch it at either end — where its
/// edge boxes, which take no byte, can sit (#1426). A binary search, so a
/// span costs the lines it is on and not every line of the paragraph (#1837
/// review: one text edit in a paragraph of 500 pills took 500 ms).
fn lines_of_span(
    ranges: &[std::ops::Range<usize>],
    start: usize,
    end: usize,
    edges: bool,
) -> std::ops::Range<usize> {
    let first = if edges {
        ranges.partition_point(|r| r.end < start)
    } else {
        ranges.partition_point(|r| r.end <= start)
    };
    let past = first
        + ranges[first..].partition_point(|r| if edges { r.start <= end } else { r.start < end });
    first..past
}

/// A line's horizontal reach, in CSS px from the content origin: its line box
/// (`inline_min_coord..inline_max_coord`) and its content where that is
/// placed (from `offset`, `advance` wide). The two differ for a line wider
/// than its box — the alignment width a paragraph that does not wrap is
/// given is the box's (#1237, review of #1868), and an unbreakable word
/// overflows a wrapping one — and for a right-to-left line offset left by
/// its trailing white space.
pub(super) fn line_reach(m: &parley::layout::LineMetrics) -> (f64, f64) {
    let start = (m.inline_min_coord + m.offset) as f64;
    (
        (m.inline_min_coord as f64).min(start),
        (m.inline_max_coord as f64).max(start + m.advance as f64),
    )
}

/// What an IFC root draws past its line boxes, in device px relative to its
/// content origin, or `None` when it draws nothing there: the lines holding
/// text `vertical-align` moved (#724), as far as their content reaches (a
/// `nowrap` line can overflow its box, #1237; the moved text is inside its
/// line, which grows to hold it, #1357), text moved off its line by a
/// relative inline element's offset (#1425), the inline elements'
/// backgrounds and borders ([`inline_background_rects`], which reach past
/// the line by their padding and border and move with their text), and wavy
/// underlines ([`paint_wavy_decorations`]), and the glyphs of unshifted
/// lines where they reach past the lines' room
/// ([`crate::node::InlineLayout::glyph_overflow_of`]: a `nowrap` line past
/// its box, #1632, and ascenders and descenders past a line box shorter than
/// the font's content area, #1724).
///
/// The clip proof (`layer_bounds`, #1762, #1817) unions this with the line
/// boxes, and the damage ink of the root (`paint::ink_outsets_in`, #1815)
/// grows its box by it, so both measure the geometry paint draws with. Like
/// the line boxes, a moved line is its whole line box moved by the offset,
/// and glyphs are measured by their fonts' ascent and descent, not their
/// outlines. `get` looks a node up.
pub(crate) fn inline_ink_past_lines<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node> + Copy,
    inline_layout: &crate::node::InlineLayout,
    scale: f64,
    outlines: bool,
) -> Option<Rect> {
    // The outlines round inline fragments (#2973), each fragment grown by
    // its owner's offset and width: looked for only once an inline element
    // has had an outline (`outlines`, `PaintFeatures::inline_outlines`).
    let outline_ink: Option<Rect> = outlines
        .then(|| {
            let mut ink: Option<Rect> = None;
            for (owner, rects) in
                inline_outline_fragments(get, inline_layout, scale, None, |_| true)
            {
                let Some(cs) = get(owner).map(|n| &n.computed_style) else {
                    continue;
                };
                let reach = ((cs.outline_offset + cs.outline_width) as f64 * scale).max(0.0);
                for r in rects {
                    let r = r.inflate(reach, reach);
                    ink = Some(ink.map_or(r, |i| i.union(r)));
                }
            }
            ink
        })
        .flatten();
    if !inline_layout.shifts_glyphs()
        && inline_layout.background_spans.is_empty()
        && inline_layout.decoration_spans.is_empty()
        && inline_layout.glyph_overflow.is_none()
    {
        return outline_ink;
    }
    let layout = &inline_layout.layout;
    let mut ink: Option<Rect> = outline_ink;
    let mut add = |r: Rect| ink = Some(ink.map_or(r, |i| i.union(r)));
    if let Some([x0, y0, x1, y1]) = inline_layout.glyph_overflow {
        let (mut x0, mut x1) = (x0 as f64, x1 as f64);
        if inline_layout.ellipsis.is_some() {
            // What a `text-overflow: ellipsis` cut hides is not drawn
            // ([`crate::node::InlineLayout::painted_width`]).
            let w = inline_layout.max_width as f64;
            (x0, x1) = (x0.max(0.0), x1.min(w));
        }
        add(Rect::new(
            x0 * scale,
            y0 as f64 * scale,
            x1 * scale,
            y1 as f64 * scale,
        ));
    }
    let ranges: Vec<std::ops::Range<usize>> =
        if !inline_layout.shifts_glyphs() && inline_layout.decoration_spans.is_empty() {
            Vec::new()
        } else {
            layout.lines().map(|l| l.text_range()).collect()
        };

    // A line holding text `vertical-align` moved (#724): the text is inside
    // it, which grows to hold it (#1357), but a `nowrap` line can overflow
    // its box (#1237), so the line counts as far as its content reaches.
    for span in &inline_layout.vertical_align_spans {
        let on = lines_of_span(&ranges, span.start, span.end, false);
        note_span_line_visits(on.len());
        for line in on.filter_map(|i| layout.get(i)) {
            let m = line.metrics();
            let top = m.block_min_coord.min(m.content_block_min_coord) as f64;
            let bottom = m.block_max_coord.max(m.content_block_max_coord) as f64;
            let (x0, x1) = line_reach(m);
            add(Rect::new(
                x0 * scale,
                top * scale,
                x1 * scale,
                bottom * scale,
            ));
        }
    }

    // A relative inline element's text (#1425): each of its lines' boxes
    // moved by its offset. Nested spans compose,
    // so the offset is the one its first byte is drawn at.
    for span in &inline_layout.relative_spans {
        if span.end <= span.start {
            continue;
        }
        let (dx, dy) = inline_layout.relative_offset_at(span.start);
        let (dx, dy) = (dx as f64, dy as f64);
        let on = lines_of_span(&ranges, span.start, span.end, false);
        note_span_line_visits(on.len());
        for line in on.filter_map(|i| layout.get(i)) {
            let m = line.metrics();
            let top = m.block_min_coord.min(m.content_block_min_coord) as f64;
            let bottom = m.block_max_coord.max(m.content_block_max_coord) as f64;
            let (x0, x1) = line_reach(m);
            add(Rect::new(
                (x0 + dx) * scale,
                (top + dy) * scale,
                (x1 + dx) * scale,
                (bottom + dy) * scale,
            ));
        }
    }

    if !inline_layout.background_spans.is_empty() {
        inline_background_rects(get, inline_layout, scale, None, |frag| add(frag.rect));
    }

    for span in &inline_layout.decoration_spans {
        let on = lines_of_span(&ranges, span.start, span.end, false);
        note_span_line_visits(on.len());
        for line in on.filter_map(|i| layout.get(i)) {
            // The wave runs under the span's clusters, which are on the
            // line: its extent is the line's, plus the stroke's half width.
            let m = line.metrics();
            let (x0, x1) = line_reach(m);
            let (mid, amp) = wavy_wave(&line, scale);
            // Where `paint_wavy_decorations` moves it (#1425).
            let (mdx, mdy) =
                inline_layout.relative_offset_at(span.start.max(line.text_range().start));
            let (mdx, mid) = (mdx as f64 * scale, mid + mdy as f64 * scale);
            let reach = amp + THICKNESS * scale / 2.0;
            let half = THICKNESS * scale / 2.0;
            add(Rect::new(
                x0 * scale - half + mdx,
                mid - reach,
                x1 * scale + half + mdx,
                mid + reach,
            ));
        }
    }
    ink
}

/// The colour [`paint_wavy_decorations`] draws in.
#[derive(Clone, Copy)]
enum WavyBrush<'a> {
    /// Each span in its own element's current colour.
    Live(&'a NodeTree),
    /// Every span in this brush.
    All(&'a Brush),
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

/// One `text-shadow` list an IFC's text casts, and the mask that keeps its
/// passes to the text that casts it (#1048).
///
/// `text-shadow` is inherited, so a run casts its own element's list — the
/// IFC root's unless an inline element on the way down declared another
/// (`none` included). Like `visibility` ([`TextMask`]), that is per element
/// and not per Parley run: text that differs only in its shadow shares one
/// glyph run, so the mask is made glyph by glyph. A group's mask also hides
/// what the visibility mask hides.
pub(super) struct ShadowGroup<'a> {
    pub(super) shadows: &'a [TextShadowValue],
    pub(super) mask: TextMask,
}

impl<'a> ShadowGroup<'a> {
    /// The non-empty lists `inline_layout`'s text casts, in the order their
    /// text first appears; `None` when every run casts `root_shadows` — the
    /// fast path, drawn exactly as before per-run shadows were consulted.
    /// Bytes no range covers cast the root's list. The "…" of a
    /// `text-overflow: ellipsis` cut is drawn apart and casts the root's
    /// list too (#1065, #1100).
    pub(super) fn for_ifc(
        tree: &'a NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root_shadows: &'a [TextShadowValue],
        root_hidden: bool,
        scope: InlineScope<'_>,
    ) -> Option<Vec<Self>> {
        // Asked of every IFC on every paint: answer the common case without
        // allocating, and without walking the runs at all while no inline
        // element has ever cast a list of its own.
        if !tree.paint_features.inline_text_shadows
            || inline_layout
                .text_ranges
                .iter()
                .filter(|r| !r.is_br)
                .all(|r| {
                    range_element(tree, r)
                        .is_none_or(|e| e.computed_style.text_shadow.as_slice() == root_shadows)
                })
        {
            return None;
        }
        let ranges: Vec<(usize, usize, bool, &'a [TextShadowValue])> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let el = range_element(tree, r);
                (
                    r.flat_start,
                    r.flat_end,
                    el.map(is_hidden).unwrap_or(root_hidden) || !scope.shows(tree, r.node_id),
                    el.map_or(root_shadows, |e| e.computed_style.text_shadow.as_slice()),
                )
            })
            .collect();
        let mut lists: Vec<&'a [TextShadowValue]> = Vec::new();
        for list in ranges
            .iter()
            .map(|&(_, _, _, s)| s)
            .chain(std::iter::once(root_shadows))
        {
            if !list.is_empty() && !lists.contains(&list) {
                lists.push(list);
            }
        }
        Some(
            lists
                .into_iter()
                .map(|list| {
                    let mut mask_ranges: Vec<(usize, usize, bool)> = ranges
                        .iter()
                        .map(|&(s, e, hidden, shadows)| (s, e, hidden || shadows != list))
                        .collect();
                    mask_ranges.sort_by_key(|&(s, _, _)| s);
                    let default_hidden = root_hidden || root_shadows != list;
                    // Uncovered bytes shown: no narrower span to promise.
                    let shown_span = default_hidden.then(|| {
                        mask_ranges
                            .iter()
                            .filter(|&&(_, _, hidden)| !hidden)
                            .fold((usize::MAX, 0), |(s, e), &(rs, re, _)| {
                                (s.min(rs), e.max(re))
                            })
                    });
                    let mut mask = TextMask {
                        ranges: mask_ranges,
                        default_hidden,
                        shown_span,
                        limits: Vec::new(),
                    };
                    mask.cut(inline_layout);
                    Self {
                        shadows: list,
                        mask,
                    }
                })
                .collect(),
        )
    }
}

/// One text fragment — one text node's stretch of one line — with the
/// `text-shadow` list it casts and a mask that shows only its own text
/// (#1060).
///
/// Chrome paints an inline formatting context fragment by fragment, each
/// one's shadows and then its text, so a later fragment's shadow reaching back
/// is drawn over earlier text: a span's, and one line's over the line above
/// (Chrome 155, measured). Within one fragment every shadow is under the text.
/// Chrome also splits a fragment at a bidi boundary and orders a line's
/// fragments visually; these fragments do neither (#1675).
/// The one-pass order — every shadow, then all of the text — is kept unless a
/// later fragment's shadow can change a pixel of an earlier fragment's ink
/// (text or decorations), or (with shadows of more than one colour) of its
/// shadows, by more than [`super::text_shadow::ORDER_TOLERANCE_LEVELS`]. That
/// is about order only: the one-pass path blurs a list's fragments as one
/// mask, so where adjacent blurs overlap it differs from the per-fragment
/// composite by up to about 10 levels either way (as on main);
/// only then are the fragments drawn one by one, which costs a shadow pass
/// and a text pass per fragment (a glyph run two fragments share is drawn in
/// two calls, and a blurred shadow is a mask per fragment, as wide as the
/// fragment).
pub(super) struct TextFragment<'a> {
    pub(super) shadows: &'a [TextShadowValue],
    pub(super) mask: TextMask,
}

/// How many fragment pairs [`TextFragment::in_paint_order`] compares before
/// it stops looking and draws fragment by fragment, which is always right.
const FRAGMENT_PAIR_BUDGET: usize = 65_536;

/// A text range as [`TextFragment::in_paint_order`] reads it.
struct FragmentRange<'a> {
    start: usize,
    end: usize,
    hidden: bool,
    shadows: &'a [TextShadowValue],
    colour: AlphaColor<Srgb>,
}

/// One shown fragment: its bytes, its list, its text colour and the box of
/// its ink-bearing clusters.
struct Piece<'a> {
    start: usize,
    end: usize,
    shadows: &'a [TextShadowValue],
    colour: AlphaColor<Srgb>,
    /// Whether an underline, line-through or wavy underline is drawn across
    /// it: ink in a colour of its own, so a shadow over it is compared with
    /// every colour.
    decorated: bool,
    text: Option<Rect>,
}

/// [`super::text_shadow::visible_reach`] by `(blur, alpha)`, for one
/// [`TextFragment::in_paint_order`]: a page holds few distinct shadows and
/// colours, and the reach is a root search.
#[derive(Default)]
struct ReachMemo(std::cell::RefCell<Vec<(u64, u32, f64)>>);

impl ReachMemo {
    fn get(&self, blur: f64, alpha: f32) -> f64 {
        let key = (blur.to_bits(), alpha.to_bits());
        let mut memo = self.0.borrow_mut();
        if let Some(&(_, _, r)) = memo.iter().find(|m| (m.0, m.1) == key) {
            return r;
        }
        let r = super::text_shadow::visible_reach(blur, alpha);
        if memo.len() < 64 {
            memo.push((key.0, key.1, r));
        }
        r
    }
}

/// The colour a `text-shadow` is drawn in ([`render_text_shadows`]'s).
fn shadow_colour(s: &TextShadowValue) -> AlphaColor<Srgb> {
    s.color
        .unwrap_or_else(|| AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 255))
}

/// The box within which shadow `s` of text boxed by `text` can change a
/// pixel of something in colour `over` (any colour when `None`) by more than
/// [`super::text_shadow::ORDER_TOLERANCE_LEVELS`]:
/// moved by its offset, grown by its visible reach. `None` when it can change
/// no pixel of that colour by more than that at all — the shadow painted over a pixel of colour
/// `over` or under it differs by at most its alpha times the colours'
/// largest channel difference.
fn shadow_rect(
    reaches: &ReachMemo,
    s: &TextShadowValue,
    text: Rect,
    over: Option<AlphaColor<Srgb>>,
) -> Option<Rect> {
    let c = shadow_colour(s);
    let diff = over.map_or(1.0, |o| {
        (0..3)
            .map(|k| (c.components[k] - o.components[k]).abs())
            .fold(0.0_f32, f32::max)
    });
    let alpha = c.components[3] * diff;
    if alpha as f64 * 255.0 <= super::text_shadow::ORDER_TOLERANCE_LEVELS {
        return None;
    }
    let reach = reaches.get(s.blur_radius.max(0.0) as f64, alpha);
    Some((text + Vec2::new(s.offset_x as f64, s.offset_y as f64)).inflate(reach, reach))
}

impl<'a> TextFragment<'a> {
    /// `inline_layout`'s shown text fragments in paint order — lines in order,
    /// each line's fragments in text order — or `None` when the one-pass order
    /// paints the same pixels: no shadow at all, a single fragment, or no
    /// fragment's shadow overlapping an earlier fragment's ink.
    ///
    /// The overlap is decided on boxes: a fragment's text is the advance
    /// extent of its ink-bearing clusters (a space only under a decoration)
    /// by its line's content box, which holds any glyph `vertical-align`
    /// moved (#1357); its shadow is that box moved by each offset and grown by the
    /// reach at which the blur can still change a pixel of the colour under it
    /// by more than the order tolerance ([`shadow_rect`]). Ink past a glyph's advance or below the
    /// descent (an italic overhang) is not in the box, so a
    /// shadow touching only that keeps the one-pass order.
    pub(super) fn in_paint_order(
        tree: &'a NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root_shadows: &'a [TextShadowValue],
        root_hidden: bool,
        root_colour: AlphaColor<Srgb>,
        scope: InlineScope<'_>,
    ) -> Option<Vec<Self>> {
        // Asked of every IFC on every paint: answer the common cases without
        // allocating — no shadow anywhere, or one line holding one text node.
        if root_shadows.is_empty() && !tree.paint_features.inline_text_shadows {
            return None;
        }
        let layout = &inline_layout.layout;
        if layout.len() <= 1
            && inline_layout
                .text_ranges
                .iter()
                .filter(|r| !r.is_br)
                .count()
                <= 1
        {
            return None;
        }
        if root_shadows.is_empty()
            && inline_layout
                .text_ranges
                .iter()
                .filter(|r| !r.is_br)
                .all(|r| {
                    range_element(tree, r).is_none_or(|e| e.computed_style.text_shadow.is_empty())
                })
        {
            return None;
        }
        let mut ranges: Vec<FragmentRange<'a>> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let el = range_element(tree, r);
                FragmentRange {
                    start: r.flat_start,
                    end: r.flat_end,
                    hidden: el.map(is_hidden).unwrap_or(root_hidden)
                        || !scope.shows(tree, r.node_id),
                    shadows: el.map_or(root_shadows, |e| e.computed_style.text_shadow.as_slice()),
                    colour: crate::ifc::text_color(&tree.nodes, r.node_id),
                }
            })
            .collect();
        ranges.sort_by_key(|r| r.start);

        // Each shown fragment: its byte range, its list, its text box.
        let mut pieces: Vec<Piece<'a>> = Vec::new();
        let styles = layout.styles();
        // A space has ink only through a decoration drawn across it.
        let wavy = !inline_layout.decoration_spans.is_empty();
        let mut next = 0;
        for line in layout.lines() {
            let lr = line.text_range();
            let first = pieces.len();
            while next < ranges.len() && ranges[next].end <= lr.start {
                next += 1;
            }
            let mut push = |start: usize, end: usize, r: &FragmentRange<'a>| {
                if start < end && !r.hidden {
                    pieces.push(Piece {
                        start,
                        end,
                        shadows: r.shadows,
                        colour: r.colour,
                        decorated: false,
                        text: None,
                    });
                }
            };
            let root_range = FragmentRange {
                start: 0,
                end: 0,
                hidden: root_hidden,
                shadows: root_shadows,
                colour: root_colour,
            };
            let (mut at, mut i) = (lr.start, next);
            while at < lr.end {
                match ranges.get(i) {
                    Some(r) if r.start < lr.end => {
                        if r.start > at {
                            push(at, r.start, &root_range);
                        }
                        push(r.start.max(at), r.end.min(lr.end), r);
                        at = r.end.max(at);
                        i += 1;
                    }
                    _ => {
                        push(at, lr.end, &root_range);
                        at = lr.end;
                    }
                }
            }
            // One pass over the line's clusters gives every fragment on it
            // the extent of its ink-bearing clusters: a walk per fragment
            // re-walks a glyph run its fragments share, quadratic in spans
            // on one line.
            let line_pieces = &mut pieces[first..];
            if line_pieces.is_empty() {
                continue;
            }
            let m = line.metrics();
            let (top, bottom) = (
                m.content_block_min_coord as f64,
                m.content_block_max_coord as f64,
            );
            for run in line.runs() {
                let Some(mut x) = run
                    .visual_clusters()
                    .next()
                    .and_then(|c| crate::float_wrap::cluster_x(&c))
                else {
                    continue;
                };
                for cluster in run.visual_clusters() {
                    let byte = cluster.text_range().start;
                    let advance = cluster.advance() as f64;
                    let decorated = (cluster.glyphs().next().is_some()
                        && styles
                            .get(usize::from(cluster.style_index()))
                            .is_some_and(|st| {
                                st.underline.is_some() || st.strikethrough.is_some()
                            }))
                        || (wavy
                            && inline_layout
                                .decoration_spans
                                .iter()
                                .any(|d| d.start <= byte && byte < d.end));
                    let inked = !cluster.is_space_or_nbsp() || decorated;
                    let k = line_pieces.partition_point(|p| p.end <= byte);
                    if inked
                        && let Some(p) = line_pieces.get_mut(k)
                        && p.start <= byte
                    {
                        p.decorated |= decorated;
                        // A glyph `vertical-align` moved (#724) is inside
                        // its line's content box, which grows to hold it
                        // (#1357).
                        let r = Rect::new(x as f64, top, x as f64 + advance, bottom);
                        p.text = Some(p.text.map_or(r, |q| q.union(r)));
                    }
                    x += cluster.advance();
                }
            }
        }
        if pieces.len() <= 1 {
            return None;
        }

        let first = pieces
            .iter()
            .flat_map(|p| p.shadows)
            .next()
            .map(shadow_colour);
        let one_colour = pieces
            .iter()
            .flat_map(|p| p.shadows)
            .all(|s| Some(shadow_colour(s)) == first);
        let overlaps =
            |a: Rect, b: Rect| a.x0.max(b.x0) < a.x1.min(b.x1) && a.y0.max(b.y0) < a.y1.min(b.y1);
        let reaches = ReachMemo::default();
        // The most a fragment's shadows can reach: each one's box at the
        // reach where it can change a pixel of any colour.
        let shadow_max = |p: &Piece<'_>| {
            let text = p.text?;
            p.shadows
                .iter()
                .filter_map(|s| shadow_rect(&reaches, s, text, None))
                .reduce(|a, b| a.union(b))
        };
        let inks: Vec<(Option<Rect>, Option<Rect>)> =
            pieces.iter().map(|p| (p.text, shadow_max(p))).collect();
        // An earlier fragment can be hit only if its ink reaches below the
        // shadow's top: scanning back, stop where no earlier ink does.
        let mut reach_below = Vec::with_capacity(inks.len());
        let mut lowest = f64::NEG_INFINITY;
        for &(text, shadow) in &inks {
            for r in text.into_iter().chain(shadow.filter(|_| !one_colour)) {
                lowest = lowest.max(r.y1);
            }
            reach_below.push(lowest);
        }
        // Whether drawing `later`'s shadows over `earlier` changes a pixel:
        // over its text, the shadow painted over a glyph or under it differs
        // by at most the shadow's coverage times its alpha times the two
        // colours' difference; over its shadows, by the same against that
        // shadow's colour.
        let reaches_back = |later: &Piece<'_>, earlier: &Piece<'_>| {
            let (Some(text), Some(earlier_text)) = (later.text, earlier.text) else {
                return false;
            };
            later.shadows.iter().any(|s| {
                shadow_rect(
                    &reaches,
                    s,
                    text,
                    (!earlier.decorated).then_some(earlier.colour),
                )
                .is_some_and(|r| overlaps(r, earlier_text))
                    || (!one_colour
                        && earlier.shadows.iter().any(|e| {
                            shadow_rect(&reaches, s, text, Some(shadow_colour(e))).is_some_and(
                                |r| {
                                    shadow_rect(&reaches, e, earlier_text, None)
                                        .is_some_and(|er| overlaps(r, er))
                                },
                            )
                        }))
            })
        };
        let mut compared = 0usize;
        let changes_pixels = 'search: {
            for (j, &(_, shadow)) in inks.iter().enumerate() {
                let Some(shadow) = shadow else { continue };
                for i in (0..j).rev() {
                    if reach_below[i] <= shadow.y0 {
                        break;
                    }
                    let (text, earlier_shadow) = inks[i];
                    if !(text.is_some_and(|t| overlaps(shadow, t))
                        || (!one_colour && earlier_shadow.is_some_and(|s| overlaps(shadow, s))))
                    {
                        continue;
                    }
                    compared += 1;
                    if compared > FRAGMENT_PAIR_BUDGET || reaches_back(&pieces[j], &pieces[i]) {
                        break 'search true;
                    }
                }
            }
            false
        };
        changes_pixels.then(|| {
            pieces
                .into_iter()
                .map(|p| {
                    let mut mask = TextMask {
                        ranges: vec![(p.start, p.end, false)],
                        default_hidden: true,
                        shown_span: Some((p.start, p.end)),
                        limits: Vec::new(),
                    };
                    mask.cut(inline_layout);
                    Self {
                        shadows: p.shadows,
                        mask,
                    }
                })
                .collect()
        })
    }
}

/// Whether `node` is an inline element painted in its **own** entry of a
/// stacking sequence rather than with its IFC root's in-flow content (#2819):
/// a flowed (boxless) `display: inline` element with `position: relative`,
/// or a static one that is a stacking context (#2869: a `filter`, an
/// `opacity`, a mask, `ifc::is_static_inline_layer`), which its
/// entry draws as one group, its filter applied to all its fragments at once.
///
/// CSS 2.1 Appendix E paints a positioned inline element at step 8 (or at its
/// `z-index`), in tree order with the other positioned boxes, its background,
/// border, text and decorations with it. Such an element is already an entry
/// of the sequence ([`crate::stacking::paints_at_stacking_root`]); paint draws
/// its runs there (`InlineScope::Span`) and the root skips them
/// (`InlineScope::Root`). Its byte range is the `InlineRelativeSpan` the IFC
/// walk records for it, moving or resting, which a change of `position`
/// rebuilds (`same_relative_offset_inputs`).
///
/// Not a `sticky` inline, which the walk records no range for: it is still
/// drawn with the root's runs (a known difference, #2819). A static
/// stacking-context span's range is recorded with the relative ones, at a
/// zero offset (`InlineLayout::relative_spans_resting`); a change of whether
/// it is one rebuilds the lines (`same_relative_offset_inputs`), and so does
/// an `opacity` tick that makes it one (`settle_ticked_text`).
pub fn paints_in_own_entry(node: &Node) -> bool {
    node.is_flowed_inline_element()
        && (node.box_position() == crate::computed_style::PositionValue::Relative
            || crate::ifc::is_static_inline_layer(&node.computed_style))
}

/// What layered span `span` draws (#2869), in device px relative to its IFC
/// root's content origin, or `None` when it is none of the IFC's: the boxes
/// of the lines its bytes are on, as wide as each line reaches, moved by the
/// relative offset it is drawn at, with what the root draws past its lines
/// ([`inline_ink_past_lines`]: backgrounds' padding and borders, overflowing
/// glyphs) and a margin of `margin` CSS px all round for what is measured by
/// neither (a glyph's outline past its font's ascent, a text shadow).
///
/// What a filter on the span is drawn through: its offscreen raster covers
/// this, grown by the filter's reach.
pub(crate) fn layered_span_extent<'a>(
    get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
    inline_layout: &crate::node::InlineLayout,
    span: RawNodeId,
    margin: f64,
    scale: f64,
    outlines: bool,
) -> Option<Rect> {
    let s = inline_layout
        .relative_spans
        .iter()
        .chain(&inline_layout.relative_spans_resting)
        .find(|s| s.owner == span)?;
    let layout = &inline_layout.layout;
    let ranges: Vec<std::ops::Range<usize>> = FragmentLines::of_lines(inline_layout, 0..0).ranges;
    let (dx, dy) = inline_layout.relative_offset_at(s.start);
    let (dx, dy) = (dx as f64, dy as f64);
    let mut ink: Option<Rect> = None;
    for line in lines_of_span(&ranges, s.start, s.end, true).filter_map(|i| layout.get(i)) {
        let m = line.metrics();
        let top = m.block_min_coord.min(m.content_block_min_coord) as f64;
        let bottom = m.block_max_coord.max(m.content_block_max_coord) as f64;
        let (x0, x1) = line_reach(m);
        let r = Rect::new(
            (x0 + dx) * scale,
            (top + dy) * scale,
            (x1 + dx) * scale,
            (bottom + dy) * scale,
        );
        ink = Some(ink.map_or(r, |i| i.union(r)));
    }
    let ink = ink?;
    let ink = match inline_ink_past_lines(get, inline_layout, scale, outlines) {
        Some(past) => ink.union(past),
        None => ink,
    };
    let m = margin * scale;
    Some(ink.inflate(m, m))
}

/// The inline elements of one IFC that [`paints_in_own_entry`] (#2819), each
/// with its byte range, sorted by node id.
pub(crate) struct LayeredSpans {
    spans: Vec<(RawNodeId, usize, usize)>,
}

impl LayeredSpans {
    /// `None` — the common case, one emptiness check — when the IFC holds no
    /// relative inline element.
    pub(crate) fn of(tree: &NodeTree, inline_layout: &crate::node::InlineLayout) -> Option<Self> {
        if inline_layout.relative_spans.is_empty()
            && inline_layout.relative_spans_resting.is_empty()
        {
            return None;
        }
        let mut spans: Vec<(RawNodeId, usize, usize)> = inline_layout
            .relative_spans
            .iter()
            .chain(&inline_layout.relative_spans_resting)
            .filter(|s| {
                tree.get_live(s.owner).is_some_and(|n| {
                    paints_in_own_entry(n) && super::layered_entry_is_painted(tree, n)
                })
            })
            .map(|s| (s.owner, s.start, s.end))
            .collect();
        spans.sort_unstable();
        spans.dedup_by_key(|s| s.0);
        (!spans.is_empty()).then_some(Self { spans })
    }

    /// The byte range of layered span `id`, when it is one.
    pub(crate) fn range(&self, id: RawNodeId) -> Option<(usize, usize)> {
        self.spans
            .binary_search_by_key(&id, |s| s.0)
            .ok()
            .map(|i| (self.spans[i].1, self.spans[i].2))
    }

    pub(crate) fn contains(&self, id: RawNodeId) -> bool {
        self.range(id).is_some()
    }

    /// The innermost layered span that is `id` or holds it in IFC `root`'s
    /// content: walked up the DOM while the nodes are `root`'s content (text,
    /// inline elements, the atomic inlines it places).
    pub(crate) fn owner_of(
        &self,
        tree: &NodeTree,
        root: RawNodeId,
        id: RawNodeId,
    ) -> Option<RawNodeId> {
        let mut cur = Some(id);
        while let Some(c) = cur {
            let node = tree.get_live(c)?;
            if node.ifc_root != Some(root) {
                return None;
            }
            if self.contains(c) {
                return Some(c);
            }
            cur = node.parent;
        }
        None
    }
}

/// Which of an IFC's content one paint of it draws (#2819).
#[derive(Clone, Copy)]
pub(crate) enum InlineScope<'a> {
    /// All of it: no inline element of it paints in an entry of its own.
    All,
    /// The root's own paint: everything but the content of its layered spans.
    Root(&'a LayeredSpans, RawNodeId),
    /// One layered span's entry: its content, less that of the layered spans
    /// inside it (each paints its own). The last field is the span's byte
    /// range, outside which nothing is drawn — so a paragraph of many such
    /// spans is not walked whole by each.
    Span(&'a LayeredSpans, RawNodeId, RawNodeId, (usize, usize)),
}

impl InlineScope<'_> {
    /// Whether this paint draws node `id` of the IFC (a text node, an inline
    /// element's background, an atomic inline).
    pub(crate) fn shows(&self, tree: &NodeTree, id: RawNodeId) -> bool {
        match *self {
            Self::All => true,
            Self::Root(spans, root) => spans.owner_of(tree, root, id).is_none(),
            Self::Span(spans, root, span, _) => spans.owner_of(tree, root, id) == Some(span),
        }
    }

    /// Whether this paint draws what belongs to the root itself: bytes no
    /// text range covers, the ellipsis, the highlights.
    pub(crate) fn shows_root(&self) -> bool {
        !matches!(self, Self::Span(..))
    }

    /// The bytes outside which this paint draws nothing (a span's range).
    pub(crate) fn window(&self) -> Option<(usize, usize)> {
        match *self {
            Self::Span(.., w) => Some(w),
            _ => None,
        }
    }
}

/// Whether byte range `start..end` touches `window` (both ends inclusive, so
/// an empty range at a window's edge, an empty element's, counts).
fn touches(window: Option<(usize, usize)>, start: usize, end: usize) -> bool {
    window.is_none_or(|(s, e)| start <= e && end >= s)
}

/// Which bytes of an IFC's laid-out text belong to a `visibility: hidden`
/// element (#829).
///
/// A text node has no computed style of its own — it is drawn with its
/// parent element's — so each [`crate::node::IfcTextRange`] takes the
/// visibility of its text node's **DOM parent**. That is per element, not per
/// Parley run: two adjacent elements that differ only in visibility share one
/// style, so Parley shapes them into one glyph run, and the split has to be
/// made glyph by glyph (see [`PaintLine::glyph_bytes`]). Bytes no range covers take
/// the IFC root's visibility. What a `text-overflow: ellipsis` cut hides is
/// hidden too ([`Self::cut`], #1100).
pub(super) struct TextMask {
    /// `(start, end, hidden)` per text range, in layout byte offsets.
    ranges: Vec<(usize, usize, bool)>,
    /// The answer for bytes no range covers.
    default_hidden: bool,
    /// The byte span every shown byte lies in, when that is narrower than the
    /// whole text: a line outside it draws nothing and is not walked
    /// ([`Self::may_show`]). `None` means any line may.
    shown_span: Option<(usize, usize)>,
    /// The lines an ellipsis cut hides everything of past an x
    /// ([`ellipsis_line_limits`]): a walk of their clusters stops there.
    limits: Vec<(usize, f32)>,
}

impl TextMask {
    /// `None` when every byte is shown, which is the fast path: the painter
    /// then does exactly what it did before visibility was consulted.
    pub(super) fn for_ifc(
        tree: &NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root_hidden: bool,
        scope: InlineScope<'_>,
    ) -> Option<Self> {
        // A span's paint reads only the ranges in its window (#2819): the
        // ranges are in text order and do not overlap.
        let all = &inline_layout.text_ranges[..];
        let window = scope.window();
        let in_window = match window {
            Some((s, e)) => {
                let a = all.partition_point(|r| r.flat_end <= s);
                let b = a + all[a..].partition_point(|r| r.flat_start < e);
                &all[a..b]
            }
            None => all,
        };
        let mut ranges: Vec<(usize, usize, bool)> = in_window
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let hidden = range_element(tree, r).map(is_hidden).unwrap_or(root_hidden)
                    || !scope.shows(tree, r.node_id);
                (r.flat_start, r.flat_end, hidden)
            })
            .collect::<Vec<_>>();
        if !root_hidden && inline_layout.ellipsis.is_none() && ranges.iter().all(|&(_, _, h)| !h) {
            return None;
        }
        // Already in text order; the sort is a linear pass that keeps
        // `hidden_at`'s binary search honest if that ever changes.
        ranges.sort_by_key(|&(s, _, _)| s);
        let mut mask = Self {
            ranges,
            default_hidden: root_hidden,
            shown_span: window,
            limits: Vec::new(),
        };
        mask.cut(inline_layout);
        Some(mask)
    }

    /// Show the bytes `start..end` alone (an inline element's text, #2719).
    pub(super) fn only(start: usize, end: usize) -> Self {
        Self {
            ranges: vec![
                (0, start, true),
                (start, end, false),
                (end, usize::MAX, true),
            ],
            default_hidden: true,
            shown_span: Some((start, end)),
            limits: Vec::new(),
        }
    }

    /// Hide, as well, what `inline_layout`'s `text-overflow: ellipsis` cut
    /// hides (#1100): its bytes are split out of the ranges that hold them
    /// and marked hidden, and those no range holds are added hidden. Every
    /// mask an IFC paint draws through takes the cut, so each pass — text,
    /// decorations, shadows, wavy underlines — stops at it.
    pub(super) fn cut(&mut self, inline_layout: &crate::node::InlineLayout) {
        let Some(cut) = inline_layout.ellipsis.as_ref() else {
            return;
        };
        self.limits = ellipsis_line_limits(inline_layout);
        if cut.hidden.is_empty() {
            return;
        }
        let mut out: Vec<(usize, usize, bool)> =
            Vec::with_capacity(self.ranges.len() + 2 * cut.hidden.len());
        // The ranges, split by the cut: both lists are sorted and disjoint.
        let mut c = 0;
        for &(s, e, h) in &self.ranges {
            while c < cut.hidden.len() && cut.hidden[c].end <= s {
                c += 1;
            }
            let mut at = s;
            let mut k = c;
            while at < e && k < cut.hidden.len() && cut.hidden[k].start < e {
                let r = &cut.hidden[k];
                if r.start > at {
                    out.push((at, r.start, h));
                }
                let end = r.end.min(e);
                out.push((r.start.max(at), end, true));
                at = end;
                if r.end <= e {
                    k += 1;
                } else {
                    break;
                }
            }
            if at < e {
                out.push((at, e, h));
            }
        }
        // The cut's bytes no range holds.
        let mut i = 0;
        for r in &cut.hidden {
            let mut at = r.start;
            while i < self.ranges.len() && self.ranges[i].1 <= at {
                i += 1;
            }
            let mut j = i;
            while at < r.end {
                match self.ranges.get(j) {
                    Some(&(s, e, _)) if s < r.end => {
                        if s > at {
                            out.push((at, s, true));
                        }
                        at = at.max(e);
                        j += 1;
                    }
                    _ => {
                        out.push((at, r.end, true));
                        at = r.end;
                    }
                }
            }
        }
        out.retain(|&(s, e, _)| s < e);
        out.sort_by_key(|&(s, _, _)| s);
        self.ranges = out;
    }

    /// Whether anything in the byte range `range` (a line's) may be shown.
    ///
    /// A shadow group's mask shows only its own text (#1048), so each group's
    /// pass skips the lines its text is not on. Without that, a paragraph of
    /// N spans with N distinct lists cost N passes over every line: 298 ms at
    /// N = 400 (review of #1063, before [`PaintText`] collected each line's
    /// items once per paint, #1066).
    pub(super) fn may_show(&self, range: std::ops::Range<usize>) -> bool {
        self.shown_span
            .is_none_or(|(s, e)| range.start < e && range.end > s)
    }

    /// Whether the cluster starting at layout byte `byte` is hidden.
    ///
    /// A binary search: the ranges are pushed in text order by
    /// `walk_inline_children` (`flat_pos` only grows) and never overlap. A
    /// linear scan made a paint of one IFC quadratic in its spans (PR #844
    /// review, F2: 2000 spans, one hidden, 596 -> 1780 ms).
    /// Whether every byte of `range` is shown and lies in one recorded
    /// range: the whole of a glyph run a fragment's mask holds, measured
    /// without a walk of its clusters.
    pub(super) fn shows_all(&self, range: std::ops::Range<usize>) -> bool {
        let i = self.ranges.partition_point(|&(_, e, _)| e <= range.start);
        matches!(self.ranges.get(i), Some(&(s, e, false)) if s <= range.start && range.end <= e)
    }

    pub(super) fn hidden_at(&self, byte: usize) -> bool {
        let i = self.ranges.partition_point(|&(_, e, _)| e <= byte);
        match self.ranges.get(i) {
            Some(&(s, _, h)) if s <= byte => h,
            _ => self.default_hidden,
        }
    }
}

/// `(line index, x)` for each line of `inline_layout` an ellipsis cut hides
/// everything of past `x` in visual order (a cut at the line's right,
/// #1100), sorted by line. By index, not by byte: parley's line and run text
/// ranges wrap past 65,535 bytes (#1862's text).
pub(super) fn ellipsis_line_limits(inline_layout: &crate::node::InlineLayout) -> Vec<(usize, f32)> {
    inline_layout
        .ellipsis
        .as_ref()
        .map_or_else(Vec::new, |cut| {
            cut.marks
                .iter()
                .filter_map(|m| m.hidden_past.map(|x| (m.line, x)))
                .collect()
        })
}

/// The limit of [`ellipsis_line_limits`] for line `line`.
fn limit_for_line(limits: &[(usize, f32)], line: usize) -> Option<f32> {
    limits
        .binary_search_by_key(&line, |&(l, _)| l)
        .ok()
        .map(|i| limits[i].1)
}

/// `run`'s clusters in visual order, up to the first that starts past
/// `limit` — everything from there on is hidden by an ellipsis cut, so a
/// paint does not walk it (review of #1860: walking it made a paint of long
/// cut lines grow with the hidden text).
pub(super) fn shown_clusters<'r>(
    run: &'r parley::layout::Run<'r, Brush>,
    limit: Option<f32>,
) -> impl Iterator<Item = parley::layout::Cluster<'r, Brush>> + 'r {
    let mut x = match limit {
        Some(_) => run
            .visual_clusters()
            .next()
            .and_then(|c| crate::float_wrap::cluster_x(&c))
            .unwrap_or(0.0),
        None => 0.0,
    };
    run.visual_clusters().take_while(move |c| {
        let x0 = x;
        x += c.advance();
        limit.is_none_or(|l| x0 <= l)
    })
}

/// The **visual** x extents, in unscaled layout px, of the clusters of `line`
/// whose text lies in the byte range `start..end` — one `(x0, x1)` per stretch
/// that is contiguous on screen, left to right.
///
/// A byte range is contiguous in *logical* order only. In right-to-left text its
/// first cluster is the rightmost, so reading x0 off the first cluster and x1 off
/// the last gives `x1 <= x0` and no wave at all; in mixed-direction text the
/// range can be split across runs laid out in the other order, so the two ends
/// span too little (review of #836, finding 5). Walking each run's clusters in
/// visual order and merging what touches answers both.
fn visual_segments(
    line: &parley::layout::Line<'_, Brush>,
    start: usize,
    end: usize,
    mask: Option<&TextMask>,
) -> Vec<(f32, f32)> {
    let mut segments: Vec<(f32, f32)> = Vec::new();
    for run in line.runs() {
        let range = run.text_range();
        if range.end <= start || range.start >= end {
            continue;
        }
        // One O(line) offset lookup per run, then accumulate: `visual_offset`
        // per cluster would make a long line quadratic.
        let Some(mut x) = run
            .visual_clusters()
            .next()
            .and_then(|c| crate::float_wrap::cluster_x(&c))
        else {
            continue;
        };
        for cluster in run.visual_clusters() {
            let text = cluster.text_range();
            let advance = cluster.advance();
            // A hidden cluster takes no wave (#829); the stretch breaks there.
            if text.start < end
                && text.end > start
                && !mask.is_some_and(|m| m.hidden_at(text.start))
            {
                match segments.last_mut() {
                    Some(last) if (last.1 - x).abs() < 0.01 => last.1 = x + advance,
                    _ => segments.push((x, x + advance)),
                }
            }
            x += advance;
        }
    }
    segments.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::with_capacity(segments.len());
    for (x0, x1) in segments {
        match merged.last_mut() {
            Some(last) if x0 <= last.1 + 0.01 => last.1 = last.1.max(x1),
            _ => merged.push((x0, x1)),
        }
    }
    merged.retain(|&(x0, x1)| x1 > x0);
    merged
}

/// What a stretch of text is drawn in instead of the brush it was shaped
/// with (#679).
#[derive(Clone, Copy, PartialEq)]
struct Recolour {
    /// The colour its element computes now; `None` keeps the layout's brush.
    color: Option<AlphaColor<Srgb>>,
    /// Whether its underline is in the text's colour (`currentcolor`) and so
    /// takes `color` too, rather than a declared `text-decoration-color`.
    underline: bool,
    /// The same for its line-through.
    strikethrough: bool,
}

impl Recolour {
    const KEEP: Self = Self {
        color: None,
        underline: false,
        strikethrough: false,
    };
}

/// Which of an IFC's laid-out text is no longer the colour it was shaped in,
/// and what colour it is now (#679).
///
/// A Parley layout carries each run's colour as a brush, fixed when the text
/// was shaped. The cascade drops the layout when a colour changes, but a
/// transition or animation frame writes `computed_style` with no cascade, and
/// re-shaping a paragraph for every frame of a fade would be the wrong price
/// for a change that moves no glyph. So paint asks each text range for its
/// colour again ([`crate::ifc::text_color`], the function the build recorded
/// [`crate::node::IfcTextRange::color`] with) and draws the ranges that
/// answer differently in the new one — the #904 rule for a text leaf, per
/// range. Like visibility ([`TextMask`]) that is per element and not per
/// Parley run.
///
/// Bytes no range covers were shaped in the root's own colour and follow
/// that. The "…" of a `text-overflow: ellipsis` cut is drawn apart, in the
/// root's colour as it is now (#1100).
pub(super) struct LiveColours {
    /// `(start, end, recolour)` per text range, in layout byte offsets.
    ranges: Vec<(usize, usize, Recolour)>,
    /// The answer for bytes no range covers.
    default: Recolour,
}

impl LiveColours {
    /// `None` when every range still computes the colour it was shaped in,
    /// which is the fast path: the painter then draws the layout's brushes.
    pub(super) fn for_ifc(
        tree: &NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root: &Node,
    ) -> Option<Self> {
        let root_now = crate::ifc::root_text_color(&root.computed_style);
        let now = |r: &crate::node::IfcTextRange| crate::ifc::text_color(&tree.nodes, r.node_id);
        if root_now == inline_layout.root_color
            && inline_layout
                .text_ranges
                .iter()
                .all(|r| r.is_br || now(r) == r.color)
        {
            return None;
        }
        // The last element a run's decoration colour can come from: the
        // root, or for an anonymous box the container its text belongs to.
        let stop = if root.is_anonymous_block_box {
            root.parent.unwrap_or(root.id)
        } else {
            root.id
        };
        let recolour = |from: RawNodeId, color: AlphaColor<Srgb>| {
            let (underline, strikethrough) = decorations_follow_color(tree, from, stop);
            Recolour {
                color: Some(color),
                underline,
                strikethrough,
            }
        };
        let mut ranges: Vec<(usize, usize, Recolour)> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let color = now(r);
                let recolour = match tree.get(r.node_id).and_then(|t| t.parent) {
                    Some(element) if color != r.color => recolour(element, color),
                    _ => Recolour::KEEP,
                };
                (r.flat_start, r.flat_end, recolour)
            })
            .collect();
        ranges.sort_by_key(|&(s, _, _)| s);
        let default = if root_now == inline_layout.root_color {
            Recolour::KEEP
        } else {
            recolour(root.id, root_now)
        };
        Some(Self { ranges, default })
    }

    /// The recolour of the cluster starting at layout byte `byte`.
    fn at(&self, byte: usize) -> Recolour {
        let i = self.ranges.partition_point(|&(_, e, _)| e <= byte);
        match self.ranges.get(i) {
            Some(&(s, _, r)) if s <= byte => r,
            _ => self.default,
        }
    }
}

/// Whether the underline and the line-through of text in element `from` are
/// drawn in the text's own colour: `(underline, line-through)`.
///
/// The build pushes a decoration brush only for an element that declares a
/// `text-decoration-color` (`inline_style_props`; a wavy element's is its
/// squiggle's and not an underline's), a span inherits the one around it, and
/// Parley falls back to the text brush where none was pushed. So a decoration
/// is `currentcolor` exactly when no element from `from` up to `stop` — the
/// last one whose style the layout was built from — declares one.
fn decorations_follow_color(tree: &NodeTree, from: RawNodeId, stop: RawNodeId) -> (bool, bool) {
    let (mut underline, mut strikethrough) = (true, true);
    let mut cur = Some(from);
    while let Some(node) = cur.and_then(|id| tree.get(id)) {
        let decoration = &node.computed_style.text_decoration;
        if decoration.color.is_some() {
            strikethrough = false;
            if !decoration.is_wavy_underline() {
                underline = false;
            }
        }
        if node.id == stop || !(underline || strikethrough) {
            break;
        }
        cur = node.parent;
    }
    (underline, strikethrough)
}

/// One value per glyph of a glyph run, looked up by the byte its cluster
/// starts at (`bytes`, a slice of [`PaintLine::glyph_bytes`]), or `None` when
/// every glyph answers `keep`: a glyph carries no byte of its own, and a
/// mask, a `vertical-align` span (#724) or a live colour (#679) is by byte.
fn per_glyph<T: Copy + PartialEq>(
    bytes: &[usize],
    at: impl Fn(usize) -> T,
    keep: T,
) -> Option<Vec<T>> {
    let first = bytes.iter().position(|&b| at(b) != keep)?;
    let mut out = vec![keep; first];
    out.extend(bytes[first..].iter().map(|&b| at(b)));
    Some(out)
}

/// Render a Parley text layout using a Painter.
///
/// `scale` scales glyph positions and font sizes from logical to physical pixels
/// so text rasterizes crisply on HiDPI displays. Pass 1.0 for no scaling.
///
/// `mask` drops the glyphs of hidden elements, and their share of the
/// underline and line-through, while every shown glyph keeps the position it
/// was laid out at (#829).
///
/// `color` overrides the brush baked into the layout for the **glyphs**; a
/// decoration keeps its own brush, which is `text-decoration-color` and not
/// `color`. A text leaf passes its parent's **current** computed
/// colour (#904): its cached layout is rebuilt only by a layout compute, so a
/// colour-only change — a hover, a transition frame — is applied here rather
/// than by re-shaping.
///
/// `valign` is the IFC whose relative inline elements (#1425) move this
/// text's glyphs; `None` — the common case, including every render with no
/// `InlineLayout` in scope — moves nothing. A `vertical-align` (#724) is
/// parley's: the glyph runs' baselines carry it (#1357).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_text(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    x: f64,
    y: f64,
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    color: Option<AlphaColor<Srgb>>,
    valign: Option<&crate::node::InlineLayout>,
) {
    let transform = css_transform * Affine::translate((x, y));
    let color_brush = color.map(Brush::Solid);
    draw_text(
        painter,
        text,
        transform,
        scale,
        mask,
        color_brush.as_ref(),
        None,
        valign,
        None,
        TextPass::Main,
    );
}

/// A text layout as a paint walks it: each line's positioned items and their
/// glyphs, collected once per line and shared by every pass that draws the
/// line (#1066).
///
/// Parley's own walk is quadratic in the glyph runs of a parley `Run`:
/// `Line::items` re-walks the run's clusters from its start for every glyph
/// run it yields, and so does `GlyphRun::glyphs`. A paragraph's spans of one
/// font are one `Run` per line, split into glyph runs by style, so a line of
/// many styled spans cost glyphs × glyph runs per walk — and an IFC paint
/// walks it once per pass: every `text-shadow` list a span casts of its own
/// (#1048), every text fragment (#1060), every blurred mask's key and
/// rasterisation. Here each glyph run's glyphs are sliced out of one walk of
/// its run's clusters, split by style index exactly as `GlyphRunIter` splits
/// them.
///
/// What is kept is bounded by what the passes need to share (review of #1700:
/// keeping every line copied a 8000-line `<pre>`'s glyphs, 12 MB, on every
/// paint). A line is kept only when a **masked** pass of a [`Self::share`]d
/// text draws it — a span's own list, a fragment: the passes that are many —
/// and an unmasked pass reuses a kept line or walks the line into one reused
/// buffer. A text drawn by a fixed number of unmasked passes ([`Self::new`])
/// keeps nothing, and pays the walk per pass as before.
pub(super) struct PaintText<'a> {
    layout: &'a parley::layout::Layout<Brush>,
    shared: std::cell::Cell<bool>,
    /// The lines kept, by index.
    kept: std::cell::RefCell<std::collections::HashMap<usize, PaintLine<'a>>>,
    /// The line an unkept walk is collected into, reused line after line.
    scratch: std::cell::RefCell<Option<PaintLine<'a>>>,
    /// One parley run's glyphs, reused by every collection.
    run_glyphs: std::cell::RefCell<Vec<(u16, parley::layout::Glyph)>>,
    glyph_count: std::cell::OnceCell<usize>,
    /// [`ellipsis_line_limits`]: a line's glyphs past its cut are not
    /// collected.
    limits: Vec<(usize, f32)>,
    /// Where `font-synthesis-weight: none` keeps a faux-bold run regular
    /// (#2296); `None`, the common case, synthesises everywhere.
    weight_synthesis_off: Option<WeightSynthesisOff>,
    /// Where the text is filled in another colour or outlined (#2719);
    /// `None`, the common case, draws every glyph in its brush alone.
    effects: Option<TextEffects>,
}

/// How each stretch of a text is filled and outlined (#2719): its element's
/// `-webkit-text-fill-color`, `-webkit-text-stroke` and `paint-order`
/// ([`TextPaintValue`]). Like a recolour ([`LiveColours`]) it is per element
/// and does not reach Parley, so text that differs only in it shares a glyph
/// run, and the run is split glyph by glyph.
///
/// Every pass over the text reads it ([`PaintText::set_effects`]): the main
/// pass fills and strokes in the element's colours; a `text-shadow` pass, and
/// the mask a `background-clip: text` background is cut by, draw the stroke
/// in the pass's own colour as well as the fill, as Chrome casts a stroked
/// glyph's shadow and clips a background to the stroked glyph.
pub(super) struct TextEffects {
    /// The distinct styles; `styles[0]` is [`TextPaintValue::PLAIN`].
    styles: Vec<TextPaintValue>,
    /// `(flat_start, flat_end, style)` per text range.
    ranges: Vec<(usize, usize, u16)>,
    /// Bytes no range covers (the "…" of an ellipsis cut): the root's.
    default: u16,
}

impl TextEffects {
    /// One element's text, all of it one way: `None` for plain text.
    pub(super) fn uniform(paint: TextPaintValue) -> Option<Self> {
        (!paint.is_plain()).then(|| Self {
            styles: vec![TextPaintValue::PLAIN, paint],
            ranges: Vec::new(),
            default: 1,
        })
    }

    /// An IFC's text, per element. `None` when all of it is plain, which is
    /// always the answer, with no walk, until some element has computed one
    /// ([`PaintFeatures::text_paint_effects`](crate::PaintFeatures::text_paint_effects)).
    pub(super) fn for_ifc(
        tree: &NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root: &Node,
    ) -> Option<Self> {
        if !tree.paint_features.text_paint_effects {
            return None;
        }
        let mut styles = vec![TextPaintValue::PLAIN];
        let mut index = |p: TextPaintValue| -> u16 {
            if p.is_plain() {
                return 0;
            }
            match styles.iter().position(|s| *s == p) {
                Some(i) => i as u16,
                None => {
                    styles.push(p);
                    (styles.len() - 1) as u16
                }
            }
        };
        let default = index(root.computed_style.text_paint);
        let ranges: Vec<(usize, usize, u16)> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let i =
                    range_element(tree, r).map_or(default, |e| index(e.computed_style.text_paint));
                (r.flat_start, r.flat_end, i)
            })
            .collect();
        (styles.len() > 1).then_some(Self {
            styles,
            ranges,
            default,
        })
    }

    /// How far any of the text's strokes reaches past its glyphs' outlines,
    /// in CSS px: a mitred corner's tip, at Skia's limit of 4, is up to
    /// twice the stroke's width out (`paint::text_stroke_reach`).
    pub(super) fn stroke_reach(&self) -> f32 {
        self.styles
            .iter()
            .map(|s| 2.0 * s.stroke_width)
            .fold(0.0, f32::max)
    }

    /// Whether any of the text is stroked under its fill (`paint-order:
    /// stroke`).
    pub(super) fn strokes_first(&self) -> bool {
        self.styles.iter().any(|s| s.stroke_first && s.strokes())
    }

    /// The style of the cluster starting at layout byte `byte`.
    fn at(&self, byte: usize) -> u16 {
        let i = self.ranges.partition_point(|&(_, e, _)| e <= byte);
        match self.ranges.get(i) {
            Some(&(s, _, style)) if s <= byte => style,
            _ => self.default,
        }
    }
}

/// Which of a text's bytes are under `font-synthesis-weight: none` (#2296):
/// a run Parley would embolden is drawn from its face as it is there. The
/// property is per element and does not reach Parley, so text that differs
/// only in it shares a glyph run, and the run is split glyph by glyph (as a
/// recolour is, [`LiveColours`]).
pub(super) struct WeightSynthesisOff {
    /// `(flat_start, flat_end, off)` per text range.
    ranges: Vec<(usize, usize, bool)>,
    /// Bytes no range covers (the "…" of an ellipsis cut): the root's.
    default_off: bool,
}

impl WeightSynthesisOff {
    /// One element's text, all of it one way: `None` where it synthesises.
    pub(super) fn uniform(synthesise: bool) -> Option<Self> {
        (!synthesise).then(|| Self {
            ranges: Vec::new(),
            default_off: true,
        })
    }

    /// An IFC's text, per element. `None` when every byte synthesises, which
    /// is always the answer, with no walk, until some element has computed
    /// `none` ([`PaintFeatures::font_synthesis_weight_off`](crate::PaintFeatures::font_synthesis_weight_off)).
    pub(super) fn for_ifc(
        tree: &NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root: &Node,
    ) -> Option<Self> {
        if !tree.paint_features.font_synthesis_weight_off {
            return None;
        }
        let default_off = !root.computed_style.font_synthesis_weight;
        let ranges: Vec<(usize, usize, bool)> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let off = range_element(tree, r)
                    .map_or(default_off, |e| !e.computed_style.font_synthesis_weight);
                (r.flat_start, r.flat_end, off)
            })
            .collect();
        (default_off || ranges.iter().any(|r| r.2)).then_some(Self {
            ranges,
            default_off,
        })
    }

    fn off_at(&self, byte: usize) -> bool {
        self.ranges
            .iter()
            .find(|&&(s, e, _)| s <= byte && byte < e)
            .map_or(self.default_off, |r| r.2)
    }
}

/// One line of a [`PaintText`].
pub(super) struct PaintLine<'a> {
    /// The line's index in the layout.
    pub(super) index: usize,
    pub(super) line: parley::layout::Line<'a, Brush>,
    /// The line's items in Parley's order, each glyph run with the range of
    /// its glyphs in `glyphs`.
    pub(super) items: Vec<(
        parley::layout::PositionedLayoutItem<'a, Brush>,
        std::ops::Range<usize>,
    )>,
    glyphs: Vec<parley::layout::Glyph>,
    /// The ellipsis limit [`Self::collect`] stopped at.
    limit: Option<f32>,
    /// [`Self::glyph_bytes`], built the first time a pass asks for it.
    bytes: std::cell::OnceCell<Vec<usize>>,
}

impl<'a> PaintLine<'a> {
    /// A line not collected yet ([`Self::collect`]).
    fn empty(index: usize, line: parley::layout::Line<'a, Brush>) -> Self {
        Self {
            index,
            line,
            items: Vec::new(),
            glyphs: Vec::new(),
            limit: None,
            bytes: std::cell::OnceCell::new(),
        }
    }

    /// The line's glyph runs, in order, each with its glyphs and their range
    /// in [`Self::glyph_bytes`].
    pub(super) fn glyph_runs_at(
        &self,
    ) -> impl Iterator<
        Item = (
            &parley::layout::GlyphRun<'a, Brush>,
            &[parley::layout::Glyph],
            std::ops::Range<usize>,
        ),
    > + '_ {
        self.items.iter().filter_map(|(item, range)| match item {
            parley::layout::PositionedLayoutItem::GlyphRun(run) => {
                Some((run, &self.glyphs[range.clone()], range.clone()))
            }
            parley::layout::PositionedLayoutItem::InlineBox(_) => None,
        })
    }

    /// The layout byte each collected glyph's cluster starts at, in the
    /// glyphs' order: what a mask, a `vertical-align` span or a live colour
    /// is looked up by, a glyph carrying no byte of its own. One walk of the
    /// line's clusters, the first time a pass asks, shared by every pass over
    /// a kept line: a paint of 200 spans each casting its own `text-shadow`
    /// is 200 masked passes, and parley 0.12's cluster walk (a
    /// `Cluster::glyphs` iterator per grapheme) per pass was half its cost.
    pub(super) fn glyph_bytes(&self) -> &[usize] {
        self.bytes.get_or_init(|| {
            let mut out = Vec::with_capacity(self.glyphs.len());
            // The parley run the last glyph run came from, its glyphs' bytes,
            // and where its next glyph run starts in them.
            let mut key = None;
            let mut run_bytes: Vec<usize> = Vec::new();
            let mut next = 0;
            for (item, range) in &self.items {
                let parley::layout::PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                let k = (run.index(), run.cluster_range().start);
                if key != Some(k) {
                    key = Some(k);
                    next = 0;
                    run_bytes.clear();
                    for cluster in shown_clusters(run, self.limit) {
                        let byte = cluster.text_range().start;
                        run_bytes.extend(cluster.glyphs().map(|_| byte));
                    }
                }
                // The run's glyphs in visual order, as `collect` took them;
                // a glyph past the walk (none should be) takes the run's
                // last byte.
                let last = run_bytes.last().copied().unwrap_or(run.text_range().start);
                out.extend((next..next + range.len()).map(|i| *run_bytes.get(i).unwrap_or(&last)));
                next += range.len();
            }
            out
        })
    }

    /// The line's glyph runs, in order, each with its glyphs.
    pub(super) fn glyph_runs(
        &self,
    ) -> impl Iterator<
        Item = (
            &parley::layout::GlyphRun<'a, Brush>,
            &[parley::layout::Glyph],
        ),
    > + '_ {
        self.items.iter().filter_map(|(item, range)| match item {
            parley::layout::PositionedLayoutItem::GlyphRun(run) => {
                Some((run, &self.glyphs[range.clone()]))
            }
            parley::layout::PositionedLayoutItem::InlineBox(_) => None,
        })
    }

    /// Collect `line`'s items and glyphs into `self`, reusing its buffers.
    fn collect(
        &mut self,
        index: usize,
        line: parley::layout::Line<'a, Brush>,
        run_glyphs: &mut Vec<(u16, parley::layout::Glyph)>,
        limit: Option<f32>,
    ) {
        LINE_WALKS.with(|w| w.set(w.get() + 1));
        self.index = index;
        let reference = REFERENCE_GLYPHS.with(std::cell::Cell::get);
        self.line = line;
        self.items.clear();
        self.glyphs.clear();
        self.limit = limit;
        self.bytes = std::cell::OnceCell::new();
        // The parley run the last glyph run came from, and where its next
        // glyph run starts in `run_glyphs`.
        let mut key = None;
        let mut next = 0;
        for item in self.line.items() {
            let start = self.glyphs.len();
            if let parley::layout::PositionedLayoutItem::GlyphRun(glyph_run) = &item {
                if reference {
                    self.glyphs.extend(glyph_run.glyphs());
                } else if limit.is_none() {
                    // parley 0.12's `GlyphRun::glyphs` walks only the glyph
                    // run's own clusters (0.11.1's walked its run from the
                    // start, which made a line of many glyph runs quadratic,
                    // #1066), and walking the run cluster by cluster is now
                    // the dearer way: a `Cluster::glyphs` iterator per
                    // grapheme tripled a text page's paint. A line an
                    // ellipsis cuts still takes the walk below, which stops
                    // at the cut.
                    let before = self.glyphs.len();
                    self.glyphs.extend(glyph_run.glyphs());
                    let n = (self.glyphs.len() - before) as u64;
                    GLYPHS_COLLECTED.with(|g| g.set(g.get() + n));
                } else {
                    let run = glyph_run.run();
                    let k = (run.index(), run.cluster_range().start);
                    if key != Some(k) {
                        key = Some(k);
                        next = 0;
                        run_glyphs.clear();
                        // parley 0.12 keeps a style index per cluster, not per glyph:
                        // every glyph of a cluster has the cluster's style.
                        run_glyphs.extend(shown_clusters(run, limit).flat_map(|c| {
                            let style = c.style_index();
                            c.glyphs().map(move |g| (style, g))
                        }));
                        GLYPHS_COLLECTED.with(|g| g.set(g.get() + run_glyphs.len() as u64));
                    }
                    let rest = run_glyphs.get(next..).unwrap_or(&[]);
                    let count = rest.first().map_or(0, |&(first, _)| {
                        rest.iter()
                            .take_while(|&&(style, _)| style == first)
                            .count()
                    });
                    self.glyphs.extend(rest[..count].iter().map(|&(_, g)| g));
                    next += count;
                }
            }
            let end = self.glyphs.len();
            self.items.push((item, start..end));
        }
    }
}

thread_local! {
    /// How many times paint collected a line's items ([`PaintLine::collect`]).
    static LINE_WALKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many glyphs paint collected out of its runs ([`PaintLine::collect`]).
    static GLYPHS_COLLECTED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Collect each glyph run's glyphs with Parley's own `GlyphRun::glyphs`
    /// rather than slicing one walk of the run (#1066). For the oracle test.
    static REFERENCE_GLYPHS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How many times paint has walked a line's positioned items on this thread
/// since the last call, which it resets. For tests (#1066).
#[doc(hidden)]
pub fn take_text_line_walks() -> u64 {
    LINE_WALKS.with(|w| w.replace(0))
}

/// How many glyphs paint has collected out of parley runs on this thread
/// since the last call, which it resets. A line an ellipsis cut ends is
/// collected only up to its cut (#1100). For tests.
#[doc(hidden)]
pub fn take_text_glyphs_collected() -> u64 {
    GLYPHS_COLLECTED.with(|g| g.replace(0))
}

/// Collect glyph runs' glyphs through Parley's own `GlyphRun::glyphs`, the
/// walk used before #1066, on this thread until set back. Returns the
/// previous setting. For the pixel oracle.
#[doc(hidden)]
pub fn set_reference_text_walk(on: bool) -> bool {
    REFERENCE_GLYPHS.with(|r| r.replace(on))
}

impl<'a> PaintText<'a> {
    /// A text drawn by a fixed number of unmasked passes: nothing is kept.
    pub(super) fn new(layout: &'a parley::layout::Layout<Brush>) -> Self {
        Self {
            layout,
            shared: std::cell::Cell::new(false),
            kept: Default::default(),
            scratch: Default::default(),
            run_glyphs: Default::default(),
            glyph_count: Default::default(),
            limits: Vec::new(),
            weight_synthesis_off: None,
            effects: None,
        }
    }

    /// Fill and outline the text as `effects` says (#2719).
    pub(super) fn set_effects(&mut self, effects: Option<TextEffects>) {
        self.effects = effects;
    }

    /// Keep faux-bold runs regular where `off` says (`font-synthesis-weight:
    /// none`, #2296).
    pub(super) fn set_weight_synthesis_off(&mut self, off: Option<WeightSynthesisOff>) {
        self.weight_synthesis_off = off;
    }

    /// An IFC's text: a line an ellipsis cut ends is walked only up to its
    /// cut (#1100).
    pub(super) fn of_ifc(inline_layout: &'a crate::node::InlineLayout) -> Self {
        let mut text = Self::new(&inline_layout.layout);
        text.limits = ellipsis_line_limits(inline_layout);
        text
    }

    /// Mark the text as drawn by a pass per span list or per fragment: from
    /// now on, the lines a masked pass draws are kept for the passes after it.
    pub(super) fn share(&self) {
        self.shared.set(true);
    }

    /// The layout itself.
    pub(super) fn layout(&self) -> &'a parley::layout::Layout<Brush> {
        self.layout
    }

    /// Call `f` with each line `mask` may show ([`TextMask::may_show`]), in
    /// order.
    pub(super) fn for_each_line(&self, mask: Option<&TextMask>, mut f: impl FnMut(&PaintLine<'a>)) {
        let shared = self.shared.get();
        let keep = shared && mask.is_some();
        for (index, line) in self.layout.lines().enumerate() {
            if mask.is_some_and(|m| !m.may_show(line.text_range())) {
                continue;
            }
            if keep || (shared && self.kept.borrow().contains_key(&index)) {
                if !self.kept.borrow().contains_key(&index) {
                    let mut collected = PaintLine::empty(index, line.clone());
                    collected.collect(
                        index,
                        line,
                        &mut self.run_glyphs.borrow_mut(),
                        limit_for_line(&self.limits, index),
                    );
                    self.kept.borrow_mut().insert(index, collected);
                }
                f(&self.kept.borrow()[&index]);
            } else {
                let mut scratch = self.scratch.borrow_mut();
                let scratch = scratch.get_or_insert_with(|| PaintLine::empty(index, line.clone()));
                scratch.collect(
                    index,
                    line,
                    &mut self.run_glyphs.borrow_mut(),
                    limit_for_line(&self.limits, index),
                );
                f(scratch);
            }
        }
    }

    /// How many glyphs the whole text draws, counted once.
    pub(super) fn glyph_count(&self) -> usize {
        *self.glyph_count.get_or_init(|| {
            let mut n = 0;
            self.for_each_line(None, |line| {
                n += line.glyph_runs().map(|(_, g)| g.len()).sum::<usize>();
            });
            n
        })
    }
}

/// Draw `layout`'s glyphs and its straight decorations (underline,
/// line-through) through `transform`, which already carries the text's
/// origin. `glyph_brush` overrides the layout's brush for the glyphs and
/// `decoration_brush` for the decorations; `None` keeps each one's own.
/// `valign` is [`render_text`]'s.
///
/// [`render_text`] and every `text-shadow` pass draw through this one
/// function, so a shadow is the main pass's glyphs **and** decorations
/// (#981), segment for segment — a hidden stretch that draws no underline
/// casts no underline shadow either (#829), and a shifted stretch casts its
/// shadow at the shifted position.
///
/// `live` recolours the text whose element no longer computes the colour it
/// was shaped in (#679), where `glyph_brush` does not override every glyph
/// anyway. A glyph run is then drawn as one stretch per colour: text that
/// differs only in a colour written since the build shares a run.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_text(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    glyph_brush: Option<&Brush>,
    decoration_brush: Option<&Brush>,
    valign: Option<&crate::node::InlineLayout>,
    live: Option<&LiveColours>,
    pass: TextPass,
) {
    let sf = scale as f32;
    let live = live.filter(|_| glyph_brush.is_none());
    // What a line's ink must reach to be drawn (#2314), and how far a
    // relative inline element can move a glyph off its line.
    let cull = super::text_line_cull_rect();
    let moved_by = valign.map_or((0.0, 0.0), |v| farthest_relative_move(&v.relative_spans));
    // A `-webkit-text-stroke` reaches past the outlines too (#2719): a
    // shadow pass draws none.
    let moved_by = match text.effects.as_ref().filter(|_| pass != TextPass::Shadow) {
        Some(e) => {
            let reach = e.stroke_reach();
            (moved_by.0 + reach, moved_by.1 + reach)
        }
        None => moved_by,
    };
    text.for_each_line(mask, |line| {
        if let Some(cull) = cull
            && !line_ink_reaches(line, transform, sf, moved_by, cull)
        {
            TEXT_LINES_CULLED.with(|c| c.set(c.get() + 1));
            return;
        }
        // Nothing moves a relative inline element in the overwhelming
        // majority of documents: no lookup then. A `vertical-align` is
        // parley's, in the glyph runs' baselines (#1357).
        let valign = valign.filter(|v| !v.relative_spans.is_empty());
        let weight_off = text.weight_synthesis_off.as_ref();
        // A shadow is cast by the fill alone, in the shadow's colour, as
        // Chrome casts it (#2719): no stroke, whatever the fill's alpha.
        let effects = text.effects.as_ref().filter(|_| pass != TextPass::Shadow);
        let bytes = (mask.is_some()
            || valign.is_some()
            || live.is_some()
            || weight_off.is_some()
            || effects.is_some())
        .then(|| line.glyph_bytes());
        for (glyph_run, run_glyphs, range) in line.glyph_runs_at() {
            let bytes = bytes.map_or(&[][..], |b| &b[range]);
            let recolours = live.and_then(|l| per_glyph(bytes, |b| l.at(b), Recolour::KEEP));
            // A relative inline element's offset (#1425, #2346), glyph by
            // glyph: offsets compose, and a span's boundary need not split a
            // glyph run, so a change of offset starts a new stretch below.
            let moves = valign
                .filter(|v| !v.relative_spans.is_empty())
                .and_then(|v| per_glyph(bytes, |b| v.relative_offset_at(b), (0.0, 0.0)));
            let flags = mask.and_then(|m| per_glyph(bytes, |b| m.hidden_at(b), false));
            // Each glyph's fill and outline (#2719): `None` where the whole
            // run is plain.
            let paints = effects.and_then(|e| per_glyph(bytes, |b| e.at(b), 0));
            // A glyph run past an ellipsis cut has no glyphs collected.
            if run_glyphs.is_empty() || flags.as_ref().is_some_and(|f| f.iter().all(|&h| h)) {
                continue;
            }
            let mut gx = glyph_run.offset() * sf;
            let gy = glyph_run.baseline() * sf;
            let run = glyph_run.run();
            let font = run.font();
            let font_size = run.font_size() * sf;
            // Faux bold and italic for a weight or style the family has no
            // face for (#2296): Chrome's emboldening, and Parley's skew.
            // Chrome folds the device scale factor into the font size before
            // Skia's interpolation (16px at 2x is a 32px stroke), so the
            // amount is taken at `font_size`, the run's size in the painter's
            // units; a CSS transform is not folded in and scales the stroke
            // with the text, through the painters.
            let synth = run.synthesis();
            // `font-synthesis-weight: none` (#2296), glyph by glyph: `None`
            // where the whole run is as Parley shaped it.
            let unbolds = weight_off
                .filter(|_| synth.embolden())
                .and_then(|w| per_glyph(bytes, |b| w.off_at(b), false));
            let synthesis = GlyphSynthesis {
                embolden: if synth.embolden() {
                    super::text_rasterization::synthetic_bold_px(font_size)
                } else {
                    0.0
                },
                skew: synth.skew().map_or(0.0, |angle| angle.to_radians().tan()),
            };
            let style = glyph_run.style();
            let brush = glyph_brush.unwrap_or(&style.brush);
            let run_metrics = run.font_metrics();
            // Underline, then line-through: `(offset, size, brush)` each.
            let decorations = [
                style.underline.as_ref().map(|d| {
                    (
                        d.offset.unwrap_or(run_metrics.underline_offset),
                        d.size.unwrap_or(run_metrics.underline_size),
                        &d.brush,
                    )
                }),
                style.strikethrough.as_ref().map(|d| {
                    (
                        d.offset.unwrap_or(run_metrics.strikethrough_offset),
                        d.size.unwrap_or(run_metrics.strikethrough_size),
                        &d.brush,
                    )
                }),
            ];
            // Draw one stretch of the run: its glyphs, then its share of the
            // decorations. `recolour` is the stretch's; a decoration takes
            // the new colour only where its own was the text's (the
            // underline, then the line-through). `(mx, my)` is the stretch's
            // relative offset, which its glyphs already carry and its
            // decorations take here.
            let mut draw =
                |glyphs: &[PaintGlyph],
                 segments: &[(f32, f32)],
                 (recolour, mark, (mx, my)): (Recolour, u16, (f32, f32))| {
                    let (unbold, paint) = (mark & 1 != 0, mark >> 1);
                    let recoloured = recolour.color.map(Brush::Solid);
                    let synthesis = if unbold {
                        GlyphSynthesis {
                            embolden: 0.0,
                            ..synthesis
                        }
                    } else {
                        synthesis
                    };
                    let coords: &[i16] = bytemuck::cast_slice(run.normalized_coords());
                    let fill_brush = recoloured.as_ref().unwrap_or(brush);
                    let style = effects
                        .map(|e| e.styles[paint as usize])
                        .filter(|p| !p.is_plain());
                    // The strokes drawn under the shadows, and nothing else.
                    if pass == TextPass::StrokesUnder {
                        if let Some(p) = style.filter(|p| p.stroke_first) {
                            draw_painted_glyphs(
                                painter,
                                PaintedRun {
                                    font,
                                    font_size,
                                    transform,
                                    synthesis,
                                    coords,
                                    glyphs,
                                    scale: sf,
                                },
                                &p,
                                Pass::Main(fill_brush),
                                Parts::STROKE,
                            );
                        }
                        return;
                    }
                    match style {
                        None => painter.draw_glyphs(
                            font, font_size, transform, synthesis, fill_brush, true, coords, glyphs,
                        ),
                        Some(p) => draw_painted_glyphs(
                            painter,
                            PaintedRun {
                                font,
                                font_size,
                                transform,
                                synthesis,
                                coords,
                                glyphs,
                                scale: sf,
                            },
                            &p,
                            // A clip mask draws the whole stroked glyph in
                            // its own colour.
                            if pass == TextPass::Mask {
                                Pass::Silhouette(fill_brush)
                            } else {
                                Pass::Main(fill_brush)
                            },
                            Parts {
                                fill: true,
                                // Drawn under the shadows already.
                                stroke: !(pass == TextPass::OverStrokes && p.stroke_first),
                            },
                        ),
                    }
                    let follows = [recolour.underline, recolour.strikethrough];
                    for ((offset, size, own_brush), follows) in decorations
                        .iter()
                        .zip(follows)
                        .filter_map(|(d, f)| d.map(|d| (d, f)))
                    {
                        let dec_brush = decoration_brush.unwrap_or(match &recoloured {
                            Some(now) if follows => now,
                            _ => own_brush,
                        });
                        let (top, bottom) = decoration_rows(
                            (gy + my * sf - offset * sf) as f64,
                            (size * sf) as f64,
                            transform,
                        );
                        for &(x0, x1) in segments {
                            let (x0, x1) = ((x0 + mx * sf) as f64, (x1 + mx * sf) as f64);
                            let rect = Rect::new(x0, top, x1, bottom);
                            painter.fill(Fill::NonZero, transform, dec_brush, &rect.into());
                        }
                    }
                };

            // The x extents of the shown stretches of this run, for the
            // decorations: the whole run when nothing in it is hidden.
            let mut segments: Vec<(f32, f32)> = Vec::new();
            let mut glyphs: Vec<PaintGlyph> = Vec::new();
            // Each glyph's `font-synthesis-weight: none` (bit 0) and its
            // fill and outline style (the bits above), merged so that a run
            // with neither, the common case, looks nothing up per glyph.
            let marks: Option<Vec<u16>> = match (&unbolds, &paints) {
                (None, None) => None,
                (u, p) => Some(
                    (0..run_glyphs.len())
                        .map(|i| {
                            u16::from(u.as_ref().is_some_and(|u| u[i]))
                                | (p.as_ref().map_or(0, |p| p[i]) << 1)
                        })
                        .collect(),
                ),
            };
            let mut stretch = (Recolour::KEEP, 0u16, (0.0, 0.0));
            for (i, glyph) in run_glyphs.iter().enumerate() {
                let start_x = gx;
                let moved = moves.as_ref().map_or((0.0, 0.0), |m| m[i]);
                let px = gx + glyph.x * sf + moved.0 * sf;
                let py = gy + glyph.y * sf + moved.1 * sf;
                gx += glyph.advance * sf;
                if flags
                    .as_ref()
                    .is_some_and(|f| f.get(i).copied().unwrap_or(true))
                {
                    continue;
                }
                let here = (
                    recolours.as_ref().map_or(Recolour::KEEP, |r| r[i]),
                    marks.as_ref().map_or(0, |m| m[i]),
                    moved,
                );
                if here != stretch {
                    if !glyphs.is_empty() {
                        draw(&glyphs, &segments, stretch);
                        glyphs.clear();
                        segments.clear();
                    }
                    stretch = here;
                }
                match segments.last_mut() {
                    Some(seg) if seg.1 == start_x => seg.1 = gx,
                    _ => segments.push((start_x, gx)),
                }
                glyphs.push(PaintGlyph {
                    id: glyph.id,
                    x: px,
                    y: py,
                });
            }
            draw(&glyphs, &segments, stretch);
        }
    });
}

thread_local! {
    /// Lines [`draw_text`] skipped since the last
    /// [`take_text_lines_culled`] (the `text_lines_culled` counter).
    static TEXT_LINES_CULLED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Each face's glyph bounding box (its `head` table), per em, y up:
    /// `[x_min, y_min, x_max, y_max]`, by font blob and index. `None` for a
    /// face whose table cannot be read.
    static FACE_BOUNDS: std::cell::RefCell<FaceBounds> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// [`face_bounds`]' cache: by font blob id and face index.
type FaceBounds = std::collections::HashMap<(u64, u32), Option<[f32; 4]>>;

/// The lines [`draw_text`] skipped on this thread since the last call, which
/// resets it.
pub(super) fn take_text_lines_culled() -> u64 {
    TEXT_LINES_CULLED.with(|c| c.replace(0))
}

/// The box every glyph outline of `font` lies in, per em, y up: the face's
/// `head` bounding box. What a face whose table cannot be read is taken to
/// reach instead is generous: an em and a half above the baseline, one below,
/// half an em before the origin and an em and a half after it.
fn face_bounds(font: &parley::FontData) -> [f32; 4] {
    const UNREAD: [f32; 4] = [-0.5, -1.0, 1.5, 1.5];
    FACE_BOUNDS
        .with(|c| {
            *c.borrow_mut()
                .entry((font.data.id(), font.index))
                .or_insert_with(|| {
                    use skrifa::raw::TableProvider;
                    let face = skrifa::FontRef::from_index(font.data.data(), font.index).ok()?;
                    let head = face.head().ok()?;
                    let upem = f32::from(head.units_per_em());
                    (upem > 0.0).then(|| {
                        [
                            f32::from(head.x_min()) / upem,
                            f32::from(head.y_min()) / upem,
                            f32::from(head.x_max()) / upem,
                            f32::from(head.y_max()) / upem,
                        ]
                    })
                })
        })
        .unwrap_or(UNREAD)
}

/// The most a glyph can be moved off its line by relative inline elements,
/// horizontally and vertically: over every byte, the sum of the offsets of
/// the spans covering it, as `InlineLayout::relative_offset_at` composes
/// them (nested spans add up), taken by magnitude. An empty span moves no
/// glyph.
fn farthest_relative_move(spans: &[crate::node::InlineRelativeSpan]) -> (f32, f32) {
    let mut edges: Vec<(usize, f32, f32)> = Vec::with_capacity(spans.len() * 2);
    for s in spans.iter().filter(|s| s.start < s.end) {
        edges.push((s.start, s.dx.abs(), s.dy.abs()));
        edges.push((s.end, -s.dx.abs(), -s.dy.abs()));
    }
    // Ends before starts at one byte: a span ending there covers none of it.
    edges.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.2.total_cmp(&b.2))
            .then(a.1.total_cmp(&b.1))
    });
    let (mut x, mut y, mut far) = (0.0f32, 0.0f32, (0.0f32, 0.0f32));
    for (_, dx, dy) in edges {
        x += dx;
        y += dy;
        far = (far.0.max(x), far.1.max(y));
    }
    far
}

/// Whether anything [`draw_text`] draws of `line` can land in `cull` (device
/// px, [`super::text_line_cull_rect`]): its glyphs' ink and its straight
/// decorations, through `transform` (#2314).
///
/// Ink, not the line box: each glyph is taken at the place it is drawn (its
/// run's baseline, which holds a `vertical-align`, plus the glyph's own
/// offset, which holds a mark the font positions) with the whole bounding box
/// of its face around it, which holds every outline the face has — a tall
/// accent, or ascenders past a line box shorter than the font. That box is at
/// least the run's ascent and descent, grown by faux bold's stroke and an
/// oblique's skew. An underline or a line-through counts its band (its
/// offset may put it anywhere), and `moved_by` is the most a relative inline
/// element can move a glyph ([`farthest_relative_move`]). The rect is then
/// grown by two device px for anti-aliasing and hinting. Not held by it: a
/// bitmap glyph (`CBDT`, `sbix`) drawn past its face's `head` box and its
/// run's ascent and descent, which nothing here reads.
///
/// Measured only for a line whose box misses `cull`: one whose box meets it
/// is drawn (drawing is never wrong), which spares every line on screen the
/// walk of its glyphs. A NaN in either box compares false and draws.
fn line_ink_reaches(
    line: &PaintLine<'_>,
    transform: Affine,
    sf: f32,
    moved_by: (f32, f32),
    cull: Rect,
) -> bool {
    let meets = |r: Rect| {
        let d = transform.transform_rect_bbox(r);
        // A non-finite box (a degenerate transform) is drawn, never culled.
        !(d.x0 >= cull.x1 || d.x1 <= cull.x0 || d.y0 >= cull.y1 || d.y1 <= cull.y0)
    };
    // Drawing a line is always right; only skipping one needs its ink. So a
    // line whose box meets the cull — every line on screen — is drawn
    // without measuring it.
    let m = line.line.metrics();
    let line_box = Rect::new(
        (m.inline_min_coord * sf) as f64,
        (m.block_min_coord * sf) as f64,
        (m.inline_max_coord * sf) as f64,
        (m.block_max_coord * sf) as f64,
    );
    if meets(line_box) {
        return true;
    }
    let mut ink: Option<Rect> = None;
    for (glyph_run, glyphs, _) in line.glyph_runs_at() {
        if glyphs.is_empty() {
            continue;
        }
        let run = glyph_run.run();
        let size = run.font_size() * sf;
        let metrics = run.font_metrics();
        let [bx0, by0, bx1, by1] = face_bounds(run.font());
        let above = (by1 * size).max(metrics.ascent * sf).max(0.0);
        let below = (-by0 * size).max(metrics.descent * sf).max(0.0);
        let synth = run.synthesis();
        let bold = if synth.embolden() {
            super::text_rasterization::synthetic_bold_px(size)
        } else {
            0.0
        };
        let skew = synth
            .skew()
            .map_or(0.0, |a| a.to_radians().tan().abs() * above.max(below));
        // Where the glyphs' origins are, as `draw_text` places them.
        let gy = glyph_run.baseline() * sf;
        let mut gx = glyph_run.offset() * sf;
        let start = gx;
        let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut y0, mut y1) = (f32::INFINITY, f32::NEG_INFINITY);
        for g in glyphs {
            let (px, py) = (gx + g.x * sf, gy + g.y * sf);
            x0 = x0.min(px);
            x1 = x1.max(px);
            y0 = y0.min(py);
            y1 = y1.max(py);
            gx += g.advance * sf;
        }
        let mut r = Rect::new(
            (x0 + (bx0 * size).min(0.0) - bold - skew) as f64,
            (y0 - above - bold) as f64,
            (x1 + (bx1 * size).max(0.0) + bold + skew).max(gx) as f64,
            (y1 + below + bold) as f64,
        );
        // Straight decorations, across the run as `draw_text` draws them.
        let style = glyph_run.style();
        let bands = [
            style.underline.as_ref().map(|d| {
                (
                    d.offset.unwrap_or(metrics.underline_offset),
                    d.size.unwrap_or(metrics.underline_size),
                )
            }),
            style.strikethrough.as_ref().map(|d| {
                (
                    d.offset.unwrap_or(metrics.strikethrough_offset),
                    d.size.unwrap_or(metrics.strikethrough_size),
                )
            }),
        ];
        for (offset, thick) in bands.into_iter().flatten() {
            let y = gy - offset * sf;
            let half = (thick * sf).max(1.0) / 2.0 + 1.0;
            r = r.union(Rect::new(
                start.min(gx) as f64,
                (y - half) as f64,
                start.max(gx) as f64,
                (y + half) as f64,
            ));
        }
        ink = Some(ink.map_or(r, |i| i.union(r)));
    }
    let Some(ink) = ink else {
        return true; // it draws nothing: not counted as culled
    };
    let ink = ink.inflate((moved_by.0 * sf) as f64, (moved_by.1 * sf) as f64);
    let device = transform.transform_rect_bbox(ink).inflate(2.0, 2.0);
    !(device.x0 >= cull.x1 || device.x1 <= cull.x0 || device.y0 >= cull.y1 || device.y1 <= cull.y0)
}

/// Which pass over a text [`draw_text`] draws (#2719).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum TextPass {
    /// The text itself: filled and outlined as its elements say.
    Main,
    /// A `text-shadow` copy: the glyphs' fill alone, in the pass's brush.
    Shadow,
    /// The mask a `background-clip: text` background is cut by: the fill
    /// and the stroke, in the pass's brush.
    Mask,
    /// The strokes `paint-order` puts under the fill, alone: drawn before
    /// the `text-shadow` passes. Chrome casts a shadow with the fill, so a
    /// shadow covers a stroke drawn before the fill
    /// ([`TextEffects::strokes_first`]).
    StrokesUnder,
    /// [`Self::Main`] less what [`Self::StrokesUnder`] drew.
    OverStrokes,
}

/// The passes that draw a text: `(under, main)`, the first drawn before its
/// `text-shadow`s (#2719). Without a stroke under a fill, the one pass.
pub(super) fn text_passes(text: &PaintText<'_>) -> (Option<TextPass>, TextPass) {
    if text
        .effects
        .as_ref()
        .is_some_and(TextEffects::strokes_first)
    {
        (Some(TextPass::StrokesUnder), TextPass::OverStrokes)
    } else {
        (None, TextPass::Main)
    }
}

/// What [`draw_painted_glyphs`] draws of a stretch.
#[derive(Clone, Copy)]
struct Parts {
    fill: bool,
    stroke: bool,
}

impl Parts {
    const STROKE: Self = Self {
        fill: false,
        stroke: true,
    };
}

/// One stretch of a glyph run as [`draw_painted_glyphs`] draws it.
struct PaintedRun<'r> {
    font: &'r peniko::FontData,
    font_size: f32,
    transform: Affine,
    synthesis: GlyphSynthesis,
    coords: &'r [i16],
    glyphs: &'r [PaintGlyph],
    /// Device px per CSS px: the stroke's width is in CSS px.
    scale: f32,
}

/// Which pass over the text [`draw_painted_glyphs`] draws.
#[derive(Clone, Copy)]
enum Pass<'b> {
    /// The text itself, its fill in this brush unless the style fills it
    /// with another colour.
    Main(&'b Brush),
    /// A `text-shadow` copy or a `background-clip: text` mask: the fill and
    /// the stroke, both in this brush, whatever the fill's own alpha.
    Silhouette(&'b Brush),
}

/// Draw a stretch of glyphs filled and outlined as `paint` says (#2719):
/// the fill (`-webkit-text-fill-color`, or the pass's brush), then the
/// stroke centred on the glyphs' outlines over it. A stroke `paint-order`
/// puts under the fill is drawn by its own pass before this one
/// ([`TextPass::StrokesUnder`], `parts` then leaving it out here), so that
/// the text's shadows fall between the two as Chrome draws them. A
/// transparent fill draws no glyphs in the main pass. The stroke is the outline path
/// ([`super::text_outline`]) stroked by the painter, mitred (Skia's default
/// limit, 4) with butt caps, as Skia strokes text.
fn draw_painted_glyphs(
    painter: &mut dyn Painter,
    run: PaintedRun<'_>,
    paint: &TextPaintValue,
    pass: Pass<'_>,
    parts: Parts,
) {
    let fill_brush;
    let (fill, stroke) = match pass {
        Pass::Main(brush) => {
            fill_brush = paint.fill.map(Brush::Solid);
            let fill = fill_brush.as_ref().unwrap_or(brush);
            let visible = match fill {
                Brush::Solid(c) => c.components[3] > 0.0,
                _ => true,
            };
            (
                visible.then_some(fill),
                paint
                    .strokes()
                    .then(|| paint.stroke_color.map(Brush::Solid))
                    .flatten(),
            )
        }
        Pass::Silhouette(brush) => (
            Some(brush),
            (paint.stroke_width > 0.0).then(|| brush.clone()),
        ),
    };
    let fill = fill.filter(|_| parts.fill);
    let stroke = stroke.filter(|_| parts.stroke);
    let draw_fill = |painter: &mut dyn Painter| {
        if let Some(fill) = fill {
            painter.draw_glyphs(
                run.font,
                run.font_size,
                run.transform,
                run.synthesis,
                fill,
                true,
                run.coords,
                run.glyphs,
            );
        }
    };
    let Some(stroke_brush) = stroke else {
        draw_fill(painter);
        return;
    };
    let mut path = peniko::kurbo::BezPath::new();
    super::text_outline::append_glyph_outlines(
        &mut path,
        run.font,
        run.font_size,
        run.coords,
        run.synthesis.skew,
        run.glyphs,
    );
    let stroke = Stroke::new((paint.stroke_width * run.scale) as f64)
        .with_join(peniko::kurbo::Join::Miter)
        .with_miter_limit(4.0)
        .with_caps(peniko::kurbo::Cap::Butt);
    draw_fill(painter);
    painter.stroke(
        &stroke,
        run.transform,
        &stroke_brush,
        &super::painter::PaintShape::from(path),
    );
}

/// The band `(top, bottom)` a straight decoration (an underline or a
/// line-through) of `size` covers around the centre line `y`, in the
/// coordinates `transform` maps to the device: at least one device pixel
/// thick, and, where `transform` only translates, a whole number of device
/// rows starting on a row, as Chrome draws it (#2373). A decoration placed
/// at its exact position is otherwise blended over two rows.
pub(super) fn decoration_rows(y: f64, size: f64, transform: Affine) -> (f64, f64) {
    let size = size.max(1.0);
    let [a, b, c, d, _, ty] = transform.as_coeffs();
    if (a, b, c, d) != (1.0, 0.0, 0.0, 1.0) {
        return (y - size / 2.0, y + size / 2.0);
    }
    // A shadow pass snaps on the text's grid ([`DECORATION_SNAP_SHIFT`]).
    let ty = ty - DECORATION_SNAP_SHIFT.get();
    let rows = size.round();
    let top = (y + ty - rows / 2.0).round() - ty;
    (top, top + rows)
}

/// One copy of a shadow: [`draw_text`] and the wavy underlines, all in `brush`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_shadow_copy(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    x: f64,
    y: f64,
    brush: &Brush,
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    wavy: Option<&crate::node::InlineLayout>,
) {
    let transform = css_transform * Affine::translate((x, y));
    draw_text(
        painter,
        text,
        transform,
        scale,
        mask,
        Some(brush),
        Some(brush),
        wavy,
        None,
        TextPass::Shadow,
    );
    if let Some(inline_layout) = wavy
        && !inline_layout.decoration_spans.is_empty()
    {
        paint_wavy_decorations(
            painter,
            x,
            y,
            inline_layout,
            css_transform,
            scale,
            mask,
            WavyBrush::All(brush),
        );
    }
}

/// Render text with optional text-shadow effects.
///
/// Draws shadow passes (in reverse order so first shadow renders on top of later ones)
/// at the specified offsets, then draws the normal text on top. `mask` is
/// [`render_text`]'s, applied to every pass. `wavy` is the IFC whose wavy
/// underlines the shadows cast too (#981); the main pass's own wavy
/// underlines are the caller's, drawn after the text. `weight_synthesis` is
/// the element's `font-synthesis-weight` (`false` for `none`, #2296).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_text_with_shadow(
    painter: &mut dyn Painter,
    layout: &parley::layout::Layout<Brush>,
    x: f64,
    y: f64,
    text_shadows: &[TextShadowValue],
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    color: Option<AlphaColor<Srgb>>,
    wavy: Option<&crate::node::InlineLayout>,
    weight_synthesis: bool,
) {
    render_painted_text_with_shadow(
        painter,
        layout,
        x,
        y,
        text_shadows,
        css_transform,
        scale,
        mask,
        color,
        wavy,
        weight_synthesis,
        TextPaintValue::PLAIN,
    );
}

/// [`render_text_with_shadow`] for text filled and outlined as `paint` says
/// (#2719): a text leaf's, in its parent's style.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_painted_text_with_shadow(
    painter: &mut dyn Painter,
    layout: &parley::layout::Layout<Brush>,
    x: f64,
    y: f64,
    text_shadows: &[TextShadowValue],
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    color: Option<AlphaColor<Srgb>>,
    wavy: Option<&crate::node::InlineLayout>,
    weight_synthesis: bool,
    paint: TextPaintValue,
) {
    let mut text = PaintText::new(layout);
    text.set_weight_synthesis_off(WeightSynthesisOff::uniform(weight_synthesis));
    text.set_effects(TextEffects::uniform(paint));
    let (under, main) = text_passes(&text);
    let color_brush = color.map(Brush::Solid);
    let pass = |painter: &mut dyn Painter, pass: TextPass| {
        draw_text(
            painter,
            &text,
            css_transform * Affine::translate((x, y)),
            scale,
            mask,
            color_brush.as_ref(),
            None,
            wavy,
            None,
            pass,
        );
    };
    if let Some(under) = under {
        pass(painter, under);
    }
    render_text_shadows(
        painter,
        &text,
        x,
        y,
        text_shadows,
        css_transform,
        scale,
        mask,
        wavy,
    );

    // Render the main text on top
    if main == TextPass::Main {
        render_text(
            painter,
            &text,
            x,
            y,
            css_transform,
            scale,
            mask,
            color,
            wavy,
        );
    } else {
        pass(painter, main);
    }
}

/// The shadow passes of [`render_text_with_shadow`], without the text: every
/// shadow in `text_shadows`, the first on top, each through `mask`.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_text_shadows(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    x: f64,
    y: f64,
    text_shadows: &[TextShadowValue],
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    wavy: Option<&crate::node::InlineLayout>,
) {
    // Render shadows in reverse order (first shadow = topmost, drawn last before main text)
    for shadow in text_shadows.iter().rev() {
        let shadow_color = shadow.color.unwrap_or_else(|| {
            AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 255) // default: black
        });
        // The offset and the blur are CSS px and `x`/`y` are physical: scale
        // them like every other length on its way to the painter (#409).
        let sx = x + shadow.offset_x as f64 * scale;
        let sy = y + shadow.offset_y as f64 * scale;
        // A straight decoration's shadow is the text's decoration, snapped
        // where the text's is, moved by the offset (#2373).
        let snap = DECORATION_SNAP_SHIFT.replace(sy - y);
        super::text_shadow::render_text_shadow_pass(
            painter,
            text,
            sx,
            sy,
            shadow_color,
            shadow.blur_radius.max(0.0) as f64 * scale,
            css_transform,
            scale,
            mask,
            wavy,
        );
        DECORATION_SNAP_SHIFT.set(snap);
    }
}

thread_local! {
    /// How far below the text's own place the pass being drawn is, in device
    /// px: a text shadow's vertical offset while its pass draws, else 0.
    /// [`decoration_rows`] snaps a decoration where the text's own would
    /// snap, so a hard shadow's underline is the text's moved by the offset,
    /// as Chrome draws a shadow of the snapped line (#2373).
    static DECORATION_SNAP_SHIFT: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}
