//! The static position of an out-of-flow box — where it would have been in
//! flow — for an axis with no inset: in a block, among lines, in a flex or
//! grid container. The room it may take there is `static_anchor.rs`'s.

use super::inline_rect::inline_host;
use super::place::{chain_to_containing_block, is_laid_out, snap_to_pixel};
use super::static_anchor::{Align, grid_alignment};
use super::{ContainingBox, OutOfFlowKind, chain_end, out_of_flow_kind};
use crate::RinchDocument;
use crate::computed_style::ComputedStyle;
use crate::computed_style::DisplayValue;
use crate::computed_style::LengthPercentageAutoValue;
use crate::computed_style::PositionValue;
use crate::node::NodeTree;
use crate::node::RawNodeId;

/// Whether an axis of `style` has both insets `auto`, so that the box keeps
/// its static position there: `(horizontal, vertical)`.
pub(crate) fn static_axes(style: &ComputedStyle) -> (bool, bool) {
    let auto = |v: LengthPercentageAutoValue| v.resolve(0.0).is_none();
    (
        auto(style.left) && auto(style.right),
        auto(style.top) && auto(style.bottom),
    )
}

/// The nearest ancestor of `node_id` in the box tree that generates a box:
/// the one its `layout` is relative to. (A `display: contents` wrapper is in
/// the chain and has none.)
pub(crate) fn layout_parent(tree: &NodeTree, node_id: RawNodeId) -> Option<RawNodeId> {
    let mut current = RinchDocument::box_tree_parent(&tree.nodes, node_id)?;
    loop {
        let node = tree.get_live(current)?;
        if node.computed_style.display != DisplayValue::Contents {
            return Some(current);
        }
        current = RinchDocument::box_tree_parent(&tree.nodes, current)?;
    }
}

/// The static position of the out-of-flow box `node_id` **in a line**, as an
/// offset from its layout parent's border box, margins not added — or `None`
/// when no inline formatting context holds one for it and Taffy's answer
/// (after its preceding in-flow sibling) is the static position.
///
/// The lines say where the box would have been (`InlineLayout::out_of_flow`,
/// `ifc::resolve_out_of_flow_marks`); the box's own style says which of the
/// two answers is its: in the line for a box that was inline-level before
/// `position` blockified it (#634), below it for a block-level one (#632).
///
/// `RareLayout::static_ifc_root` is only a hint: the root must still hold lines,
/// with the box among their content. (A box moved elsewhere is not left in
/// them: every verb that moves a node drops the lines of the context it
/// left.) The lines' host is the box's layout parent — the block container
/// an out-of-flow box among inline content is laid out in ([`inline_host`]).
pub(super) fn inline_static_position(tree: &NodeTree, node_id: RawNodeId) -> Option<(f32, f32)> {
    let node = tree.get_live(node_id)?;
    let (root_id, index) = node.rare_layout().static_ifc_root?;
    let inline = tree.get(root_id)?.text_layout.as_ref()?;
    // By index, not by search: a paragraph of N such boxes is looked at N
    // times per layout (`abs_static_lookup_steps`).
    tree.perf.bump(crate::perf::Counter::AbsStaticLookupSteps);
    let mark = inline.out_of_flow.get(index).filter(|m| m.id == node_id)?;
    let (_, (ox, oy)) = inline_host(tree, root_id)?;
    let (x, y) = if node.computed_style.inline_level_before_blockify {
        mark.inline
    } else {
        (mark.block_x, mark.block_y)
    };
    // On the pixel grid, where Taffy puts every box (and Chrome paints this
    // one: laid out at 39.33, its edge drawn at 39).
    Some((snap_to_pixel(ox + x), snap_to_pixel(oy + y)))
}

/// Where the out-of-flow box `node_id` would have been in the flow, relative
/// to its layout parent's border box and with its own margins added — what
/// an axis with both insets `auto` keeps (CSS 2.1 §10.3.7, §10.6.4).
/// `taffy_location` is Taffy's answer, which stands unless the box sits among
/// inline content ([`inline_static_position`]).
///
/// One flag read for a box no line holds a place for, which is every box
/// outside inline content.
#[inline]
pub(crate) fn static_location(
    tree: &NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
    taffy_location: (f32, f32),
) -> (f32, f32) {
    let Some(node) = tree.nodes.get_live(node_id) else {
        return taffy_location;
    };
    if node.rare_layout().static_ifc_root.is_none() {
        // A grid container that is not the box's containing block aligns
        // it in its content box (#1986); one with an inset on each axis
        // has no use for it, and stops at the style read.
        if kind.is_some() && static_axes(&node.computed_style) != (false, false) {
            return static_location_in_grid(tree, node_id, taffy_location)
                .unwrap_or(taffy_location);
        }
        return taffy_location;
    }
    static_location_among_lines(tree, node_id, kind).unwrap_or(taffy_location)
}

