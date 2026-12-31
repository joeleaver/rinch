//! Whether a box laid out `0x0` (or one that paints nothing in the dirty
//! region) can skip its subtree: its clip hides it, or nothing under it
//! draws.

use super::*;

/// Whether a `0x0` box's clip hides everything [`paint_node`] would draw
/// under it (#1696): the box clips on both axes (a zero-area clip), and no
/// descendant painted in its walk escapes that clip.
///
/// Only a stacking context paints positioned descendants in its own walk; any
/// other box's are hoisted to an outer sequence and painted there (clipped by
/// this box through their clip chain when it contains them). Inside a stacking
/// context a `position: fixed` descendant escapes the clip (#545), and an
/// absolute one does when this box is not its containing block.
pub(super) fn zero_clip_hides_subtree(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    if node.clip_axes() != (true, true) {
        return false;
    }
    if !node.creates_stacking_context() {
        return true;
    }
    if node.establishes_abs_containing_block() {
        !subtree_has_fixed(tree, node_id)
    } else {
        !subtree_has_escaping_absolute(tree, node_id)
    }
}

/// Whether anything under `node_id` that is rendered is `position: fixed`.
fn subtree_has_fixed(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    node.children.iter().any(|&c| {
        tree.get_live(c).is_some_and(|child| {
            child.computed_style.display != DisplayValue::None
                && (child.box_position() == PositionValue::Fixed || subtree_has_fixed(tree, c))
        })
    })
}

/// Whether a box laid out `0x0` has descendants [`paint_node`] must walk
/// (#1696): an element with children whose own arm would paint them. The
/// arms that draw an element's content themselves and never visit its
/// children — an `<svg>` (its shapes are drawn by `paint_svg`; an HTML child
/// of one is not rendered) and an `<img>` (a replaced element) — are left out,
/// as is a node with no children, which has nothing to paint at zero area. A
/// `data-render-surface` is walked: without a frame its arm paints it as an
/// ordinary element, children included, and a `0x0` surface draws no frame.
pub(super) fn zero_box_paints_children(node: &Node) -> bool {
    !node.children.is_empty()
        && matches!(&node.kind, NodeKind::Element(el) if el.tag != "svg" && el.tag != "img")
}

