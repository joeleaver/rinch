//! Painting a box's children: a stacking context's sequence, or a plain
//! box's in-flow run.
//!
//! [`paint_children_with_stacking`] is on the paint recursion's path once per
//! level of the tree, so it is a spine: the two kinds of child list are
//! painted by helpers of their own, and only the one taken is on the stack
//! while the levels below are drawn (#3177).

use super::*;

/// Paint the children of `node_id`, front to back, and `own`, the lines
/// `node_id` draws itself.
///
/// The lines go under the children, except those of a stacking context's
/// negative layer: a `z-index: -1` box is over its context's background and
/// under its text (CSS 2.1 Appendix E, #3982). `None` for a node that draws no
/// content of its own here.
///
/// A stacking-context root (and the body, which is one by fiat) paints the
/// sequence [`stacking_paint_order`] gives it — CSS 2.1 Appendix E order, with
/// descendant stacking contexts and positioned `z-index: auto` boxes hoisted out
/// of their parents and sorted in among each other.
///
/// Any other node paints only the children that were *not* hoisted, in tree
/// order; an ancestor stacking context has the rest. [`paints_at_stacking_root`]
/// is the one predicate that decides which is which, and hit testing asks it the
/// same question so that what is on top is also what is tapped.
///
/// An entry hoisted past a clipping ancestor carries that ancestor's clip in
/// its [`clip chain`](crate::stacking::PaintOrder::clips_for) — pushed here,
/// around the entry, because `overflow` no longer creates a stacking context
/// and the bracket `paint_node` would have opened for it is not on the
/// painter's stack any more (#324). The clips are in this root's own space,
/// like the offsets, so they all go under `node_transform` with no per-clip
/// composition.
///
/// Consecutive entries that share a chain share one push. That is not a
/// heuristic: identical [`ClipSpan`]s name the same
/// clips, so leaving them on the stack across the run is exactly what pushing
/// and popping each time would do — and the run is the common shape, since the
/// rows of one scroller are contiguous in tree order and usually all at `z: 0`.
/// It matters because every push costs `TinySkiaPainter` a mask fill and an
/// intersection with the enclosing mask over the clip's bounds. (It used to
/// cost a freshly allocated full-surface `Mask` as well; the painter pools its
/// masks now, but a push is still not free.)
///
/// Entries whose chains differ still share their outer clips: only the part
/// after the common prefix is popped and pushed. On vello every clip layer
/// allocates tiles over its whole bounds, so re-pushing a window-sized outer
/// clip for each positioned box is what overflows its fixed tile buffer.
/// Entries with no prefix to share, rows of two panes whose `z-index`es
/// alternate, are brought together where their clips share no pixel
/// ([`PaintOrder::grouped_by_clip`](crate::stacking::PaintOrder::grouped_by_clip)).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_children_with_stacking(
    tree: &NodeTree,
    node_id: RawNodeId,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    node_transform: Affine,
    own: Option<OwnContent>,
) {
    let Some(node) = tree.get(node_id) else {
        return;
    };
    let stacks = node_id == tree.body_id || node.creates_stacking_context();
    // A box with nothing in its box tree has nothing to sequence. Building an
    // empty paint order for every leaf stacking context — a positioned
    // `z-index` badge in each row of a list — was one `stacking_paint_order`
    // per badge per frame (#1719).
    let childless = crate::RinchDocument::box_tree_children(&tree.nodes, node_id).is_empty();
    let own = match own {
        Some(own) if childless || !stacks => {
            own(painter, font_cx, layout_cx);
            None
        }
        own => own,
    };
    if childless {
        return;
    }

    // A transformed or filtered box is the containing block of its fixed
    // descendants: every clip open now — its own bracket, pushed by the caller
    // before this, and everything above it — stays on around them (#549).
    let _floor = clips_fixed_descendants(node).then(FixedFloor::here);

    if stacks {
        paint_stacking_children(
            tree,
            node_id,
            node,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            node_transform,
            own,
        );
    } else {
        paint_flow_children(
            tree,
            node_id,
            node,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            node_transform,
        );
    }
}

