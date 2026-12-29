//! The damage walk: every paint-dirty or removed node's rects, now and as last
//! painted, grown by the reach of the subtree it paints (see
//! [`compute_dirty_region`] for what it measures and why).

use super::*;
use crate::node::PaintedEffects;

pub(super) fn compute_damage_impl(
    tree: &NodeTree,
    scale: f64,
    viewport_w: f64,
    viewport_h: f64,
    max_rects: usize,
    mut by_node: Option<&mut Vec<NodeDamage>>,
) -> DamageRegion {
    let mut region = DamageRegion::with_max_rects(viewport_w, viewport_h, max_rects);
    if tree.damage.paint_dirty_nodes.is_empty() {
        return region;
    }
    // The rects the node being measured names, and the node that paints
    // them, when attributing.
    let named_rects: RefCell<Vec<Rect>> = RefCell::new(Vec::new());
    let located: Cell<Option<RawNodeId>> = Cell::new(None);
    let attributing = by_node.is_some();

    let margin = 4.0; // pixels margin for anti-aliasing
    // Whether the node being measured has named any rect yet. A paint-dirty
    // node that names none is not "nothing changed": see the fallback at the
    // end of the loop.
    let named = Cell::new(false);
    // How far the raster filters above the node being measured spread its
    // change (#2719, [`filter::ancestor_reach`]): every rect it names, and
    // the clip it is cut to, are grown by it. `0` with no such filter.
    let spread = Cell::new(0.0_f64);
    // `clip`: what the rect's node is clipped to (`clip_chain_bounds`, #909).
    // A rect clipped away entirely still counts as *named* — the node said
    // where it paints, and it paints nowhere visible — so the owner fallback
    // below does not stand in for it with a box the clip was cutting away.
    let mut add = |r: Rect, clip: Option<Rect>| -> bool {
        if r.width() > 0.0 && r.height() > 0.0 {
            named.set(true);
        }
        let m = margin + spread.get();
        let r = Rect::new(r.x0 - m, r.y0 - m, r.x1 + m, r.y1 + m);
        let clip = clip.map(|c| c.inflate(spread.get(), spread.get()));
        let r = match clip {
            // Tested before `add` snaps it: an empty intersection at a
            // fractional edge would snap out to a 1px sliver.
            Some(c) => match r.intersect(c) {
                r if r.width() > 0.0 && r.height() > 0.0 => r,
                _ => return false,
            },
            None => r,
        };
        if attributing {
            named_rects.borrow_mut().push(r);
        }
        region.add(r)
    };

    // The boxes with a paint-dirty node (or a removed subtree's parent)
    // under them, built the first time a moved box asks: such a box's
    // recorded subtree reach describes its old subtree only (#2222).
    // Sorted, for a binary search: a reflow's moved rows share a parent, so
    // the list is a handful of ids however many rows moved, and hashing each
    // row was most of what the check cost.
    let dirty_ancestors: std::cell::OnceCell<Vec<RawNodeId>> = std::cell::OnceCell::new();
    let has_dirty_below = |id: RawNodeId| {
        dirty_ancestors
            .get_or_init(|| {
                let mut above = Vec::new();
                let mut last = None;
                let starts = tree
                    .damage
                    .paint_dirty_nodes
                    .iter()
                    .map(|&d| tree.get(d).and_then(|n| n.parent))
                    .chain(tree.damage.bar_check_parents.iter().map(|&p| Some(p)));
                for start in starts {
                    // A sibling of the last one: its chain is in already.
                    if start.is_none() || start == last {
                        continue;
                    }
                    last = start;
                    let mut cur = start;
                    while let Some(a) = cur {
                        above.push(a);
                        cur = tree.get(a).and_then(|n| n.parent);
                    }
                }
                above.sort_unstable();
                above.dedup();
                above
            })
            .binary_search(&id)
            .is_ok()
    };

    // Deduplicate — paint_dirty_nodes may have duplicates
    let mut seen = HashSet::new();
    for &node_id in &tree.damage.paint_dirty_nodes {
        if !seen.insert(node_id) {
            continue;
        }
        let Some(node) = tree.get(node_id) else {
            continue;
        };
        named.set(false);
        named_rects.borrow_mut().clear();
        located.set(Some(node_id));
        spread.set(filter::ancestor_reach(tree, node_id, scale));

        // SVG content (#3308): a shape or a group has no box, and its
        // `<svg>` paints it. Its ink now and as it was painted, where its
        // `<svg>` is and was, under the `<svg>`'s clip; the `<svg>` places it.
        if let Some((svg_id, now)) = svg::content_ink(&|id| tree.get_live(id), node) {
            located.set(Some(svg_id));
            let clips = (
                clip_chain_bounds(tree, svg_id, scale, false),
                clip_chain_bounds(tree, svg_id, scale, true),
            );
            let full = svg::content_damage(tree, node, svg_id, now, scale, &mut |r, painted| {
                add(r, if painted { clips.1 } else { clips.0 })
            });
            if full {
                return DamageRegion::full(viewport_w, viewport_h);
            }
            record_named(by_node.as_deref_mut(), tree, &named_rects, located.get());
            continue;
        }

        // Current position. CSS transforms displace where a node renders, so
        // use the transform-aware absolute rect — the region must cover the
        // node's visual position, not its untransformed layout rect (#143).
        let (ax, ay, transform) = compute_absolute_position_and_transform(tree, node_id, scale);
        let w = node.layout.width as f64 * scale;
        let h = node.layout.height as f64 * scale;

        let mut ink = Outsets::from_css(
            ink_outsets_in(node, tree.walks_inline_members(), |id| tree.get_live(id)),
            scale,
        );
        // A box that moved carries its whole painted subtree with it, static
        // or positioned (see the doc above, #2222). A subtree the walk cannot
        // bound answers `UNBOUNDED` and the frame repaints in full.
        // A transform that changed carries it too: a translate written frame
        // by frame by a `transform` transition moves no layout, and the box
        // stays a stacking context throughout, so neither the layout test
        // nor `reordered` below sees what its subtree painted past the box
        // (a sortable item's `::before` slot, left at the item's old place).
        // Asked only of a box with a transform of its own, now or as painted.
        let moved = node.painted.as_ref().is_some_and(|p| {
            node.prev_layout.x != node.layout.x
                || node.prev_layout.y != node.layout.y
                || ((p.transform.is_some() || node.has_applied_transform())
                    && position_and_transform_in(tree, node_id, scale, Frame::Painted).2
                        != transform)
        });
        // A box that started or stopped clipping its content since it was
        // painted: what it painted unclipped is cleared or what it paints
        // unclipped now is drawn, past its own rect (#2222). Walked with its
        // own clip left out.
        let clip_changed = node
            .painted
            .as_ref()
            .is_some_and(|p| (p.clips_x, p.clips_y) != node.clip_axes());
        // A static box that clips on both axes, now and as it was painted,
        // holds its in-flow content inside its own rect, so the walk would
        // add nothing to its own ink: skipped, which keeps a moved scroller
        // of more rows than the walk's budget from repainting the window.
        // (What escapes its clip is absolute against a box above it, which
        // the walk narrows at the clip too, #550.)
        // A box at `opacity: 0`, now and as it was painted, shows nothing of
        // its subtree in either place.
        let effects = PaintedEffects::of(node);
        let painted_effects = tree.damage.painted_effects.get(&node_id);
        let faded = |e: Option<&PaintedEffects>| e.is_some_and(|e| e.opacity <= 0.0);
        let unseen = faded(effects.as_ref()) && faded(painted_effects);
        // A box whose `opacity`, `filter` or mask changed composites its
        // whole subtree anew, wherever that reaches, while it stays a
        // stacking context and no box moves (#1395). One that does not clip
        // and whose scroll offset changed draws its content elsewhere.
        let recomposited = node.painted.is_some() && !unseen && effects.as_ref() != painted_effects;
        let shift = |e: Option<&PaintedEffects>| e.map_or((0.0, 0.0), |e| e.shift);
        let (now, then) = (shift(effects.as_ref()), shift(painted_effects));
        let shifted = Vec2::new(now.0 - then.0, now.1 - then.1) * scale;
        let walk_moved = moved
            && !unseen
            && (matches!(
                node.computed_style.position,
                PositionValue::Absolute | PositionValue::Fixed | PositionValue::Relative
            ) || node.clip_axes() != (true, true)
                || clip_changed);
        // A box whose place in the paint order changed — it started or
        // stopped being a stacking context or a positioned layer, or its
        // `z-index` moved — reorders what its subtree paints against the
        // boxes around it, wherever the subtree reaches (#1384). One compare
        // for a node whose order held.
        let reordered = reorders_subtree(node);
        // A box with a `filter` that moves pixels, now or as it was painted
        // (#2719): its whole stacking context's ink is spread by the reach,
        // so a change to the box damages the subtree's extent, grown by the
        // old reach too.
        let old_filter_reach = node.painted.as_ref().map_or(0.0, |p| p.filter_reach);
        let filtered = old_filter_reach > 0.0
            || (!node.computed_style.filter.is_empty() && node.computed_style.has_raster_filter());
        // A reordered box's place against a split surface may have changed:
        // not placed by its own start (S4).
        if attributing && (reordered || recomposited) {
            located.set(None);
        }
        // Whether the rects below are clipped as an absolute box at this
        // node would be, instead of by the node's own chain: a reordered
        // descendant that is absolute against a box above this one escapes
        // the clippers in between (and stops escaping them when this box
        // becomes a stacking context, whose entry's chain is pushed around
        // everything under it but a fixed box — #549). Clippers above that
        // containing block clip either way.
        let mut escapes = false;
        // What a box that was also resized drew, where it was.
        let mut resized_from: Option<Rect> = None;
        if (walk_moved || clip_changed || reordered || filtered || recomposited)
            && w > 0.0
            && h > 0.0
        {
            let bounds = if clip_changed {
                layer_bounds::unclipped_root_bounds(tree, node_id, scale, ax, ay)
            } else if reordered || filtered {
                opacity_layer_bounds(tree, node_id, scale, ax, ay)
            } else {
                // Only moved or recomposited: the reach its last paint
                // recorded holds where it was and where it is, while nothing
                // under it has changed (#2222). Otherwise walked, the fixed
                // descendants of a moved box left out: they do not move with
                // it, but are composited with it.
                // The reach is unsnapped; placing it adds what snapping its
                // boxes to this scale's device grid can (#2368).
                let recorded = node
                    .painted
                    .as_ref()
                    .filter(|p| !(recomposited && p.reach_omits_fixed) && shifted == Vec2::ZERO)
                    .and_then(|p| p.subtree_reach);
                match recorded {
                    Some(crate::node::SubtreeReach::Within { rect, snap_gain })
                        if !has_dirty_below(node_id) =>
                    {
                        layer_bounds::placed_subtree_reach(rect, snap_gain, scale, ax, ay)
                    }
                    _ if recomposited => {
                        layer_bounds::recomposited_subtree_bounds(tree, node_id, scale, ax, ay)
                    }
                    _ => layer_bounds::moved_subtree_bounds(tree, node_id, scale, ax, ay),
                }
            };
            if bounds == UNBOUNDED {
                return DamageRegion::full(viewport_w, viewport_h);
            }
            let old = old_filter_reach as f64 * scale;
            let bounds = bounds.inflate(old, old);
            // Where its content was, before its scroll offset changed.
            let bounds = bounds.union(bounds + shifted);
            let reach = Outsets {
                left: ax - bounds.x0,
                top: ay - bounds.y0,
                right: bounds.x1 - (ax + w),
                bottom: bounds.y1 - (ay + h),
            };
            if reordered || recomposited {
                let contains = node.establishes_abs_containing_block()
                    && node.painted.as_ref().is_some_and(|p| p.contains_abs);
                // An absolute that escapes a clipper at or below this box
                // (#550): `opacity_layer_bounds` narrowed it at that clipper,
                // so the reach above does not hold it. Repaint in full.
                let clipped_here = !contains
                    && (node.clips_overflow()
                        || node
                            .painted
                            .as_ref()
                            .is_some_and(|p| p.clips_x || p.clips_y));
                if subtree_has_partially_escaping_absolute(tree, node_id, clipped_here) {
                    return DamageRegion::full(viewport_w, viewport_h);
                }
                escapes = !contains && subtree_has_escaping_absolute(tree, node_id);
            }
            ink = ink.max(reach);
            // Resized as well: its old content reached past its old box by
            // another amount. What its last paint recorded, else what it
            // draws now, from the old box's corner.
            // A box hidden until now has no old corner: it was drawn nowhere.
            let old = &node.prev_layout;
            if (old.width != node.layout.width || old.height != node.layout.height)
                && node.painted.as_ref().is_some_and(|p| !p.hidden)
            {
                let (px, py, pt) = position_and_transform_in(tree, node_id, scale, Frame::Painted);
                let drawn = match node.painted.as_ref().and_then(|p| p.subtree_reach) {
                    Some(crate::node::SubtreeReach::Within { rect, snap_gain }) => {
                        layer_bounds::placed_subtree_reach(rect, snap_gain, scale, px, py)
                    }
                    _ => bounds + Vec2::new(px - ax, py - ay),
                };
                resized_from = Some(pt.transform_rect_bbox(drawn));
            }
        }
        // A box whose rect now and rect as painted, each grown by its ink and
        // reach, both lie off the surface names nothing visible: every rect
        // below would be clamped away. Skipped before its clip chains are
        // walked, which is most of what a reflow's off-window rows cost
        // (#2948's review). Only for a box with a rect of its own: a box-less
        // node and a split inline name other boxes' rects below.
        // The box and its snapped self (#2368), for both the off-surface test
        // and the rect added below; both ask only of a box with an area.
        let own_box = if w > 0.0 && h > 0.0 {
            pixel_snap::box_reach(ax, ay, w, h)
        } else {
            Rect::ZERO
        };
        if w > 0.0 && h > 0.0 && !node.is_split_inline() {
            let m = margin + spread.get();
            let surface = Rect::new(-m, -m, viewport_w + m, viewport_h + m);
            let off = |r: Rect| {
                r.x1 <= surface.x0 || r.y1 <= surface.y0 || r.x0 >= surface.x1 || r.y0 >= surface.y1
            };
            let now = transform.transform_rect_bbox(ink.grow(own_box));
            if off(now) && painted_rect_with(tree, node_id, scale, ink).is_none_or(off) {
                continue;
            }
        }
        let clip_of = |id: RawNodeId, painted: bool| {
            if escapes {
                clip_chain_walk(tree, id, scale, painted, true, &mut 0)
            } else {
                clip_chain_bounds(tree, id, scale, painted)
            }
        };
        let clip_now = |id: RawNodeId| clip_of(id, false);
        let clip_then = |id: RawNodeId| clip_of(id, true);

        if w > 0.0
            && h > 0.0
            && add(
                transform.transform_rect_bbox(ink.grow(own_box)),
                clip_now(node_id),
            )
        {
            return DamageRegion::full(viewport_w, viewport_h);
        }

        // A split inline's (#513) own text is drawn by the boxes around its
        // fragments, which belong to its container: neither its own rect nor
        // an `ifc_root` of its own names them. A change that reaches only how
        // that text paints — a colour frame, which re-shapes nothing (#679) —
        // damages each of those boxes, found as its text children's roots.
        if node.is_split_inline() {
            located.set(None);
            for &child in &node.children {
                let Some(root_id) = tree
                    .get(child)
                    .filter(|c| matches!(c.kind, crate::node::NodeKind::Text(_)))
                    .and_then(|c| c.ifc_root)
                else {
                    continue;
                };
                let Some(root) = tree.get(root_id) else {
                    continue;
                };
                let (rx, ry, rt) = compute_absolute_position_and_transform(tree, root_id, scale);
                let rw = root.layout.width as f64 * scale;
                let rh = root.layout.height as f64 * scale;
                let ink = Outsets::from_css(
                    ink_outsets_in(root, tree.walks_inline_members(), |id| tree.get_live(id)),
                    scale,
                );
                if ((rw > 0.0 && rh > 0.0)
                    || (!ink.is_zero() && is_displayed(node, |id| tree.get_live(id))))
                    && add(
                        rt.transform_rect_bbox(ink.grow(pixel_snap::box_reach(rx, ry, rw, rh))),
                        clip_now(root_id),
                    )
                {
                    return DamageRegion::full(viewport_w, viewport_h);
                }
            }
        }

        // An inline element composites the boxes in its text with it, and
        // what overflows them (#1395): neither its lines nor its own rect
        // reach there. Asked of the box that draws them.
        if recomposited
            && (node.is_split_inline() || node.ifc_root.is_some_and(|root| root != node_id))
            && node
                .children
                .iter()
                .any(|&c| tree.get(c).is_some_and(|c| c.tag().is_some()))
            && let Some(owner) = boxed_owner(tree, node_id)
        {
            located.set(None);
            let (ox, oy, ot) = compute_absolute_position_and_transform(tree, owner, scale);
            let bounds = layer_bounds::recomposited_subtree_bounds(tree, owner, scale, ox, oy);
            if bounds == UNBOUNDED || add(ot.transform_rect_bbox(bounds), clip_now(owner)) {
                return DamageRegion::full(viewport_w, viewport_h);
            }
        }

        // A flowed inline element owns no box (`0x0`): its glyphs, its
        // decorations and its background are drawn by the IFC root it
        // flows into. So a restyle that changes only how it *paints* —
        // `visibility` above all, which is read at paint time and moves
        // nothing (#829) — has to dirty that root's rect, or the change
        // never reaches the incremental frame. Only for a box-less node:
        // anything with a box of its own is covered by that box.
        //
        // Deliberately NOT recorded in `seen`: the root may be paint-dirty
        // in its own right (it moved), and its own entry must still add
        // its *previous* rect. Marking it seen here skipped that and left
        // the line painted where it used to be (#844 review, round 2). A
        // root reached from several spans adds the same rect repeatedly,
        // which the union absorbs.
        if (w <= 0.0 || h <= 0.0)
            && let Some(root_id) = node.ifc_root
            && root_id != node_id
            && let Some(root) = tree.get(root_id)
        {
            // Drawn by the root's paint.
            located.set(located.get().map(|_| root_id));
            let (rx, ry, rt) = compute_absolute_position_and_transform(tree, root_id, scale);
            let rw = root.layout.width as f64 * scale;
            let rh = root.layout.height as f64 * scale;
            // Grown by the shadows the root's text casts, the node's own
            // among them (#1048): where they are now, and — from the ink the
            // root was last painted with — where they were.
            let root_ink = Outsets::from_css(
                ink_outsets_in(root, tree.walks_inline_members(), |id| tree.get_live(id)),
                scale,
            );
            // A span's own `filter` (#2869, drawn in its own entry through
            // `filter::paint_filtered_span`) spreads what it draws by its
            // reach, now and as it was painted: a filter added, removed or
            // changed damages the root's ink grown by the larger of the two.
            // The span's fragments are inside that ink.
            let own_reach = {
                let now = if node.computed_style.filter.is_empty() {
                    0.0
                } else {
                    filter::list_outsets(&node.computed_style.filter)
                        .into_iter()
                        .fold(0.0_f32, f32::max)
                };
                let (sx, sy) = filter::axis_scales(rt);
                now.max(old_filter_reach) as f64 * scale * sx.max(sy)
            };
            if ((rw > 0.0 && rh > 0.0)
                || (!root_ink.is_zero() && is_displayed(root, |id| tree.get_live(id))))
                && add(
                    rt.transform_rect_bbox(root_ink.grow(pixel_snap::box_reach(rx, ry, rw, rh)))
                        .inflate(own_reach, own_reach),
                    clip_now(root_id),
                )
            {
                return DamageRegion::full(viewport_w, viewport_h);
            }
            if let Some(r) = painted_rect_with(tree, root_id, scale, Outsets::ZERO)
                && add(r.inflate(own_reach, own_reach), clip_then(root_id))
            {
                return DamageRegion::full(viewport_w, viewport_h);
            }
        }

        // A box-less element that is not a flowed inline — a
        // `display: contents` wrapper, a zero-size parent or positioned
        // anchor — still has children whose paint its restyle or move can
        // reach (an inherited colour, a descendant selector, a tooltip under a
        // 0x0 anchor). Its own rect is empty, so cover what its subtree paints
        // now and, when it has been painted before, the same subtree where it
        // was then: children that did not move relative to it are not dirty
        // themselves and would otherwise be left behind.
        if (w <= 0.0 || h <= 0.0)
            && node.ifc_root.is_none()
            && !node.children.is_empty()
            && !matches!(node.computed_style.display, DisplayValue::None)
        {
            located.set(None);
            // A subtree that paints nothing now — a block whose only content
            // was just hidden — adds nothing here; its old pixels are named by
            // its painted rect below.
            let Some(bounds) = subtree_paint_extent(tree, node_id, scale, ax, ay, !unseen) else {
                return DamageRegion::full(viewport_w, viewport_h);
            };
            if bounds.width() > 0.0 && bounds.height() > 0.0 {
                // Unclipped: the subtree's own boxes may escape clippers the
                // wrapper does not (an absolute child), and one chain cannot
                // speak for all of them.
                if add(transform.transform_rect_bbox(bounds), None) {
                    return DamageRegion::full(viewport_w, viewport_h);
                }
                if node.painted.is_some() {
                    let (px, py, pt) =
                        position_and_transform_in(tree, node_id, scale, Frame::Painted);
                    let old = bounds + (Vec2::new(px - ax, py - ay));
                    if add(pt.transform_rect_bbox(old), None) {
                        return DamageRegion::full(viewport_w, viewport_h);
                    }
                }
            }
        }

        // Where it was last painted, with the ink it was painted with — and,
        // for a moved out-of-flow box, the subtree reach measured above (the
        // same subtree, translated; a descendant that changed brings its own
        // painted rect).
        if let Some(r) = painted_rect_with(tree, node_id, scale, ink)
            && add(r, clip_then(node_id))
        {
            return DamageRegion::full(viewport_w, viewport_h);
        }

        if let Some(r) = resized_from
            && add(r, clip_then(node_id))
        {
            return DamageRegion::full(viewport_w, viewport_h);
        }

        // A node that was marked paint-dirty and named no rect at all — an
        // `<option>` (`display: none`, painted by its `<select>`), a text node
        // under one, an element painted by an ancestor — still changed
        // something. Damage the ancestor that paints it: the nearest one with
        // a box, where it is and where it was painted. A node that is detached
        // or inside a `display: none` subtree paints nothing and names nothing.
        if !named.get()
            && let Some(owner) = boxed_owner(tree, node_id)
        {
            // Drawn by the owner's paint, along with whatever else the owner
            // draws: not placed (#1923 review: a path no case reaches above
            // a surface, kept conservative rather than untested).
            located.set(None);
            if let Some(owner_node) = tree.get(owner) {
                let (ox, oy, ot) = compute_absolute_position_and_transform(tree, owner, scale);
                let ow = owner_node.layout.width as f64 * scale;
                let oh = owner_node.layout.height as f64 * scale;
                let ink = Outsets::from_css(
                    ink_outsets_in(owner_node, tree.walks_inline_members(), |id| {
                        tree.get_live(id)
                    }),
                    scale,
                );
                if add(
                    ot.transform_rect_bbox(ink.grow(pixel_snap::box_reach(ox, oy, ow, oh))),
                    clip_now(owner),
                ) {
                    return DamageRegion::full(viewport_w, viewport_h);
                }
            }
            if let Some(r) = painted_rect_with(tree, owner, scale, Outsets::ZERO)
                && add(r, clip_then(owner))
            {
                return DamageRegion::full(viewport_w, viewport_h);
            }
        }
        record_named(by_node.as_deref_mut(), tree, &named_rects, located.get());
    }

    // Include rects from removed nodes (saved before deletion), already grown
    // by their ancestors' filter reach.
    spread.set(0.0);
    named_rects.borrow_mut().clear();
    for &(rx, ry, rw, rh) in &tree.damage.paint_dirty_removed_rects {
        // Rects stored at scale=1; apply current scale
        if rw > 0.0
            && rh > 0.0
            && add(
                Rect::new(rx * scale, ry * scale, (rx + rw) * scale, (ry + rh) * scale),
                None,
            )
        {
            return DamageRegion::full(viewport_w, viewport_h);
        }
    }

    // A removed node's old pixels are placed by no paint.
    if let Some(out) = by_node.as_deref_mut() {
        let rects = std::mem::take(&mut *named_rects.borrow_mut());
        if !rects.is_empty() {
            out.push(NodeDamage { node: None, rects });
        }
    }

    // A scroll container whose bars moved with its range: the strip of each
    // axis whose bar changed, which holds the bar where it was and where it
    // is (see `bar_watch_scrollers`).
    for scroller in bar_watch_scrollers(tree) {
        let now = scrollbar::scrollbars(tree, scroller, 1.0);
        // A container with no record painted no bar: every scroll container
        // a paint draws is recorded (`NodeTree::consume_paint_dirty`).
        let was =
            tree.damage
                .painted_bars
                .get(&scroller)
                .copied()
                .unwrap_or(scrollbar::Scrollbars {
                    vertical: None,
                    horizontal: None,
                    ..now
                });
        if was == now {
            continue;
        }
        // Only the tracks differ: the axes whose track did (a bar that
        // appears on one axis shortens the other's track, so that one
        // differs too). Drawn otherwise: both.
        let tracks_only = scrollbar::Scrollbars {
            vertical: now.vertical,
            horizontal: now.horizontal,
            ..was
        } == now;
        let (vertical, horizontal) = if tracks_only {
            (
                was.vertical != now.vertical,
                was.horizontal != now.horizontal,
            )
        } else {
            (true, true)
        };
        let Some(node) = tree.get(scroller) else {
            continue;
        };
        let (w, h) = (node.layout.width as f64, node.layout.height as f64);
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let (ax, ay, transform) = compute_absolute_position_and_transform(tree, scroller, scale);
        let clip = clip_chain_bounds(tree, scroller, scale, false);
        // The widest bar's footprint from the edge (a 6px bar 2px in), and
        // its anti-aliased edge.
        let strip = (scrollbar::THICKNESS + 2.0 * scrollbar::MARGIN)
            .min(w)
            .min(h);
        // In device pixels, the outer edges snapped out and the edge the two
        // strips share rounded once: two strips that touch stay two rects
        // (`DamageRegion` merges any two that overlap, and the union of the
        // two is the container's whole box).
        let (x0, y0) = (ax.floor(), ay.floor());
        let (x1, y1) = ((ax + w * scale).ceil(), (ay + h * scale).ceil());
        let inner_x = (ax + (w - strip) * scale).round();
        let inner_y = (ay + (h - strip) * scale).round();
        let mut strips = Vec::with_capacity(2);
        if vertical {
            let bottom = if horizontal { inner_y } else { y1 };
            strips.push(Rect::new(inner_x, y0, x1, bottom));
        }
        if horizontal {
            strips.push(Rect::new(x0, inner_y, x1, y1));
        }
        for r in strips {
            let r = transform.transform_rect_bbox(r);
            let r = match clip {
                Some(c) => r.intersect(c),
                None => r,
            };
            if !(r.width() > 0.0 && r.height() > 0.0) {
                continue;
            }
            if attributing {
                named_rects.borrow_mut().push(r);
            }
            if region.add(r) {
                return DamageRegion::full(viewport_w, viewport_h);
            }
        }
    }
    // Bars are drawn by the container's paint or after its last positioned
    // descendant (#1717): placed by no one node's start.
    if let Some(out) = by_node {
        let rects = std::mem::take(&mut *named_rects.borrow_mut());
        if !rects.is_empty() {
            out.push(NodeDamage { node: None, rects });
        }
    }

    // A change behind a backdrop element spreads through its filter, inside
    // its box (#2719).
    backdrop::grow_damage(tree, scale, &mut region);

    // Every rect was clamped to the surface as it was added.
    region
}