/// [`static_location`] for an out-of-flow child of a **grid** container that
/// is not its containing block: aligned as the sole grid item of an area
/// whose edges are the grid's **content** edges, whatever its grid
/// placement (css-grid-1 §9.4) — by its own `justify-self`/`align-self`,
/// else the grid's `justify-items`/`align-items`, `normal` and `stretch` as
/// the start. Taffy aligns it in the grid's padding box (or in its placed
/// area), which is right only when the grid *is* the containing block
/// (#1986; Chrome 157: `justify-items: center` in a 400px grid with
/// `padding-left: 11px` centres a 40px box at 11 + (389 - 40) / 2 past the
/// grid's border, not at (400 - 40) / 2). `None` when the layout parent is
/// not a grid.
#[inline(never)]
fn static_location_in_grid(
    tree: &NodeTree,
    node_id: RawNodeId,
    taffy_location: (f32, f32),
) -> Option<(f32, f32)> {
    let parent = tree.get_live(layout_parent(tree, node_id)?)?;
    if !matches!(
        parent.computed_style.display,
        DisplayValue::Grid | DisplayValue::InlineGrid
    ) {
        return None;
    }
    let node = tree.get_live(node_id)?;
    let (horizontal, vertical) = static_axes(&node.computed_style);
    let (pt, nt) = (
        tree.taffy.taffy_of_node(parent.id)?,
        tree.taffy.taffy_of_node(node.id)?,
    );
    let (pl, own) = (tree.taffy.layout(pt).ok()?, tree.taffy.layout(nt).ok()?);
    let (ps, ns) = (tree.taffy.style(pt).ok()?, tree.taffy.style(nt).ok()?);
    // Where in the content box, start to end, as a fraction of the room.
    let fraction = |a: Option<taffy::AlignItems>| match grid_alignment(a) {
        Align::Start => 0.0,
        Align::Center => 0.5,
        Align::End => 1.0,
    };
    let along = |start: f32, end: f32, size: f32, m: (f32, f32), f: f32| {
        start + (end - start - size - m.0 - m.1) * f + m.0
    };
    let x = along(
        pl.border.left + pl.padding.left,
        pl.size.width - pl.border.right - pl.padding.right,
        own.size.width,
        (own.margin.left, own.margin.right),
        fraction(ns.justify_self.or(ps.justify_items)),
    );
    let y = along(
        pl.border.top + pl.padding.top,
        pl.size.height - pl.border.bottom - pl.padding.bottom,
        own.size.height,
        (own.margin.top, own.margin.bottom),
        fraction(ns.align_self.or(ps.align_items)),
    );
    Some((
        if horizontal { x } else { taffy_location.0 },
        if vertical { y } else { taffy_location.1 },
    ))
}

/// [`static_location`] for a box some lines were built around. Out of line:
/// the caller is the read-back of every placed box, nearly all of which
/// stop at the flag.
#[inline(never)]
fn static_location_among_lines(
    tree: &NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
) -> Option<(f32, f32)> {
    // A box with an inset on each axis has no use for it.
    let (horizontal, vertical) = static_axes(&tree.nodes[node_id].computed_style);
    if !horizontal && !vertical {
        return None;
    }
    let (x, y) = inline_static_position(tree, node_id)?;
    // Percentage margins are of the containing block's width, on both axes.
    let basis = match kind {
        Some(kind) => ContainingBox::of(tree, kind),
        None => layout_parent(tree, node_id).and_then(|p| ContainingBox::of_ancestor(tree, p)),
    }
    .map_or(0.0, |cb| cb.width);
    let style = &tree.nodes[node_id].computed_style;
    Some((
        x + style.margin_left.resolve(basis).unwrap_or(0.0),
        y + style.margin_top.resolve(basis).unwrap_or(0.0),
    ))
}