/// Whether the ordinary (non-stacking-context) box `node_id`, entered at
/// `offset` under `parent_transform`, would paint nothing at all — decided
/// without a [`paint_node`] visit (#910).
///
/// This is [`paint_node`]'s own cull, asked one level up: a box outside every
/// cull ([`intersects_dirty_region`]) draws nothing of its own, and a box that
/// clips then returns, while one that does not recurses into its box-tree
/// children, skipping those its IFC draws and those painted at a stacking root.
/// So the answer is `true` exactly when paint would have walked the subtree and
/// drawn nothing: the box clips, or every child it would descend into is itself
/// such a subtree. A stacking context outside the cull is answered by the
/// walk [`paint_node`] would make, [`subtree_is_entirely_outside`] (#1719). What
/// it asks nothing about, it answers `false` for, and [`paint_node`] decides as
/// it always has — `position: fixed` or `sticky`, `display: contents`, a box
/// degenerate in either axis.
///
/// The point is the count, not the test: a 500-row scroller showing 20 rows
/// used to enter `paint_node` for every row, each to be culled on arrival. The
/// loop still meets each row; it no longer composes a transform, walks a
/// sticky chain or reads a dozen style fields to dismiss it.
#[allow(clippy::too_many_arguments)]
fn paints_nothing_within(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    parent_transform: Affine,
    budget: &mut u32,
) -> bool {
    // Bounded on purpose; past it, visit and let paint decide. Every level
    // that *is* visited asks this again of its own children, so a subtree
    // outside the cull whose content reaches back in late in DOM order is
    // re-walked once per level of nesting above it. A depth cap of 32 let that
    // grow with the nesting: 2000 `column-reverse` rows under 30 overflowing
    // wrappers painted in 0.30 ms against 0.13 ms with no cull (review of
    // #957, release, best of 5). A cap of 3 bounded it, and defeated the cull
    // for every row deeper than that — a `Tree` row is `li > content > chevron
    // > svg > path`, so each one scrolled out of view was entered, and each
    // open folder around it (#1719). The bound is a count of nodes instead
    // ([`PAINTS_NOTHING_BUDGET`] per question, shared by the whole recursion):
    // a row prunes whole whatever its depth, and an open folder whose subtree
    // is larger than the budget is entered, to ask the same of its rows.
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    let cs = &node.computed_style;
    if cs.display == DisplayValue::None {
        return true;
    }
    // A hidden subtree with nothing visible in it draws nothing anywhere,
    // whatever is positioned in it (#2137).
    if skips_hidden_subtree(tree, node) {
        return true;
    }
    // A collapsed block of a virtualized editor (`estimated_height`) is
    // painted by nothing: `paint_node` returns on it before drawing anything
    // or entering its children, so it is answered here, not visited — a long
    // document's collapsed blocks were each entered once per frame.
    if node.estimated_height.is_some() {
        return true;
    }
    if matches!(
        node.box_position(),
        PositionValue::Fixed | PositionValue::Sticky
    ) {
        return false;
    }
    // A `filter` that moves pixels spreads its whole subtree's ink, which
    // nothing here measures: [`paint_node`]'s raster decides (#2719).
    if !cs.filter.is_empty() && cs.has_raster_filter() {
        return false;
    }
    let layout = &node.layout;
    if (layout.width == 0.0 || layout.height == 0.0) && !is_native_range(node) {
        return zero_box_paints_nothing_within(
            tree,
            node_id,
            node,
            scale,
            offset_x,
            offset_y,
            parent_transform,
            budget,
        );
    }
    let x = offset_x + layout.x as f64 * scale;
    let y = offset_y + layout.y as f64 * scale;
    let w = layout.width as f64 * scale;
    let h = layout.height as f64 * scale;
    let node_transform = compose_node_transform(node, x, y, scale, parent_transform);
    let ink = ink_rect(tree, node, x, y, w, h, scale);
    let inside = if node_transform == Affine::IDENTITY {
        intersects_dirty_region(ink.x0, ink.y0, ink.width(), ink.height())
    } else {
        let bbox = node_transform.transform_rect_bbox(ink);
        intersects_dirty_region(bbox.x0, bbox.y0, bbox.width(), bbox.height())
    };
    if inside {
        return false;
    }
    // A stacking context outside every cull is [`paint_node`]'s own prune,
    // asked one level up (#1719): with no children it draws nothing, and with
    // some it draws nothing exactly when [`subtree_is_entirely_outside`] says
    // so — the walk that knows what escapes it (a hoisted `position: fixed`
    // descendant, an absolute past a clip). The same call, on the same cull,
    // so the answer is the one the visit would have reached; what it saves is
    // the visit. A list whose rows are stacking contexts (`position:
    // relative; z-index: 0`) entered every row, on screen or not.
    if node.creates_stacking_context() {
        return node.children.is_empty()
            || subtree_is_entirely_outside(tree, node_id, scale, x, y, node_transform, |r| {
                intersects_dirty_region(r.x0, r.y0, r.width(), r.height())
            });
    }
    // Both axes, not `clips_overflow()`'s OR (#535): a box open on one axis
    // lets a child paint past it on exactly that axis, so a box clipping only
    // one cannot be assumed to confine its children the way a fully clipping
    // one can — fall through to the recursive check instead of this shortcut.
    // `clip_axes()` (not the two single-axis predicates) is the shared guard
    // run once instead of twice.
    let (clip_x, clip_y) = node.clip_axes();
    if clip_x && clip_y {
        return true;
    }
    if atomics_paint_within(tree, node, scale, x, y, node_transform, budget) {
        return false;
    }
    let child_x = x - node.scroll_offset.0 * scale;
    let child_y = y - node.scroll_offset.1 * scale;
    crate::RinchDocument::box_tree_children(&tree.nodes, node_id)
        .iter()
        .all(|&child_id| {
            let Some(child) = tree.get_live(child_id) else {
                return true;
            };
            paints_at_stacking_root(child)
                || drawn_by_its_ifc(tree, child)
                || paints_nothing_within(
                    tree,
                    child_id,
                    scale,
                    child_x,
                    child_y,
                    node_transform,
                    budget,
                )
        })
}

/// Whether an atomic inline (`inline-block`, `-flex`, `-grid`) on the lines
/// of IFC root `node`, whose border box is at `(x, y)`, may paint inside the
/// cull. The root draws it, so a root culled by its own box and ink left out
/// what an atomic draws past the lines: its shadow or outline (#889), or a
/// child that overflows it.
pub(super) fn atomics_paint(
    tree: &NodeTree,
    node: &Node,
    scale: f64,
    x: f64,
    y: f64,
    transform: Affine,
) -> bool {
    let mut budget = PAINTS_NOTHING_BUDGET;
    atomics_paint_within(tree, node, scale, x, y, transform, &mut budget)
}

