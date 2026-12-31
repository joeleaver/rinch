//! A box with no area: `display: contents`, or a zero width or height.
//! It draws nothing of its own, but its children and its text may still be
//! drawn (#142).

use super::*;

/// [`paint_node_unmasked`]'s branch for a box with a zero width or height.
///
/// Out of line: `paint_node_unmasked` is on the paint recursion's path once
/// per level of the tree, and this branch's locals made its frame larger for
/// every level, degenerate or not (#3177). This function is on the path too,
/// for each degenerate level (a chain of `display: contents` boxes), so it
/// keeps only the call into the children; a real box collapsed to zero is
/// [`paint_zero_box`] (#3554).
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_degenerate_box(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    phase: Phase,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    parent_transform: Affine,
) {
    let layout = &node.layout;
    if node.computed_style.display == DisplayValue::Contents {
        // display:contents has no box, so it never forms a SC itself and
        // has no transform box — its children are laid out in the
        // grandparent's coordinate space, so recurse with the parent's
        // offsets and transform unchanged.
        //
        // Use full stacking-context-aware painting so that SC children
        // (e.g. z-indexed absolute children) are properly collected and
        // painted in z-index order, rather than being skipped.
        paint_children_with_stacking(
            tree,
            node_id,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            parent_transform,
            None,
        );
    } else if (layout.width == 0.0) != (layout.height == 0.0) || zero_box_paints_children(node) {
        paint_zero_box(
            tree,
            node_id,
            node,
            painter,
            scale,
            phase,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            parent_transform,
        );
    }
}

/// [`paint_degenerate_box`] for a real box collapsed to zero whose children
/// may still paint.
///
/// On the paint recursion's path for each such level, so it keeps only what
/// is live across the call into the children: the box is opened by
/// [`open_zero_box`] and its own inline content drawn by
/// [`paint_zero_box_text`], both out of line (#3554).
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn paint_zero_box(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    phase: Phase,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    parent_transform: Affine,
) {
    let Some(ZeroBox {
        x,
        y,
        node_transform,
        group,
        clipped,
    }) = open_zero_box(
        tree,
        node_id,
        node,
        painter,
        scale,
        offset_x,
        offset_y,
        parent_transform,
    )
    else {
        return;
    };
    let scroll_x = node.scroll_offset.0 * scale;
    let scroll_y = node.scroll_offset.1 * scale;
    // An IFC root's own inline content — its text and its atomic
    // inlines (an unpositioned `inline-block` marker) — overflows a
    // degenerate box too, as in Chrome 155. `paint_children_with_stacking`
    // skips every child its IFC draws, so it is drawn here, as the
    // generic arm draws it.
    paint_children_with_stacking(
        tree,
        node_id,
        painter,
        scale,
        x - scroll_x,
        y - scroll_y,
        font_cx,
        layout_cx,
        node_transform,
        Some(&mut |painter, font_cx, layout_cx| {
            if phase.draws_content() {
                paint_zero_box_text(
                    tree,
                    node_id,
                    node,
                    painter,
                    scale,
                    x - scroll_x,
                    y - scroll_y,
                    font_cx,
                    layout_cx,
                    node_transform,
                );
            }
        }),
    );

    if clipped {
        painter.pop_layer();
    }

    if let Some(group) = group {
        group.pop(painter);
    }
}

/// A box [`open_zero_box`] opened: where it is, and what to close.
struct ZeroBox {
    x: f64,
    y: f64,
    node_transform: Affine,
    /// Its `opacity` group, if it has one.
    group: Option<GroupLayer>,
    /// Whether its own clip was pushed.
    clipped: bool,
}

