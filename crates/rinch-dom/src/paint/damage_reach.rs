//! What the damage walk asks of a subtree beyond its own box: whether its
//! geometry or its place in the paint order may have changed, whether an
//! absolute box under it escapes a clip, whether it hoists into an ancestor's
//! negative layer, and the screen rect its clipping ancestors confine it to
//! ([`clip_chain_bounds`]).

use super::*;

/// The scroll containers whose bars may have moved since the last paint
/// consumed the tree, with none of their own boxes dirty (#770's follow-up,
/// batch #2062).
///
/// A container's bars are drawn from its scroll **range**, which its content
/// sets: a box moved past its edge, a row grown, a child removed. None of
/// those makes the container dirty — its box did not move — so a partial frame
/// kept the old bar: no thumb where one had appeared, a thumb of the old
/// length. Since #770 every absolute box counts in the range of the scroll
/// container at its containing block (the page's is the `<body>`'s), so any
/// absolute box moved past the window's edge changed the page's bars.
///
/// The answer: every scroll container (`overflow` `auto` or `scroll` on an
/// axis) that is an ancestor of a paint-dirty node whose **geometry** may have
/// changed — never painted, its box moved or resized since, its `position`
/// changed, or a transform on it now or when painted — or of a parent a
/// subtree was removed or moved from (`PaintDamage::bar_check_parents`). Any box
/// whose range a node can reach is an ancestor of it: an absolute box's
/// container is at or above its containing block. A dirty node whose geometry
/// held (a colour, a caret blink) asks nothing, so it measures no range. Each
/// ancestor is walked once.
///
/// The damage compares each one's bars now against `PaintDamage::painted_bars`
/// and names its two bar strips when they differ (or were never recorded);
/// `NodeTree::consume_paint_dirty` records them.
pub(crate) fn bar_watch_scrollers(tree: &NodeTree) -> Vec<RawNodeId> {
    let mut out = Vec::new();
    if tree.damage.paint_dirty_nodes.is_empty() && tree.damage.bar_check_parents.is_empty() {
        return out;
    }
    let mut seen: HashSet<RawNodeId> = HashSet::new();
    let mut climb = |from: Option<RawNodeId>, out: &mut Vec<RawNodeId>| {
        let mut current = from;
        while let Some(id) = current {
            if !seen.insert(id) {
                break;
            }
            let Some(node) = tree.get_live(id) else {
                break;
            };
            if node.scrolls_x() || node.scrolls_y() {
                out.push(id);
            }
            current = node.parent;
        }
    };
    // Checked: `paint_dirty_nodes` and `bar_check_parents` can name a node
    // freed since it was pushed (`NodeTree::remove_subtree` leaves these
    // frame-scoped lists to their readers, #723). The climb from a live node
    // follows `parent` links, which are live.
    for &id in &tree.damage.paint_dirty_nodes {
        let Some(node) = tree.get(id) else {
            continue;
        };
        // The node itself, when it is a container: its bars are recorded
        // with the rest of what it painted.
        if node.scrolls_x() || node.scrolls_y() {
            climb(Some(id), &mut out);
        } else if geometry_may_have_moved(tree, node) {
            climb(node.parent, &mut out);
        }
    }
    for &id in &tree.damage.bar_check_parents {
        if tree.nodes.contains(id) {
            climb(Some(id), &mut out);
        }
    }
    out
}

/// Whether `node`'s box may sit elsewhere in its ancestors' scroll ranges than
/// when it was last painted: never painted, moved or resized, positioned
/// otherwise, or transformed (now or then — a transform's value is not
/// compared) — or its **unrounded** rect changed while the rounded one held:
/// a scroller's range is measured unrounded (#2116), so 100.4px of content
/// growing to 100.55px gives it a pixel's range with no rounded rect moving.
/// The unrounded rect is read only when everything else held. What overflows
/// the box counts in that range too, so a box that started or stopped
/// clipping, or whose lines reach past it, may have changed it in place.
pub(super) fn geometry_may_have_moved(tree: &NodeTree, node: &Node) -> bool {
    let Some(painted) = node.painted.as_ref() else {
        return true;
    };
    node.prev_layout != node.layout
        || (painted.clips_x, painted.clips_y) != node.clip_axes()
        || painted.lines_past_box
        || lines_past_box(node).is_some()
        || painted.position != node.box_position()
        || painted.transform.is_some()
        || node.has_applied_transform()
        || painted.unrounded != crate::node::unrounded_rect(&tree.taffy, node)
}