#[inline]
fn atomics_paint_within(
    tree: &NodeTree,
    node: &Node,
    scale: f64,
    x: f64,
    y: f64,
    transform: Affine,
    budget: &mut u32,
) -> bool {
    node.text_layout.as_ref().is_some_and(|inline| {
        atomics_of_paint_within(tree, node, inline, scale, x, y, transform, budget)
    })
}

/// [`atomics_paint_within`] for the root `node` of the lines `inline`.
#[allow(clippy::too_many_arguments)]
fn atomics_of_paint_within(
    tree: &NodeTree,
    node: &Node,
    inline: &crate::node::InlineLayout,
    scale: f64,
    x: f64,
    y: f64,
    transform: Affine,
    budget: &mut u32,
) -> bool {
    // (An evicted layout holds no atomic.)
    // Nearly every text box holds none: asked before where they would be.
    let mut atomics = inline.atomic_inlines().peekable();
    if atomics.peek().is_none() {
        return false;
    }
    let (ox, oy) = ifc_root_content_origin(node);
    let x = x + (ox as f64 - node.scroll_offset.0) * scale;
    let y = y + (oy as f64 - node.scroll_offset.1) * scale;
    atomics.any(|(id, _)| !paints_nothing_within(tree, id, scale, x, y, transform, budget))
}

/// Nodes [`paints_nothing_without_visit`] may look at to answer one question
/// before it gives up and lets [`paint_node`] decide (#1719).
///
/// The budget is per question, and a level that is visited asks again of its
/// children, so a single-child chain of depth D outside the cull costs about
/// (D − 128) × 128 rect tests where the old depth cap of 3 cost about D × 4.
/// Measured (review of #1720, release, full frame): an 800-deep chain outside
/// a 300px clip painted in 3.9 ms against 1.3 ms with the depth cap, while its
/// visit count fell (800 → 676). Bounded, and only that pathological shape
/// pays it; a list's rows and a tree's folders are a few dozen nodes each.
const PAINTS_NOTHING_BUDGET: u32 = 128;

/// See [`paints_nothing_within`]; this is it with a fresh budget of
/// [`PAINTS_NOTHING_BUDGET`] nodes.
pub(super) fn paints_nothing_without_visit(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    parent_transform: Affine,
) -> bool {
    let mut budget = PAINTS_NOTHING_BUDGET;
    paints_nothing_within(
        tree,
        node_id,
        scale,
        offset_x,
        offset_y,
        parent_transform,
        &mut budget,
    )
}

/// [`paints_nothing_within`] for a box with no area, mirroring
/// [`paint_node`]'s zero-size arm (#1719).
///
/// A `display: contents` element generates no box: paint walks its children
/// in the parent's space under the parent's transform, so it paints nothing
/// exactly when none of them does. `rsx!` wraps every `for`, `if` and reactive
/// text in one, and answering `false` for it made every row holding one — and
/// every ancestor of that row — be entered, on screen or not.
///
/// Any other box degenerate in both axes with nothing to walk (an empty
/// element, an `<svg>`'s shapes, which its own arm draws) returns from
/// [`paint_node`] having drawn nothing, so it answers `true`: an icon's `0x0`
/// `<path>` defeated the cull for the row around it. A box degenerate in one
/// axis, or one whose children paint outside it (#142, #1696), is entered.
#[allow(clippy::too_many_arguments)]
fn zero_box_paints_nothing_within(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    parent_transform: Affine,
    budget: &mut u32,
) -> bool {
    if node.computed_style.display == DisplayValue::Contents {
        return crate::RinchDocument::box_tree_children(&tree.nodes, node_id)
            .iter()
            .all(|&child_id| {
                let Some(child) = tree.get_live(child_id) else {
                    return true;
                };
                paints_at_stacking_root(child)
                    || drawn_by_its_ifc(tree, child)
                    || paints_nothing_within(
                        tree,
                        child_id,
                        scale,
                        offset_x,
                        offset_y,
                        parent_transform,
                        budget,
                    )
            });
    }
    let layout = &node.layout;
    !((layout.width == 0.0) != (layout.height == 0.0) || zero_box_paints_children(node))
}
