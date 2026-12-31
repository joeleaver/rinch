//! Painting one entry of a stacking-context sequence: switching to its clip
//! chain, lifting the clips a fixed entry escapes, culling, a relative inline
//! element's layered span, and where an atomic inline is placed.

use super::*;

/// Paint one entry of a stacking-context sequence: switch the clip chain to
/// the entry's, lift the clips a `position: fixed` entry escapes, cull, and
/// descend.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_sequence_entry(
    tree: &NodeTree,
    root: RawNodeId,
    order: &crate::stacking::PaintOrder,
    entry: &crate::stacking::PaintEntry,
    open: &mut ClipSpan,
    painter: &mut dyn Painter,
    scale: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    node_transform: Affine,
    phase: Phase,
) {
    let child = tree.get(entry.node_id);
    let (mut offset_x, mut offset_y) = (entry.offset_x, entry.offset_y);
    if let Some(child) = child
        && drawn_by_its_ifc(tree, child)
    {
        // An inline element that is a layer, positioned or a stacking
        // context (#2869, #3956), is drawn here, in its place
        // among the positioned boxes, not with its IFC's lines (#2819).
        if paints_in_own_entry(child) {
            switch_clip_chain(order, entry.clips, open, painter, node_transform);
            paint_layered_span(
                tree,
                entry.node_id,
                painter,
                scale,
                entry.offset_x,
                entry.offset_y,
                font_cx,
                layout_cx,
                node_transform,
            );
            return;
        }
        // So is an atomic inline, a box placed from its IFC root's content
        // origin (#3956).
        let Some((dx, dy)) = own_entry_origin(tree, child) else {
            return;
        };
        offset_x += dx as f64 * scale;
        offset_y += dy as f64 * scale;
    }
    // A highlight is drawn with the content it highlights (#2666).
    if let Some(child) = child
        && hold_highlight(tree, root, entry, child, scale, node_transform)
    {
        return;
    }
    // An entry whose subtree provably draws nothing (a closed menu sized to
    // nothing) is skipped before its clip chain is switched to. The cull below
    // can only be asked once the chain is open, and a fixed entry's chain is
    // empty: switching to it closed every clip the entries around it share,
    // and the next entry opened them all again. The walk is clip-independent
    // and capped (`MAX_VISITS`): an entry that paints nothing paints nothing
    // under any clip. In Pimble at 4K this is 58K of a 523K-tile frame.
    // Asked only when the switch would close a clip that is open: an entry
    // under the same chain costs nothing to enter, and the walk is not free
    // over a long paragraph.
    if let Some(child) = child
        && entry.clips != *open
        && {
            let open_chain = order.clips_for_span(*open);
            shared_clip_prefix(open_chain, order.clips_for_span(entry.clips)) < open_chain.len()
        }
        && layer_bounds::paints_nothing_at_all(
            tree,
            entry.node_id,
            scale,
            offset_x + child.layout.x as f64 * scale,
            offset_y + child.layout.y as f64 * scale,
        )
    {
        return;
    }
    switch_clip_chain(order, entry.clips, open, painter, node_transform);

    // A `position: fixed` entry is hoisted no further than this root
    // (#545), but its containing block is the viewport, not this root: no clip
    // between the two applies to it — neither the bracket `paint_node` opened
    // around this sequence (#545) nor the chains and brackets of every
    // stacking context this root was itself hoisted through (#549). Take them
    // all off the painter for the length of the entry and put the very same
    // layers back after it ([`LiftedClips`]); what stays is everything open
    // when paint entered a box that *does* contain a fixed descendant
    // ([`FIXED_FLOOR`]). And paint it under the body's transform, which is the
    // space its `layout` coordinates and
    // `compute_absolute_position_and_transform` both already use.
    //
    // `open` is necessarily `EMPTY` here — a fixed entry's own chain is
    // empty (`Collector::span`), so the switch above has just popped
    // whatever the previous entry left open.
    // One whose containing block is a transformed ancestor (`box_position`
    // reads `absolute`, #1372) is painted in this root's bracket and
    // transform, as an absolute entry is.
    let escapes_root = child.is_some_and(|c| c.box_position() == PositionValue::Fixed);
    let (entry_transform, lifted) = if escapes_root {
        debug_assert!(
            open.is_empty(),
            "a fixed entry's clip chain is empty, so nothing may be open over the root's bracket"
        );
        let body_transform = body_paint_transform(tree, scale);
        // Culled before the lift, which on a painter that pops the clips it
        // lifts (Vello's route) re-pushes every one, and which cost a closed
        // `Popover` (`opacity: 0`) under a few rounded scrollers a quarter of
        // the frame on the software painter before it lifted in place
        // (#2057's review). The cull ignores the clips the lift would take
        // off, which is the side it may err on.
        if child.is_some_and(fixed_box_draws_nothing)
            || fixed_entry_is_outside(tree, entry, scale, body_transform)
        {
            return;
        }
        (body_transform, Some(LiftedClips::lift(painter)))
    } else if let Some(cb) = child
        .and_then(|c| absolute_containing_block_above(tree, root, c))
        .filter(|_| !absolute_lift_would_trap_a_fixed_box(tree, painter, entry.node_id))
    {
        // An absolute entry whose containing block is above this root
        // escapes the clips between the two (#2815): this root's bracket and
        // the chains it was hoisted past, as far down as its containing
        // block's descendants' clips go. Lifted before the cull below, which
        // then reads what the entry paints under.
        (
            node_transform,
            LiftedClips::lift_absolute(painter, tree, cb),
        )
    } else {
        (node_transform, None)
    };

    // Asked here, after the entry's chain is pushed (and an absolute
    // entry's escaped clips lifted), so the cull it reads is the one the
    // entry would paint under (#910). A lifted fixed entry is never asked —
    // the helper answers `false` for one. A stacking-context entry is
    // (#1719): a list whose rows are stacking contexts entered every row to
    // cull it on arrival.
    if !escapes_root
        && paints_nothing_without_visit(
            tree,
            entry.node_id,
            scale,
            offset_x,
            offset_y,
            entry_transform,
        )
    {
        if let Some(lifted) = lifted {
            lifted.restore(painter);
        }
        return;
    }

    phases::request(phase);
    paint_node(
        tree,
        entry.node_id,
        painter,
        scale,
        offset_x,
        offset_y,
        font_cx,
        layout_cx,
        entry_transform,
    );

    if let Some(lifted) = lifted {
        lifted.restore(painter);
    }
}

