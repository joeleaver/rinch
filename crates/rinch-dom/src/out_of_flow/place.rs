//! The **position** half of the correction: writing an out-of-flow box's
//! parent-relative position against its real containing block
//! ([`place_absolute`], [`place_fixed`]), and placing it again after the
//! layout's late position writes and after a scroll.

use super::static_position::{is_box_ancestor, layout_parent, place_fixed_static, static_location};
use super::{ContainingBox, OutOfFlowKind, chain_end, out_of_flow_kind};
use crate::RinchDocument;
use crate::computed_style::DisplayValue;
use crate::computed_style::LengthPercentageAutoValue;
use crate::node::Node;
use crate::node::NodeTree;
use crate::node::RawNodeId;

/// Where one axis of an absolutely positioned box starts, measured from its
/// containing block's padding edge — or `None` when both insets are `auto`
/// and the box keeps its static position (CSS 2.1 §10.3.7, §10.6.4).
///
/// Between two insets, an `auto` margin takes the space the box leaves:
/// both `auto` centre it, one `auto` takes all of it. Chrome 153: a 100x50
/// box with `inset: 0; margin: auto` in 400x300 sits at `(150, 125)`. When
/// the box is **larger** than the space, the block axis still centres (a
/// 350px-tall box sits at `-25`) and the inline axis starts at the inset
/// (`centre_overflow` is `false` there) — also measured.
fn axis_start(
    insets: (Option<f32>, Option<f32>),
    margins: (Option<f32>, Option<f32>),
    cb_len: f32,
    size: f32,
    centre_overflow: bool,
) -> Option<f32> {
    match insets {
        (Some(start), Some(end)) => {
            let free = cb_len - start - end - size;
            Some(match margins {
                (None, None) if free >= 0.0 || centre_overflow => start + free / 2.0,
                (None, None) => start,
                (None, Some(m_end)) => start + free - m_end,
                (Some(m_start), _) => start + m_start,
            })
        }
        (Some(start), None) => Some(start + margins.0.unwrap_or(0.0)),
        (None, Some(end)) => Some(cb_len - end - margins.1.unwrap_or(0.0) - size),
        (None, None) => None,
    }
}

/// The boxes strictly between `node_id` and its containing block, summed: the
/// offset of the box's layout parent from the containing block's border-box
/// origin, and the scroll offsets of every box on the way. `None` when the
/// box tree does not lead from the box to `cb` at all.
///
/// `cb` is `None` for the initial containing block. Its chain ends at the
/// `<body>`, where every coordinate walk in the codebase ends, and the body's
/// own scroll is left out of the sum: it is the page's scroll, which carries
/// an ICB box as an ancestor's own scroll carries its boxes.
///
/// With `mark`, every box whose scroll is in the sum is flagged
/// (`Node::on_abs_chain`): a scroll of one of those, and of no other box,
/// moves this one.
pub(super) fn chain_to_containing_block(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    cb: Option<RawNodeId>,
    mark: bool,
) -> Option<((f32, f32), (f32, f32))> {
    let (mut ox, mut oy) = (0.0_f32, 0.0_f32);
    let (mut sx, mut sy) = (0.0_f64, 0.0_f64);
    let mut current = RinchDocument::box_tree_parent(&tree.nodes, node_id);
    loop {
        if current == cb {
            break;
        }
        let Some(id) = current else {
            // Ran out of ancestors: the ICB walk of a detached subtree ends
            // here, as `compute_absolute_position`'s does. An ancestor that
            // was never reached is not on this box's chain.
            if cb.is_some() {
                return None;
            }
            break;
        };
        let node = tree.get_live(id)?;
        // Mirrors `paint`'s origin step: an atomic inline's `layout` is
        // relative to its IFC root's content box.
        let (dx, dy) = crate::paint::ifc_content_box_offset(tree, node);
        ox += node.layout.x + dx;
        oy += node.layout.y + dy;
        if cb.is_none() && id == tree.body_id {
            break;
        }
        sx += node.scroll_offset.0;
        sy += node.scroll_offset.1;
        if mark && !node.on_abs_chain {
            tree.nodes[id].on_abs_chain = true;
            tree.out_of_flow.abs_chain_marked.push(id);
        }
        current = RinchDocument::box_tree_parent(&tree.nodes, id);
    }
    Some(((ox, oy), (sx as f32, sy as f32)))
}