/// What a node draws itself among its children, in
/// [`paint_children_with_stacking`]: its lines.
pub(super) type OwnContent<'a> = text::UnderText<'a>;

/// A stacking context's children: the sequence [`stacking_paint_order`]
/// gives it, with its `own` lines after the negative entries, and the clip
/// chains and deferred scrollbars between entries.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn paint_stacking_children(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    node_transform: Affine,
    mut own: Option<OwnContent>,
) {
    let order = stacking_paint_order(tree, node_id, scale, offset_x, offset_y);
    let _deferred = DeferredBarsScope::enter(&order.bars);
    let mut open = ClipSpan::EMPTY;
    let mut bars = order.bars.iter().peekable();
    let grouped = if SNAPSHOT_PAINT.get() {
        None
    } else {
        order.grouped_by_clip(node_transform)
    };
    // The in-flow entries (step 2 of the sequence) are the root's
    // in-flow run: painted in Appendix E phases, all of them in each
    // pass, where a child reaches into an earlier one (#2276).
    let split = phases::current() == Phase::All && phases::splits(tree, node);
    let mut run_painted = false;
    let below_content = order.below_content();
    let held =
        below_content > 0 && hold_highlights_up_front(tree, node_id, &order, scale, node_transform);
    // One step past the entries, for the lines of a root with nothing but
    // negative ones.
    for position in 0..=order.len() {
        if position == below_content
            && let Some(own) = own.take()
        {
            // Under the root's own bracket alone, as they are drawn when
            // nothing is below them.
            switch_clip_chain(&order, ClipSpan::EMPTY, &mut open, painter, node_transform);
            // A backdrop's paint stops at its element, which one of the
            // negative entries may hold.
            if !(tree.paint_features.backdrop_filters && backdrop::stopped()) {
                own(painter, font_cx, layout_cx);
            }
        }
        if position == order.len() {
            break;
        }
        let index = grouped.as_ref().map_or(position, |g| g[position] as usize);
        let entry = &order[index];
        if split && entry.kind == crate::stacking::PaintKind::InFlow {
            if !run_painted {
                run_painted = true;
                for pass in Phase::SPLIT {
                    for position in 0..order.len() {
                        let index = grouped.as_ref().map_or(position, |g| g[position] as usize);
                        let entry = &order[index];
                        if entry.kind != crate::stacking::PaintKind::InFlow
                            || (held && is_held_highlight(tree, entry.node_id))
                        {
                            continue;
                        }
                        let Some(phase) = tree
                            .get(entry.node_id)
                            .and_then(|c| phases::child_phase(pass, c))
                        else {
                            continue;
                        };
                        paint_sequence_entry(
                            tree,
                            node_id,
                            &order,
                            entry,
                            &mut open,
                            painter,
                            scale,
                            font_cx,
                            layout_cx,
                            node_transform,
                            phase,
                        );
                    }
                }
            }
        } else if !(held && is_held_highlight(tree, entry.node_id)) {
            paint_sequence_entry(
                tree,
                node_id,
                &order,
                entry,
                &mut open,
                painter,
                scale,
                font_cx,
                layout_cx,
                node_transform,
                Phase::All,
            );
        }
        // The bars of the scrollers whose last contained entry this was,
        // under the clips the scroller itself is drawn under (#1717).
        // Grouping keeps every entry up to `after` ahead of it, so this is
        // that entry's position whichever entry fills it.
        while let Some(bar) = bars.next_if(|b| b.after == position) {
            switch_clip_chain(&order, bar.clips, &mut open, painter, node_transform);
            if let Some(owner) = tree.get(bar.node_id)
                && !matches!(
                    owner.computed_style.visibility,
                    VisibilityValue::Hidden | VisibilityValue::Collapse
                )
                // Culled as the scroller's own `paint_node` is: a scroller
                // outside the window, the damage or the clips just
                // switched to draws no bar (its thumb used to be filled
                // whatever the cull, one per scroller in the document).
                && {
                    let r = node_transform.transform_rect_bbox(Rect::new(
                        bar.origin_x,
                        bar.origin_y,
                        bar.origin_x + owner.layout.width as f64 * scale,
                        bar.origin_y + owner.layout.height as f64 * scale,
                    ));
                    intersects_dirty_region(r.x0, r.y0, r.width(), r.height())
                }
            {
                tree.perf
                    .bump(crate::perf::Counter::DeferredScrollbarsPainted);
                paint_scrollbars(
                    tree,
                    bar.node_id,
                    painter,
                    scale,
                    bar.origin_x,
                    bar.origin_y,
                    node_transform,
                );
            }
        }
    }
    for _ in 0..open.len() {
        painter.pop_layer();
    }
    flush_held_highlights(tree, node_id, painter, font_cx, layout_cx);
}