/// Whether `node`'s place in the paint order has changed since it was last
/// painted (#1384) — so that the damage owes the subtree's whole reach, where
/// it is and where it was painted, and not only the node's own rect.
///
/// Any difference in the [`PaintOrderKey`] counts. There is no cheaper answer
/// for a box whose own entry stays put (a positioned `z-index: auto` box that
/// becomes a `z` 0 context): see [`PaintOrderKey::context`].
///
/// `false` for a node never painted: nothing of its subtree is on screen
/// under the old order.
pub(super) fn reorders_subtree(node: &Node) -> bool {
    node.painted
        .as_ref()
        .is_some_and(|painted| painted.order != PaintOrderKey::of(node))
}

/// Whether something under `node_id` is an absolute box whose containing
/// block is above `node_id` — one that escapes the clippers between the two,
/// which `node_id`'s own clip chain therefore cannot speak for. `node_id`
/// itself is not asked (the caller knows whether it is, or was, a containing
/// block).
///
/// Linear in the subtree, and asked once, on a frame in which the node's
/// paint order changed. **Not** bounded by [`opacity_layer_bounds`]' visit
/// budget, though that walk has just answered for the same subtree: it does
/// not enter an `opacity: 0` or collapsed child, and this one skips only
/// `display: none`.
pub(super) fn subtree_has_escaping_absolute(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    for &child_id in &node.children {
        let Some(child) = tree.get_live(child_id) else {
            continue;
        };
        if matches!(child.computed_style.display, DisplayValue::None) {
            continue;
        }
        if matches!(
            child.box_position(),
            PositionValue::Absolute | PositionValue::Fixed
        ) {
            return true;
        }
        // Contained: absolutes below resolve against it and take its clips.
        if child.establishes_abs_containing_block() {
            continue;
        }
        if subtree_has_escaping_absolute(tree, child_id) {
            return true;
        }
    }
    false
}

/// Nodes [`hoists_negative_z`] visits before it answers `true` unasked.
const HOIST_WALK_BUDGET: u32 = 256;

/// Whether a box under `node_id` paints in an **ancestor's** negative layer:
/// positioned with a negative `z-index`, under `node_id` with no stacking
/// context between (one would hold it). Such a box paints before `node_id`
/// starts, so a change to `node_id` that reaches it is not placed by
/// `node_id`'s start (#1865 S4). `false` when `node_id` is itself a stacking
/// context. Bounded: past [`HOIST_WALK_BUDGET`] nodes it answers `true`, which
/// only stops a frame from keeping below. Each node visited is counted on
/// `split_hoist_walk_nodes`.
pub(super) fn hoists_negative_z(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    if node.creates_stacking_context() {
        return false;
    }
    let mut stack: Vec<RawNodeId> = node.children.clone();
    let mut visited = 0u32;
    while let Some(id) = stack.pop() {
        visited += 1;
        if visited > HOIST_WALK_BUDGET {
            tree.perf.add(
                crate::perf::Counter::SplitHoistWalkNodes,
                u64::from(visited),
            );
            return true;
        }
        let Some(child) = tree.get_live(id) else {
            continue;
        };
        if matches!(child.computed_style.display, DisplayValue::None) {
            continue;
        }
        if child.box_position() != PositionValue::Static
            && child.computed_style.z_index.is_some_and(|z| z < 0)
        {
            tree.perf.add(
                crate::perf::Counter::SplitHoistWalkNodes,
                u64::from(visited),
            );
            return true;
        }
        // A stacking context holds the negative layers under it.
        if !child.creates_stacking_context() {
            stack.extend(child.children.iter().copied());
        }
    }
    tree.perf.add(
        crate::perf::Counter::SplitHoistWalkNodes,
        u64::from(visited),
    );
    false
}

/// Whether something under `node_id` is an absolute box with a clipper
/// between it and its containing block, that clipper being under `node_id`
/// (or `node_id` itself, when `crossed`).
///
/// [`opacity_layer_bounds`] narrows such a box at that clipper although paint
/// does not clip it there (#550), so the reach of a reordered `node_id` does
/// not hold it; the caller repaints in full. With `crossed` set for a node
/// that clips (now or as painted) and is not a containing block in both
/// frames, this is also the box that starts or stops clipping its absolute
/// descendants in (#1408). Linear in the subtree and unbudgeted, like
/// [`subtree_has_escaping_absolute`].
pub(super) fn subtree_has_partially_escaping_absolute(
    tree: &NodeTree,
    node_id: RawNodeId,
    crossed: bool,
) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    for &child_id in &node.children {
        let Some(child) = tree.get_live(child_id) else {
            continue;
        };
        if matches!(child.computed_style.display, DisplayValue::None) {
            continue;
        }
        if crossed && matches!(child.box_position(), PositionValue::Absolute) {
            return true;
        }
        let below = if child.establishes_abs_containing_block() {
            false
        } else {
            crossed || child.clips_overflow()
        };
        if subtree_has_partially_escaping_absolute(tree, child_id, below) {
            return true;
        }
    }
    false
}