/// Where an absolutely positioned box belongs, as the **parent-relative**
/// `(x, y)` `LayoutResult` holds — see the module doc for the sum.
///
/// `taffy_location` is its static position on an axis with no inset — where
/// Taffy put it, or its place in a line ([`static_location`]) — and `size`
/// its used border-box size. `None` for
/// `position: fixed`, for an ancestor Taffy holds no layout for, and when the
/// box tree does not lead to the ancestor: the box then keeps Taffy's answer.
///
/// `mark` flags the boxes between it and its containing block for
/// [`replace_after_scroll`]; the read-back passes `true`.
pub(crate) fn place_absolute(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    kind: OutOfFlowKind,
    taffy_location: (f32, f32),
    size: (f32, f32),
    mark: bool,
) -> Option<(f32, f32)> {
    // Where the chain ends, and whether the containing block is an inline
    // span — whose chain ends at another node, the block holding its line.
    let (end, on_text) = match kind {
        OutOfFlowKind::Fixed => return None,
        OutOfFlowKind::IcbAbsolute => (None, false),
        OutOfFlowKind::AncestorAbsolute(cb) => {
            let end = chain_end(tree, cb)?;
            (Some(end), end != cb)
        }
    };
    // The chain first: it is flagged for a scroll even in a layout where the
    // containing block cannot be measured yet (an inline span's lines are
    // built after the read-back; the re-placement that follows them does not
    // flag).
    let ((ox, oy), (sx, sy)) = chain_to_containing_block(tree, node_id, end, mark)?;
    let cb = ContainingBox::of(tree, kind)?;
    let style = &tree.get_live(node_id)?.computed_style;
    // Percentage margins resolve against the containing block's *width* on
    // both axes, per CSS.
    let x = axis_start(
        (style.left.resolve(cb.width), style.right.resolve(cb.width)),
        (
            style.margin_left.resolve(cb.width),
            style.margin_right.resolve(cb.width),
        ),
        cb.width,
        size.0,
        false,
    );
    let y = axis_start(
        (
            style.top.resolve(cb.height),
            style.bottom.resolve(cb.height),
        ),
        (
            style.margin_top.resolve(cb.width),
            style.margin_bottom.resolve(cb.width),
        ),
        cb.height,
        size.1,
        true,
    );
    // A span's fragment starts wherever its text does, between pixels; a
    // box hung from it goes on the pixel grid, where every box Taffy places
    // already is (and where a browser paints it: Chrome 153 lays the box out
    // at 47.64 and draws its edge at 48). Snapped in the frame of the block
    // holding the line — a box Taffy placed — not in the layout parent's,
    // which may itself be an atomic inline standing between pixels.
    let snap = |v: f32| if on_text { snap_to_pixel(v) } else { v };
    // With both insets `auto` the box keeps Taffy's static position — which
    // CSS *does* take from the flow position in the parent.
    Some((
        x.map_or(taffy_location.0, |x| snap(cb.border_left + x) - ox) + sx,
        y.map_or(taffy_location.1, |y| snap(cb.border_top + y) - oy) + sy,
    ))
}