/// Where atomic inline `child`, which its IFC draws ([`drawn_by_its_ifc`]),
/// is placed from in its entry of the sequence, past the entry's offset: its
/// IFC root's content origin. `None` when its entry draws nothing: its line
/// draws it (a snapshot, [`text::atomic_paints_in_own_entry`]), or it is past
/// a `text-overflow` cut, which hides it whole.
#[inline(never)]
fn own_entry_origin(tree: &NodeTree, child: &Node) -> Option<(f32, f32)> {
    if !text::atomic_paints_in_own_entry(tree, child) {
        return None;
    }
    let root = child.ifc_root.and_then(|r| tree.get_live(r))?;
    let cut = root.text_layout.as_ref()?.ellipsis.as_deref();
    (!cut.is_some_and(|c| c.hidden_boxes.contains(&child.id)))
        .then(|| ifc_root_content_origin(root))
}

/// Paint `span_id`, a positioned inline element or a static one that is a
/// stacking context ([`paints_in_own_entry`], #2869), as its entry
/// of a stacking sequence (#2819), through its `filter` when it has one:
/// its IFC root's backgrounds, borders, text, decorations and atomic inlines
/// that belong to it ([`InlineScope::Span`]) and, when it is a stacking
/// context itself (a `z-index`, an `opacity`), the entries of its own
/// sequence — the layered spans and layered atomic inlines inside it: over
/// those lines, or under all of them when negative (#3982).
///
/// `offset_x`/`offset_y` is the entry's: the span's parent's origin, which is
/// the IFC root's scrolled border-box origin, since a flowed inline element's
/// `layout` is zeroed and the walk from the root to it adds nothing else.
#[allow(clippy::too_many_arguments)]
fn paint_layered_span(
    tree: &NodeTree,
    span_id: RawNodeId,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    transform: Affine,
) {
    let Some(span) = tree.get(span_id) else {
        return;
    };
    let Some(root_id) = span.ifc_root else {
        return;
    };
    drawn_text::ensure_drawn_somewhere(tree, root_id);
    let Some(root) = tree.get_live(root_id) else {
        return;
    };
    let Some(inline_layout) = root.text_layout.as_ref() else {
        return;
    };
    if span.computed_style.opacity <= 0.0 || skips_hidden_subtree(tree, span) {
        return;
    }
    let (off_x, off_y) = ifc_root_content_origin(root);
    let content_x = offset_x + off_x as f64 * scale;
    let content_y = offset_y + off_y as f64 * scale;
    // A `filter` (#2869): all of the span, every line's fragment, drawn
    // through one offscreen raster the list is applied to, which paints the
    // span again through here.
    #[cfg(feature = "filter-raster")]
    if !span.computed_style.filter.is_empty()
        && !span.computed_style.filter.iter().all(|f| f.is_identity())
        && !filter::is_filtering(span_id)
        && let Some(extent) = text::layered_span_extent(
            tree,
            inline_layout,
            span_id,
            span.computed_style.font_size as f64,
            scale,
            tree.paint_features.inline_outlines,
        )
    {
        filter::paint_filtered_span(
            tree,
            span_id,
            &span.computed_style.filter,
            span.computed_style.opacity,
            painter,
            scale,
            transform,
            extent + peniko::kurbo::Vec2::new(content_x, content_y),
            &mut |p| {
                paint_layered_span(
                    tree, span_id, p, scale, offset_x, offset_y, font_cx, layout_cx, transform,
                )
            },
        );
        return;
    }
    // `opacity` makes the span a stacking context, composited as one group.
    // Its extent is its lines', which no box records: the layer is unbounded,
    // as a box whose extent is unknown gets.
    let opacity = filter::own_opacity(span_id, span.computed_style.opacity);
    let group = (opacity < 1.0).then(|| {
        GroupLayer::push(
            tree,
            span_id,
            span,
            painter,
            opacity,
            transform,
            &PaintShape::from(layer_bounds::UNBOUNDED),
        )
    });
    let root_hidden = matches!(
        root.computed_style.visibility,
        VisibilityValue::Hidden | VisibilityValue::Collapse
    );
    // The root drew its highlights (the read-only selection, the editor's
    // held boxes) before this entry, so the span's background now covers
    // them: drawn again over it, clipped to it, and under the span's text,
    // as Chrome draws a selection over a relative span's background.
    let mut under_text = |painter: &mut dyn Painter,
                          font_cx: &mut parley::FontContext,
                          layout_cx: &mut parley::LayoutContext<Brush>| {
        let Some(path) = layered_background_path(tree, inline_layout, scale, root.id, span_id)
        else {
            return;
        };
        let replay: Vec<HeldHighlight> = PAINTED_HIGHLIGHTS.with(|h| {
            h.borrow()
                .iter()
                .filter(|e| e.owner == root.id)
                .copied()
                .collect()
        });
        let selected = !root_hidden && !read_only_selection(root).is_empty();
        if replay.is_empty() && !selected {
            return;
        }
        let clip_transform = transform * Affine::translate((content_x, content_y));
        painter.push_clip(Fill::NonZero, clip_transform, &PaintShape::BezPath(path));
        if selected {
            paint_text_selection_highlight(root, painter, scale, content_x, content_y, transform);
        }
        for e in replay {
            paint_node(
                tree,
                e.overlay,
                painter,
                e.scale,
                e.offset_x,
                e.offset_y,
                font_cx,
                layout_cx,
                e.transform,
            );
        }
        painter.pop_layer();
    };
    // Its lines: backgrounds, text and all that is on them.
    let mut lines = |painter: &mut dyn Painter,
                     font_cx: &mut parley::FontContext,
                     layout_cx: &mut parley::LayoutContext<Brush>| {
        paint_inline_layout(
            tree,
            painter,
            scale,
            content_x,
            content_y,
            inline_layout,
            font_cx,
            layout_cx,
            root.computed_style.text_shadow.as_slice(),
            transform,
            root,
            root_hidden,
            Some(&mut under_text),
            Some(span_id),
        );
    };
    if span.creates_stacking_context() {
        paint_children_with_stacking(
            tree,
            span_id,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            transform,
            Some(&mut lines),
        );
    } else {
        lines(painter, font_cx, layout_cx);
    }
    if let Some(group) = group {
        group.pop(painter);
    }
}