/// Opens [`paint_zero_box`]'s box: its place, its transform, its `opacity`
/// group and its clip. `None` when nothing of the subtree can be seen.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn open_zero_box(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    parent_transform: Affine,
) -> Option<ZeroBox> {
    let layout = &node.layout;
    // A real box collapsed to zero in one dimension (e.g. an
    // auto-height container with only absolutely-positioned children)
    // may still have overflowing children that need painting. Unlike
    // display:contents it keeps its own origin, transform, and
    // opacity — only the degenerate background/border fill is
    // skipped (#142).
    //
    // So does a box collapsed in **both** (#1696): CSS paints a box's
    // overflowing content whatever its own size, and a `0x0` stacking
    // context (the editor's overlay slot, `position: absolute; width: 0;
    // height: 0; z-index: 2`) owns every descendant in its sequence —
    // nothing hoists them out, so returning here drew none of them.
    // `display: none` (also `0x0`) returned above, by its `display`.
    //
    // A `0x0` box that clips on both axes clips to nothing: its own
    // inline content and every in-flow descendant are cut away whole,
    // so the subtree is not walked at all (a clipped wrapper around 500
    // rows otherwise cost 500 visits that drew nothing). The one thing
    // such a walk could draw is a descendant this box's clip does not
    // reach, which only a stacking context paints here — see
    // [`zero_clip_hides_subtree`].
    if layout.width == 0.0 && layout.height == 0.0 && zero_clip_hides_subtree(tree, node_id) {
        return None;
    }
    let x = offset_x + layout.x as f64 * scale;
    let y = offset_y + layout.y as f64 * scale;
    let node_transform = compose_node_transform(node, x, y, scale, parent_transform);

    let opacity = filter::own_opacity(node_id, node.computed_style.opacity);
    // The element's own rect is zero-area and Vello clips a layer
    // to its bounds shape, which would blank the subtree. The
    // subtree's own extent is the right answer here as it is
    // everywhere else; `opacity_layer_shape` gives a subtree that
    // draws nothing an empty rect, and falls back to the
    // conservative `UNBOUNDED` this branch used to pass whenever it
    // cannot work one out (card K36). Opened under the clips a fixed
    // descendant escapes ([`GroupLayer`], #549).
    let group = (opacity < 1.0).then(|| {
        let bounds = opacity_layer_shape(tree, node_id, scale, x, y);
        GroupLayer::push(
            tree,
            node_id,
            node,
            painter,
            opacity,
            node_transform,
            &bounds,
        )
    });

    // Card K51. #142's fix (above) answers "does this node still need
    // to paint its children" and never asks what its `overflow` is —
    // which was fine for the case it was written for, an *unclipped*
    // auto-height wrapper whose only content is absolutely positioned
    // and already escaping it. The same zero-in-one-dimension shape
    // also describes a card J1 group closed to `height: 0` on purpose,
    // whose wrapper carries `overflow: hidden` precisely so its real,
    // in-flow rows stop being seen — and every ordinary place this file
    // turns `overflow: hidden` into a clip lives below the early
    // `return` this branch takes, so it never ran for a node whose own
    // layout box was degenerate. The rows kept painting at full size,
    // in their old on-screen position, for exactly as long as the
    // wrapper's height said not to: always, since nothing here ever
    // asked. Pushing the clip this node's own `overflow` already asks
    // for — its own (zero-area) rect — before painting children keeps
    // #142's case exactly as it was: an absolutely-positioned escapee
    // is never inside an ancestor clip that doesn't exist. It only
    // starts clipping the case #142 didn't have in front of it.
    //
    // Both halves of that come from [`clip::clip_shape`], the way the
    // full-size bracket below does, because this is an *eighth* clip
    // site and #324 stage A landed to stop there being eight answers.
    // An earlier draft of this hunk spelled the predicate as
    // `overflow_y` against `Hidden | Scroll | Auto` — one of the four
    // spellings stage A deleted, and the one that misses
    // `overflow: clip`. The radii come back and are dropped rather
    // than pushed as a `RoundedRect`, and the reason is the *clamp*,
    // not the resolution. Measured, because the obvious argument is
    // false: `LengthPercentageValue::resolve` ignores the basis for a
    // `Length`, so `border-radius: 10px` resolves to 10 on a `height: 0`
    // box. What makes the two shapes identical anyway is the overlap
    // rule (#977): [`clip::border_radii`] scales every radius by the
    // side lengths over the radii along them, which is `0` for a
    // zero-height box, so both spellings arrive at square corners.
    //
    // #536 (the clip is the padding box, not the border box) cannot
    // interact here either: `padding_box_insets` clamps each border
    // width to the box's own (zero) size, so a collapsed box carrying
    // a `border-width` still gets the same zero-area clip this branch
    // has always pushed.
    //
    // A `position: fixed` entry of this root's sequence lifts this
    // bracket off the painter and puts it back (#545, #549); it finds
    // it on the stack `ClipTrackingPainter` mirrors, so nothing here
    // has to hand the shape down.
    let root_clip: Option<PaintShape> =
        clip_shape(node, scale, x, y).map(|(clip_rect, _radii)| clip_rect.into());
    if let Some(shape) = &root_clip {
        push_box_clip(painter, node_id, node_transform, shape);
    }
    Some(ZeroBox {
        x,
        y,
        node_transform,
        group,
        clipped: root_clip.is_some(),
    })
}

/// [`paint_zero_box`]'s own inline content, at its scrolled origin `(x, y)`.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn paint_zero_box_text(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    x: f64,
    y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    node_transform: Affine,
) {
    // Its glyphs, shaped again if they were evicted.
    drawn_text::ensure_drawn_somewhere(tree, node_id);
    let Some(inline_layout) = node.text_layout.as_ref() else {
        return;
    };
    let (off_x, off_y) = ifc_root_content_origin(node);
    let visible = !matches!(
        node.computed_style.visibility,
        VisibilityValue::Hidden | VisibilityValue::Collapse
    );
    paint_inline_layout(
        tree,
        painter,
        scale,
        x + off_x as f64 * scale,
        y + off_y as f64 * scale,
        inline_layout,
        font_cx,
        layout_cx,
        node.computed_style.text_shadow.as_slice(),
        node_transform,
        node,
        !visible,
        Some(&mut |painter: &mut dyn Painter,
                   font_cx: &mut parley::FontContext,
                   layout_cx: &mut parley::LayoutContext<Brush>| {
            // The read-only selection, under the text a zero-height block
            // still shows (#3867); `x` and `y` are scrolled already.
            if visible {
                contenteditable::paint_text_selection_highlight(
                    node,
                    painter,
                    scale,
                    x + off_x as f64 * scale,
                    y + off_y as f64 * scale,
                    node_transform,
                );
            }
            paint_held_highlights(tree, node_id, painter, font_cx, layout_cx)
        }),
        None,
    );
}