/// The screen rect every clipping ancestor of `node_id` confines its paint to
/// — in the current frame, or as it was last painted — or `None` when nothing
/// is known to clip it (#909).
///
/// Damage is intersected with it: a change a scroller clips away cannot reach
/// a pixel, so a row moved below the scroller's viewport names nothing. The
/// walk follows what clips a box in paint, and errs **wide** in the cases
/// below, since a rect too large costs a repaint and a rect too small leaves
/// stale pixels:
///
/// - a `position: fixed` box, or anything inside one, is clipped by nothing
///   above the fixed box (paint still clips one by the clips above a
///   transformed, filtered or masked ancestor, and a transformed or filtered
///   one's own, #549 — never less);
/// - an `absolute` box escapes every clipper below its containing block; the
///   block's own clip applies, as it does in `Collector::span`;
/// - a clipper with no box (`display: contents`, a degenerate axis) is not
///   taken; nothing above the body is asked (paint starts there).
///
/// `painted` asks about the pixels on screen: each node's clipping, position
/// and box **as it was painted** (`PaintedState`, `prev_layout`), placed by
/// [`Frame::Painted`], and it answers `None` — no clip — the moment a node on
/// the walk was never painted. It walks the **current** parents, which is
/// right for a node still under the parents it was painted under. The moves
/// see to that: a move from one parent to another records the subtree's old
/// rects under the old chain and forgets its painted state first
/// (`record_pixels_left_by_move`), as a removal does, and so does every
/// detach: `remove_child`, `replace_node`'s displaced node,
/// `set_text_content`'s orphans, and what `set_inner_html` and the
/// pseudo-element pruning free (#966). So no node sits under parents it was
/// not painted under while it carries a painted state.
/// `Frame::Painted` places a box by the `position` it was painted with, so a
/// same-frame static↔fixed change clears where the box was (#961).
///
/// Without `painted` the question is the next paint's, and the current state
/// is exactly what that paint clips with.
pub(crate) fn clip_chain_bounds(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    painted: bool,
) -> Option<Rect> {
    clip_chain_bounds_counted(tree, node_id, scale, painted, &mut 0)
}

/// [`clip_chain_bounds`], adding to `steps` one per ancestor it walks.
pub(crate) fn clip_chain_bounds_counted(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    painted: bool,
    steps: &mut u64,
) -> Option<Rect> {
    clip_chain_walk(tree, node_id, scale, painted, false, steps)
}