/// Whether nothing a `position: fixed` entry paints reaches the dirty region
/// or the render target: [`paints_nothing_without_visit`] for the one entry
/// it answers `false` for, asked before [`LiftedClips::lift`] and so against
/// the region alone — not the clips the lift is about to pop, which the
/// fixed box escapes.
fn fixed_entry_is_outside(
    tree: &NodeTree,
    entry: &crate::stacking::PaintEntry,
    scale: f64,
    body_transform: Affine,
) -> bool {
    let Some(node) = tree.get(entry.node_id) else {
        return false;
    };
    let x = entry.offset_x + node.layout.x as f64 * scale;
    let y = entry.offset_y + node.layout.y as f64 * scale;
    let node_transform = compose_node_transform(node, x, y, scale, body_transform);
    subtree_is_entirely_outside(tree, entry.node_id, scale, x, y, node_transform, |r| {
        intersects_dirty_region_unclipped(r.x0, r.y0, r.width(), r.height())
    })
}

/// Make `span` the clip chain open on `painter`, `open` being the one open now.
///
/// Keep the outer clips the two chains share open and change only what
/// differs. Popping and pushing the whole chain for every entry pushed
/// hundreds of window-sized clip layers a frame in an app with many positioned
/// boxes under a few full-size clipping ancestors, which overflowed vello's
/// tile buffer: the frame was dropped, and a transparent window went blank as
/// soon as a resize made a fresh texture.
pub(super) fn switch_clip_chain(
    order: &crate::stacking::PaintOrder,
    span: ClipSpan,
    open: &mut ClipSpan,
    painter: &mut dyn Painter,
    node_transform: Affine,
) {
    if span == *open {
        return;
    }
    let open_chain = order.clips_for_span(*open);
    let new_chain = order.clips_for_span(span);
    let shared = shared_clip_prefix(open_chain, new_chain);
    for _ in shared..open_chain.len() {
        painter.pop_layer();
    }
    *open = span;
    for clip in &new_chain[shared..] {
        let shape: PaintShape = clip.radii.shape(clip.rect);
        push_box_clip(painter, clip.owner, node_transform, &shape);
    }
}