/// Where a `position: fixed` box goes, as the **viewport** position its
/// `layout` holds: [`axis_start`] against the viewport on an axis with an
/// inset, as [`place_absolute`] places an ICB box — margins added, and
/// between two insets an `auto` margin taking the space the box leaves
/// (#1980, #2002: `inset: 0; margin: auto` centres a sized dialog) — and
/// `statics` (from [`place_fixed_static`]) on an axis with none. `size` is
/// the used border-box size, which the pre-layout bake gave the room between
/// two insets less the margins, under `min-`/`max-` sizes.
///
/// Only a box whose containing block is the viewport comes here: one under an
/// ancestor that contains fixed boxes (#1372) is placed by [`place_absolute`]
/// against that ancestor ([`Node::box_position`] reads `absolute` for it).
pub(crate) fn place_fixed(
    tree: &NodeTree,
    node: &Node,
    size: (f32, f32),
    statics: (Option<f32>, Option<f32>),
) -> (f32, f32) {
    let vp = ContainingBox::viewport(tree);
    let style = &node.computed_style;
    // Percentage margins resolve against the containing block's *width* on
    // both axes, per CSS.
    let margin = |m: LengthPercentageAutoValue| m.resolve(vp.width);
    let x = axis_start(
        (style.left.resolve(vp.width), style.right.resolve(vp.width)),
        (margin(style.margin_left), margin(style.margin_right)),
        vp.width,
        size.0,
        false,
    );
    let y = axis_start(
        (
            style.top.resolve(vp.height),
            style.bottom.resolve(vp.height),
        ),
        (margin(style.margin_top), margin(style.margin_bottom)),
        vp.height,
        size.1,
        true,
    );
    (
        x.or(statics.0).unwrap_or(0.0),
        y.or(statics.1).unwrap_or(0.0),
    )
}

/// `v` on the pixel grid. Out of line on purpose: `f32::round` is a library
/// call on the baseline x86-64 target, and inlined into [`place_absolute`]
/// the compiler computed it for every box and selected afterwards — about
/// 80 instructions per placed box that is hung from no span at all
/// (`rinch-bench`'s `abs_badge_relayout.icb_500`: 2,236,846 instructions
/// inlined, 2,195,839 like this).
#[inline(never)]
pub(super) fn snap_to_pixel(v: f32) -> f32 {
    v.round()
}

/// Whether a box of this `size` is one layout produced, rather than the 0x0
/// a box inside a `display: none` subtree carries (CSS 2.1 §9.2.4) — which
/// must not be dragged onto its containing block. A box with any size is; a
/// real 0x0 box — an anchor with overflowing content — is told from a hidden
/// one by its ancestors, a walk only such a box pays.
pub(crate) fn is_laid_out(tree: &NodeTree, node_id: RawNodeId, size: (f32, f32)) -> bool {
    if size.0 > 0.0 || size.1 > 0.0 {
        return true;
    }
    let mut current = tree.get_live(node_id).and_then(|n| n.parent);
    while let Some(id) = current {
        let Some(node) = tree.get_live(id) else {
            return false;
        };
        if node.computed_style.display == DisplayValue::None {
            return false;
        }
        if id == tree.root_id {
            return true;
        }
        current = node.parent;
    }
    // Not connected to the document.
    false
}

/// Write `node_id`'s placement as `kind` if it is not where it should be:
/// [`place_absolute`] (or [`place_fixed_static`]) for a box whose compute has
/// already been read back, from Taffy's last answer, the lines and the chain
/// as they stand. Returns whether it moved.
fn replace(tree: &mut NodeTree, node_id: RawNodeId, kind: OutOfFlowKind) -> bool {
    let Some(node) = tree.get_live(node_id) else {
        return false;
    };
    let size = (node.layout.width, node.layout.height);
    let at = (node.layout.x, node.layout.y);
    if !is_laid_out(tree, node_id, size) {
        return false;
    }
    let Some(taffy) = tree
        .taffy
        .taffy_of_node(node.id)
        .and_then(|id| tree.taffy.layout(id).ok())
    else {
        return false;
    };
    // Taffy knows nothing of the `vertical-align` of a cell the box stands in,
    // which moves its static position with the cell's other content (#3935).
    let shift = layout_parent(tree, node_id)
        .and_then(|p| tree.get_live(p))
        .map_or(0.0, RinchDocument::cell_kids_shift);
    let location = (taffy.location.x, taffy.location.y + shift);
    let (x, y) = if kind == OutOfFlowKind::Fixed {
        let (x, y) = place_fixed_static(tree, node_id, location);
        (x.unwrap_or(at.0), y.unwrap_or(at.1))
    } else {
        let location = static_location(tree, node_id, Some(kind), location);
        match place_absolute(tree, node_id, kind, location, size, false) {
            Some(placed) => placed,
            None => return false,
        }
    };
    let node = &mut tree.nodes[node_id];
    if node.layout.x == x && node.layout.y == y {
        return false;
    }
    node.layout.x = x;
    node.layout.y = y;
    tree.damage.paint_dirty_nodes.push(node_id);
    true
}