/// [`clip_chain_bounds`]; with `as_absolute`, the chain an absolute box at
/// `node_id` would have: every clipper below the nearest containing block
/// above `node_id` is skipped.
pub(super) fn clip_chain_walk(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    painted: bool,
    as_absolute: bool,
    steps: &mut u64,
) -> Option<Rect> {
    let frame = if painted {
        Frame::Painted
    } else {
        Frame::Current
    };
    let style = |node: &Node| -> Option<PaintedStyle> {
        if painted {
            node.painted.as_ref().map(PaintedStyle::then)
        } else {
            Some(PaintedStyle::now(node))
        }
    };
    let node = tree.get(node_id)?;
    let own = style(node)?;
    let mut position = own.position;
    let mut contained_fixed = own.contained_fixed;
    // Skipping clippers until the containing block of an absolute box:
    // `Some(true)` for a fixed box whose containing block is a transformed
    // ancestor (#1372), which only such an ancestor ends.
    let mut escaping: Option<bool> = as_absolute.then_some(false);
    let mut clip: Option<Rect> = None;
    let mut current = crate::RinchDocument::box_tree_parent(&tree.nodes, node_id);
    loop {
        match position {
            PositionValue::Fixed => break,
            PositionValue::Absolute => escaping = Some(contained_fixed),
            _ => {}
        }
        let Some(id) = current else { break };
        *steps += 1;
        let ancestor = tree.get_live(id)?;
        let a = style(ancestor)?;
        // The containing block ends the escape, and its own clip applies: a
        // `position: relative; overflow: hidden` box clips its absolute
        // children (`Collector::span` counts the chain after its clip, too).
        if escaping.is_some_and(|fixed| {
            if fixed {
                a.contains_fixed
            } else {
                a.contains_abs
            }
        }) {
            escaping = None;
        }
        if escaping.is_none() && (a.clips_x || a.clips_y) {
            let size = match frame {
                Frame::Current => ancestor.layout,
                Frame::Painted => ancestor.prev_layout,
            };
            let (w, h) = (size.width as f64 * scale, size.height as f64 * scale);
            if w > 0.0 && h > 0.0 {
                let (x, y, t) = position_and_transform_in(tree, id, scale, frame);
                // #536: this is the module doc's own claim that "the current
                // state is exactly what that paint clips with" — so it has to
                // ask the same (padding-box) shape `clip_shape` does for
                // paint, not the ancestor's plain border box. There is no
                // record of a *painted* border width to ask for the
                // `Frame::Painted` arm, so both frames read the ancestor's
                // current computed style, clamped against *this* frame's own
                // size (`padding_box_insets_for_size`) rather than its current
                // `node.layout` — the same approximation `clip_shape`'s radii
                // already make for every caller.
                let (left, top, right, bottom) =
                    padding_box_insets_for_size(ancestor, size.width, size.height);
                let (left, top, right, bottom) = (
                    left as f64 * scale,
                    top as f64 * scale,
                    right as f64 * scale,
                    bottom as f64 * scale,
                );
                // Per axis (#535), matching `clip_shape`: an axis this
                // ancestor does not clip (`a.clips_x`/`clips_y`, read from its
                // current style either frame, same approximation as the radii
                // above) is left unbounded rather than cut at its edge.
                let (x0, x1) = if a.clips_x {
                    clip::padding_edges(x, w, left, right)
                } else {
                    (x - clip::AXIS_UNBOUNDED, x + clip::AXIS_UNBOUNDED)
                };
                let (y0, y1) = if a.clips_y {
                    clip::padding_edges(y, h, top, bottom)
                } else {
                    (y - clip::AXIS_UNBOUNDED, y + clip::AXIS_UNBOUNDED)
                };
                let r = t.transform_rect_bbox(Rect::new(x0, y0, x1, y1));
                clip = Some(clip.map_or(r, |c| c.intersect(r)));
            }
        }
        // Paint starts at the body: nothing above it clips anything, and
        // nothing above it is ever painted (so has no painted state to ask).
        if id == tree.body_id {
            break;
        }
        position = a.position;
        contained_fixed = a.contained_fixed;
        current = crate::RinchDocument::box_tree_parent(&tree.nodes, id);
    }
    clip
}

/// The style facts [`clip_chain_bounds`] walks on.
#[derive(Clone, Copy)]
struct PaintedStyle {
    /// Per axis (#535) — [`crate::paint::clip_chain_bounds`] needs to know
    /// which axis an ancestor bounded, not merely whether it bounded either.
    clips_x: bool,
    clips_y: bool,
    position: PositionValue,
    contains_abs: bool,
    /// A `position: fixed` box contained by an ancestor (#1372), whose
    /// `position` reads `absolute`.
    contained_fixed: bool,
    contains_fixed: bool,
}

impl PaintedStyle {
    /// What a node was painted with. A [`PaintedState`](crate::node::PaintedState)
    /// is written for a node by every paint that consumes it and, after a
    /// whole-document restyle, for every painted node
    /// ([`NodeTree::consume_paint_dirty`]) — and any other style change
    /// pushes the node, so between two consumptions nothing it records moves.
    fn then(painted: &crate::node::PaintedState) -> Self {
        Self {
            clips_x: painted.clips_x,
            clips_y: painted.clips_y,
            position: painted.position,
            contains_abs: painted.contains_abs,
            contained_fixed: painted.contained_fixed,
            contains_fixed: painted.contains_fixed,
        }
    }