/// A plain box's children: the in-flow members not hoisted to a stacking
/// context and not drawn by its IFC, in tree order.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn paint_flow_children(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    node_transform: Affine,
) {
    // The **box** tree, not the element tree (#566): an inline run is drawn
    // by the anonymous block box that lays it out, and that box is not in
    // `children`. Walking `children` here paints nothing for the run at all
    // — the line is drawn from `text_layout` on the box itself.
    //
    // A run painted whole walks once, in this box's own phase; one whose
    // children reach into each other walks three times, one per
    // Appendix E phase (#2276, [`phases`]). Whether they do is asked of
    // the members this frame draws — the ones the cull keeps — and is
    // the layout's memoised answer when one was worked out: two members
    // outside the damage cannot change a pixel inside it.
    let (members, drawn, phase, split) = flow_members(
        tree,
        node_id,
        node,
        scale,
        offset_x,
        offset_y,
        node_transform,
    );
    let passes: &[Phase] = if split {
        &Phase::SPLIT
    } else {
        std::slice::from_ref(&phase)
    };
    for &pass in passes {
        for i in 0..drawn {
            let child_id = members.get(i);
            let Some(child) = tree.get_live(child_id) else {
                continue;
            };
            let Some(child_phase) = phases::child_phase(pass, child) else {
                continue;
            };
            phases::request(child_phase);
            paint_node(
                tree,
                child_id,
                painter,
                scale,
                offset_x,
                offset_y,
                font_cx,
                layout_cx,
                node_transform,
            );
        }
    }
}

/// The members of [`paint_flow_children`]'s run that this frame draws (the
/// ones the cull keeps), how many, the phase the run is drawn in, and whether
/// it is split into Appendix E's three passes. Out of line, so the walk's
/// locals are not on the stack while the members are drawn.
#[inline(never)]
fn flow_members(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    node_transform: Affine,
) -> (phases::Members, usize, Phase, bool) {
    // Content already drawn as inline boxes, via `paint_inline_layout`:
    // painting it again as a box would double it. See `drawn_by_its_ifc`.
    let already_drawn_inline = |child: &Node, _kind: PaintKind| drawn_by_its_ifc(tree, child);
    let phase = phases::current();
    let members = phases::Members::begin();
    let mut in_run = 0usize;
    for &child_id in crate::RinchDocument::box_tree_children(&tree.nodes, node_id).iter() {
        let Some(child) = tree.get_live(child_id) else {
            continue;
        };
        if paints_at_stacking_root(child) || already_drawn_inline(child, PaintKind::InFlow) {
            continue;
        }
        in_run += 1;
        if phases::child_phase(phase, child).is_none()
            || paints_nothing_without_visit(
                tree,
                child_id,
                scale,
                offset_x,
                offset_y,
                node_transform,
            )
        {
            continue;
        }
        members.push(child_id);
    }
    let drawn = members.len();
    let split = phase == Phase::All
        && drawn > 1
        && match phases::memoised(tree, node) {
            Some(split) => split,
            None => {
                let split = phases::overlap(
                    tree,
                    (0..drawn).filter_map(|i| tree.get_live(members.get(i))),
                );
                if drawn == in_run {
                    phases::memoise(tree, node, split);
                }
                split
            }
        };
    (members, drawn, phase, split)
}