/// Place again every absolute box the read-back placed, now that the boxes
/// between each and its containing block are where they will be painted.
///
/// `read_layout_results` places a box as it reads it, from its ancestors'
/// layouts — but some things on its chain are written **later**: an
/// anonymous block box's own read-back, the position an inline formatting
/// context gives an atomic inline (`inline-block`), where a table cell's
/// `vertical-align` puts its content, and a scroll offset the
/// post-layout clamp pulls in. Each of those four writers says when it
/// actually moved something (`OutOfFlowState::abs_late_moves`); a layout in which
/// none did — nearly every relayout — has every box where the read-back put
/// it and looks at none here. Otherwise every placed box is compared, and one
/// whose chain did not move is not written. Run after the first three, so
/// that the clamp measures the boxes where they are painted (#3935), and
/// again after the clamp, in the order the boxes were read — parents first,
/// so a box inside another placed box sees it where it ends up.
///
/// `resolve_layout`'s text-only path (`!layout_dirty`) calls this as well:
/// it rebuilds dirty inline layouts, which is the second writer, with no
/// read-back (a `text-align` change moves an `inline-block` along its line
/// there). The flag is consumed here, so a later pass does not run on a
/// stale `true`.
pub(crate) fn replace_all(tree: &mut NodeTree) {
    if !std::mem::take(&mut tree.out_of_flow.abs_late_moves)
        || tree.out_of_flow.placed_absolutes.is_empty()
    {
        return;
    }
    // It moves boxes after the scroll ranges may have been measured (the
    // layout's clamp asks for them first), so what those measured goes.
    tree.hit_cache.invalidate();
    tree.invalidation.layout_epoch = tree.invalidation.layout_epoch.wrapping_add(1);
    let placed = std::mem::take(&mut tree.out_of_flow.placed_absolutes);
    tree.perf
        .add(crate::perf::Counter::AbsBoxesVisited, placed.len() as u64);
    for &(id, kind) in &placed {
        replace(tree, id, kind);
    }
    tree.out_of_flow.placed_absolutes = placed;
}

/// `scrolled` has a new scroll offset, and no layout will run for it: place
/// again every absolute box with `scrolled` strictly between it and its
/// containing block, so the box stays where it was — it is not that
/// scroller's content.
///
/// One flag read when `scrolled` is between no placed box and its containing
/// block, which is every scroll of a document whose absolute boxes are all
/// children of their own positioned parent. Otherwise the placed boxes are
/// asked one by one, each classified afresh: a change since the last layout
/// may have moved a box's containing block, and the layout that change owes
/// has not run.
pub(crate) fn replace_after_scroll(tree: &mut NodeTree, scrolled: RawNodeId) {
    if !tree.nodes.get(scrolled).is_some_and(|n| n.on_abs_chain) {
        return;
    }
    let placed = std::mem::take(&mut tree.out_of_flow.placed_absolutes);
    tree.perf
        .add(crate::perf::Counter::AbsBoxesVisited, placed.len() as u64);
    for &(id, _) in &placed {
        let Some(kind) = out_of_flow_kind(tree, id) else {
            continue;
        };
        let between = match kind {
            OutOfFlowKind::IcbAbsolute => scrolled != tree.body_id,
            OutOfFlowKind::AncestorAbsolute(cb) => chain_end(tree, cb) != Some(scrolled),
            OutOfFlowKind::Fixed => false,
        };
        if between && is_box_ancestor(tree, scrolled, id) {
            replace(tree, id, kind);
        }
    }
    tree.out_of_flow.placed_absolutes = placed;
}