    fn now(node: &Node) -> Self {
        let (clips_x, clips_y) = node.clip_axes();
        Self {
            clips_x,
            clips_y,
            position: node.box_position(),
            contains_abs: node.establishes_abs_containing_block(),
            contained_fixed: node.is_contained_fixed(),
            contains_fixed: node.establishes_fixed_containing_block(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::child_of;
    use crate::RinchDocument;
    use rinch_core::dom::{DomContent, DomTree};

    /// #536 review finding: `clip_chain_bounds` (#909's damage clip chain)
    /// used to compute a clipping ancestor's rect from its plain border box,
    /// while `clip_shape` (paint's own bracket) clips to the padding box —
    /// one function left reading `ancestor.layout` raw after the rest of the
    /// module moved. CLAUDE.md's #909 section claims the current chain "is
    /// exactly what the next paint clips with"; this is the fixture that
    /// claim rests on.
    ///
    /// The container is the issue's own repro geometry (a 100x100
    /// `box-sizing: border-box` box, `border: 10px solid`, `overflow:
    /// hidden`, with a 300x300 overflowing child) so the expected rect is the
    /// same `10..90` square #536's pixel oracle pins by colour.
    ///
    /// Mutant this kills: reverting the `padding_box_insets_for_size` inset
    /// in `clip_chain_bounds_counted` back to the plain border-box rect
    /// (`Rect::new(x, y, x + w, y + h)`, #536's pre-fix shape) makes this
    /// fail — `clip_now(child)` would answer `0..100`, not `10..90`.
    #[test]
    fn clip_chain_bounds_agrees_with_clip_shape_on_a_bordered_ancestor() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let container = child_of(
            &mut doc,
            body,
            "box-sizing: border-box; width: 100px; height: 100px; \
             border: 10px solid blue; overflow: hidden",
        );
        let child = child_of(
            &mut doc,
            rinch_core::dom::NodeId(container),
            "width: 300px; height: 300px; background: red",
        );
        doc.resolve_layout(800.0, 600.0);

        let container_node = doc.tree.get(container).unwrap();
        let (expected_rect, _radii) =
            super::clip_shape(container_node, 1.0, 0.0, 0.0).expect("container clips");
        assert_eq!(
            expected_rect,
            peniko::kurbo::Rect::new(10.0, 10.0, 90.0, 90.0),
            "sanity: the padding box of a 100x100 border box with a 10px border"
        );

        let chain = super::clip_chain_bounds(&doc.tree, child, 1.0, false)
            .expect("child has a clipping ancestor");
        assert_eq!(
            chain, expected_rect,
            "the damage chain's clip for `child` must be exactly the clip \
             `paint_node` opens for `container` — the padding box, not the \
             border box `container.layout` alone would give"
        );
    }

    /// #535 review: `clip_chain_bounds` (#909's damage clip chain) must be
    /// per-axis too — an ancestor clipping only x (open y) bounds the chain's
    /// x but leaves y effectively unbounded, matching `clip_shape`. No
    /// existing #535 fixture exercised this function with an asymmetric clip,
    /// so `a.clips_x`/`a.clips_y` could have regressed to one both-axes rect
    /// with nothing in the suite noticing.
    ///
    /// Mutant this kills: collapsing the per-axis `a.clips_x`/`a.clips_y`
    /// branches in `clip_chain_bounds_counted` back to one rect taken from
    /// both insets unconditionally makes this fail — the y side comes back
    /// `0..100` instead of unbounded.
    #[test]
    fn clip_chain_bounds_is_per_axis() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        doc.set_attribute(body, "style", "overflow: visible;");
        let container = child_of(
            &mut doc,
            body,
            "width: 100px; height: 100px; overflow-x: clip; overflow-y: visible;",
        );
        let child = child_of(
            &mut doc,
            rinch_core::dom::NodeId(container),
            "width: 300px; height: 300px; background: red",
        );
        doc.resolve_layout(800.0, 600.0);

        let chain = super::clip_chain_bounds(&doc.tree, child, 1.0, false)
            .expect("child has a clipping ancestor");
        assert_eq!(
            (chain.x0, chain.x1),
            (0.0, 100.0),
            "x is clipped: {chain:?}"
        );
        assert!(
            chain.y0 < -1.0e6 && chain.y1 > 1.0e6,
            "y must be effectively unbounded, not cut at the box's edge: {chain:?}"
        );
    }

    /// The asymmetric half of the fixture above: a left/right (or top/bottom)
    /// swap in `padding_box_insets`/`padding_box_insets_for_size` survives a
    /// uniform-border fixture (left == right there), so this one uses four
    /// different widths and checks each edge lands at its own side's width,
    /// not its mirror's.
    #[test]
    fn clip_chain_bounds_respects_asymmetric_border_widths() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let container = child_of(
            &mut doc,
            body,
            // border-box: the 100x100 includes the borders.
            "box-sizing: border-box; width: 100px; height: 100px; overflow: hidden; \
             border-left-width: 2px; border-top-width: 4px; \
             border-right-width: 6px; border-bottom-width: 8px; border-style: solid;",
        );
        let child = child_of(
            &mut doc,
            rinch_core::dom::NodeId(container),
            "width: 300px; height: 300px; background: red",
        );
        doc.resolve_layout(800.0, 600.0);

        let chain = super::clip_chain_bounds(&doc.tree, child, 1.0, false)
            .expect("child has a clipping ancestor");
        assert_eq!(
            chain,
            peniko::kurbo::Rect::new(2.0, 4.0, 94.0, 92.0),
            "left=2 (not 6), top=4 (not 8), right=100-6=94, bottom=100-8=92"
        );
    }
}