/// Where the box holding `node_id` starts in the viewport **with nothing
/// scrolled**: the sum of the layouts above it. A `position: fixed` box's
/// static position is measured there (Chrome 153: shown inside a scroller
/// already scrolled by 40, it sits where it would with the scroller at 0),
/// and no scroll moves it afterwards.
///
/// The sum ends at a fixed ancestor, whose own `layout` is a viewport
/// position. An absolute ancestor placed against a non-parent containing
/// block carries, in its `layout`, the scroll of the boxes between the two
/// ([`place_absolute`](super::place_absolute)); that is taken off again.
pub(super) fn unscrolled_parent_origin(tree: &mut NodeTree, node_id: RawNodeId) -> (f32, f32) {
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    let mut current = RinchDocument::box_tree_parent(&tree.nodes, node_id);
    while let Some(id) = current {
        let Some(node) = tree.get_live(id) else { break };
        let (dx, dy) = crate::paint::ifc_content_box_offset(tree, node);
        x += node.layout.x + dx;
        y += node.layout.y + dy;
        match node.box_position() {
            PositionValue::Fixed => break,
            PositionValue::Absolute => {
                let end = match out_of_flow_kind(tree, id) {
                    Some(OutOfFlowKind::IcbAbsolute) => Some(None),
                    Some(OutOfFlowKind::AncestorAbsolute(cb)) => chain_end(tree, cb).map(Some),
                    _ => None,
                };
                if let Some(end) = end
                    && let Some((_, (sx, sy))) = chain_to_containing_block(tree, id, end, false)
                {
                    x -= sx;
                    y -= sy;
                }
            }
            _ => {}
        }
        current = RinchDocument::box_tree_parent(&tree.nodes, id);
    }
    (x, y)
}

/// Where a `position: fixed` box goes on each axis that has both insets
/// `auto` — its static position, as a **viewport** coordinate, which is what
/// a fixed box's `layout` holds (issue #633). `None` on an axis with an
/// inset, which the read-back resolves against the viewport itself.
///
/// `taffy_location` is where Taffy put the box in its layout parent.
pub(crate) fn place_fixed_static(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    taffy_location: (f32, f32),
) -> (Option<f32>, Option<f32>) {
    let Some(node) = tree.get_live(node_id) else {
        return (None, None);
    };
    let (horizontal, vertical) = static_axes(&node.computed_style);
    if !horizontal && !vertical {
        return (None, None);
    }
    let (sx, sy) = static_location(tree, node_id, Some(OutOfFlowKind::Fixed), taffy_location);
    let (ox, oy) = unscrolled_parent_origin(tree, node_id);
    (horizontal.then_some(ox + sx), vertical.then_some(oy + sy))
}

/// The lines holding (or no longer holding) `node_id`'s static position have
/// just been built, after the box was read back: put it where they say.
///
/// A box [`out_of_flow_kind`] classifies was recorded by the read-back and
/// is placed again by [`replace_all`](super::replace_all), which this asks for. One it does not
/// — an absolute box whose layout parent is its containing block, Taffy's
/// own answer — is in no list, and is written here.
pub(crate) fn place_static_after_lines(tree: &mut NodeTree, node_id: RawNodeId) {
    let Some(node) = tree.get_live(node_id) else {
        return;
    };
    // An outside list marker has no static position to keep: its place is
    // `crate::list_marker`'s (#1356).
    if node.outside_marker.is_some() {
        return;
    }
    let (horizontal, vertical) = static_axes(&node.computed_style);
    if !horizontal && !vertical {
        return;
    }
    if out_of_flow_kind(tree, node_id).is_some() {
        tree.out_of_flow.abs_late_moves = true;
        return;
    }
    if node.box_position() != PositionValue::Absolute
        || !is_laid_out(tree, node_id, (node.layout.width, node.layout.height))
    {
        return;
    }
    let Some(taffy) = tree
        .taffy
        .taffy_of_node(node.id)
        .and_then(|id| tree.taffy.layout(id).ok())
    else {
        return;
    };
    let (sx, sy) = static_location(tree, node_id, None, (taffy.location.x, taffy.location.y));
    let node = &mut tree.nodes[node_id];
    let x = if horizontal { sx } else { node.layout.x };
    let y = if vertical { sy } else { node.layout.y };
    if node.layout.x == x && node.layout.y == y {
        return;
    }
    node.layout.x = x;
    node.layout.y = y;
    tree.damage.paint_dirty_nodes.push(node_id);
    // A box placed against a containing block further up, from inside this
    // one, was placed from where this one stood.
    tree.out_of_flow.abs_late_moves = true;
}

/// Whether `ancestor` is on `node_id`'s box-tree parent chain.
pub(super) fn is_box_ancestor(tree: &NodeTree, ancestor: RawNodeId, node_id: RawNodeId) -> bool {
    let mut current = RinchDocument::box_tree_parent(&tree.nodes, node_id);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = RinchDocument::box_tree_parent(&tree.nodes, id);
    }
    false
}
