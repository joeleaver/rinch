//! Which scroll container an out-of-flow box's overflow belongs to: the
//! scrollable-overflow contribution of a box, and the scroller it is counted
//! in when that is not its parent.

use super::static_position::{is_box_ancestor, layout_parent};
use super::{OutOfFlowKind, chain_end, out_of_flow_kind};
use crate::computed_style::PositionValue;
use crate::node::Node;
use crate::node::NodeTree;
use crate::node::RawNodeId;

/// Whether `child` is part of `parent`'s **scrollable overflow area**
/// (css-overflow-3 §3.1) — the question `paint::scrollbar::content_extents`
/// asks of every child box of a scroll container: a direct child, or a box
/// reached through `display: contents` children, for which `parent_id` is
/// still the scroll container (a wrapper generates no box, so it contains
/// nothing; issue #396).
///
/// A box swells its parent's scroll range only when that parent is its
/// containing block. The two out-of-flow positions therefore need the same walk
/// [`out_of_flow_kind`] does, and for the same reason: Taffy laid the box out
/// against its direct parent, which is not where CSS says it lives.
///
/// * **`position: fixed` never contributes.** It resolves against the viewport,
///   so nothing below the viewport scrolls to reach it. Measured in Chrome: an
///   `overflow: auto` div holding a viewport-filling fixed child reports
///   `scrollWidth == clientWidth` and grows no bar. rinch counted it, so a
///   closed `Drawer` — `position: fixed`, and since #751/#761 still rendered —
///   made an `overflow: auto` ancestor paint two scrollbars (issue #765).
/// * **`position: absolute` contributes only when its containing block is
///   `parent` or below it**: walking its DOM ancestors up to `parent`, one of
///   them is positioned or transformed
///   ([`Node::establishes_abs_containing_block`]), or `parent` *is* the
///   initial containing block, which in rinch is the `<html>` box. Below
///   `parent` that walk crosses only `display: contents` wrappers, which
///   establish nothing, and — for a box hoisted into its host out of a flowed
///   inline element (#591) — the inline elements between them, one of which
///   may be a `position: relative` span: its containing block, and itself
///   `parent`'s content (issue #1049). Those are exactly
///   [`out_of_flow_kind`]'s two stopping conditions, deliberately — an absolute
///   whose containing block is further up escapes this box's scroll range in
///   CSS (measured in Chrome: a static `overflow: auto` div inside a
///   `position: relative` wrapper reports no overflow for an absolute child),
///   and the two answers must not drift apart.
/// * **Everything else contributes**, `visibility: hidden` included: it still
///   generates a box, and Chrome still counts it (700×500 of
///   `scrollWidth`/`scrollHeight`). `display: none` generates none, and its
///   zeroed layout rect already contributes nothing without a special case.
///
/// Note this is *narrower* than "is the box in flow": a `relative` box is
/// out of flow for nobody and contributes normally, and so does a float.
///
/// The caller stops at the first box, so a box skipped here — and an
/// absolute box below the first box at all — is measured by the scroll
/// container [`overflow_scroller`] names instead, from
/// `OutOfFlowState::overflow_absolutes` (issue #770). Before #770 it was measured
/// by nobody, and before #765 by the *wrong* container, which is what grew the
/// phantom bar #765 was filed for.
pub(crate) fn contributes_to_scrollable_overflow(
    tree: &NodeTree,
    parent_id: RawNodeId,
    child: &Node,
) -> bool {
    // `box_position`: a fixed box contained by a transformed ancestor is
    // part of that ancestor's chain as an absolute box is (#1372).
    match child.box_position() {
        PositionValue::Fixed => false,
        PositionValue::Absolute => {
            let establishes: fn(&Node) -> bool = if child.fixed_contained {
                Node::establishes_fixed_containing_block
            } else {
                Node::establishes_abs_containing_block
            };
            // Walk the box's DOM ancestors up to and including the container,
            // exactly as `out_of_flow_kind` walks them: the first one that
            // establishes a containing block is at or below the container, so
            // the box is in its containing-block chain. Below the container
            // the chain holds only boxes the walk does not stop at — `display:
            // contents` wrappers (which establish nothing) and, for a box
            // hoisted into its host (#591), the flowed inline elements it was
            // hoisted out of, any of which may be `position: relative`
            // (issue #1049).
            let mut current = child.parent;
            while let Some(id) = current {
                if id == parent_id {
                    return id == tree.html_id
                        || id == tree.root_id
                        || tree.get(id).is_some_and(establishes);
                }
                let Some(ancestor) = tree.get_live(id) else {
                    return false;
                };
                if establishes(ancestor) {
                    return true;
                }
                current = ancestor.parent;
            }
            // The container is not a DOM ancestor of the box; nothing the
            // walk can reach puts the box in its chain.
            false
        }
        _ => true,
    }
}

/// The scroll container whose **scrollable overflow** the absolute box
/// `node_id` (of kind `kind`, [`out_of_flow_kind`]'s answer) is part of
/// (css-overflow-3 §2.2, issue #770): the nearest box at or above its
/// containing block that clips — when that box is a scroll container
/// (`overflow` `hidden`, `scroll` or `auto` on either axis). The box scrolls
/// with that container and with no box below it: a scroll container between
/// the box and its containing block does not carry it (the box escapes it),
/// and neither does one above the first scroll container (that one clips it).
///
/// * The containing block is the box's own layout parent (`kind` `None`), an
///   ancestor further up, or — for a positioned inline span (#631) — the
///   block container whose lines hold the span ([`chain_end`]).
/// * Above it the walk follows the **containing-block chain**, not the DOM: an
///   in-flow box's overflow is its parent's, but an `absolute` box on the way
///   passes it to *its* containing block (Chrome 156: under an absolute box
///   that escapes a static scroller, an absolute grandchild escapes it too),
///   and a `fixed` one to the viewport, which scrolls nothing (a `fixed`
///   `Drawer`'s absolute panel scrolls no ancestor of the drawer).
/// * A box that clips without scrolling (`overflow: clip`) ends the walk with
///   no container: what overflows it is clipped away, and nothing above
///   scrolls to reach it (Chrome 156: an `overflow: auto` box above an
///   `overflow: clip` one holding a 400x500 absolute reports no overflow).
///   Not modelled: `clip` on one axis with `visible` on the other, which
///   clips that axis alone.
/// * The **initial containing block**, and a walk that reaches it, belongs
///   to the page's scroll — in rinch the `<body>`'s (the UA sheet gives it
///   `overflow-y: auto`; its scroll is the one that carries an ICB box,
///   [`chain_to_containing_block`](super::place::chain_to_containing_block)) when the body is a scroll container and
///   holds the box, and the `<html>` box otherwise. Chrome scrolls the
///   viewport, which in rinch is the body (measured: the issue's 700x1500
///   absolute under a static `overflow: auto` div is
///   `documentElement.scrollHeight` 1500).
/// * `position: fixed` has none: the viewport does not scroll.
///
/// `None` also for a box the tree does not connect.
pub(crate) fn overflow_scroller(
    tree: &NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
) -> Option<RawNodeId> {
    let mut up = overflow_continues_at(tree, node_id, kind)?;
    while let Some(id) = up {
        if id == tree.html_id || id == tree.root_id {
            break;
        }
        let node = tree.get(id)?;
        let (clip_x, clip_y) = node.clip_axes();
        if clip_x || clip_y {
            return is_scroll_container(node).then_some(id);
        }
        up = match node.box_position() {
            PositionValue::Fixed => return None,
            PositionValue::Absolute => overflow_continues_at(tree, id, out_of_flow_kind(tree, id))?,
            _ => Some(node.parent?),
        };
    }
    // The initial containing block: the page's scroll.
    let body_scrolls = tree.get(tree.body_id).is_some_and(|body| {
        let (clip_x, clip_y) = body.clip_axes();
        (clip_x || clip_y) && is_scroll_container(body)
    });
    if body_scrolls && is_box_ancestor(tree, tree.body_id, node_id) {
        Some(tree.body_id)
    } else {
        Some(tree.html_id)
    }
}

/// Where the overflow of the out-of-flow box `node_id` (of kind `kind`) goes
/// on from: `Some(Some(block))` the box its containing block is (or, for an
/// inline span, the block holding its line), `Some(None)` the initial
/// containing block, `None` nowhere — the viewport of a `fixed` box, or a
/// tree that does not connect.
fn overflow_continues_at(
    tree: &NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
) -> Option<Option<RawNodeId>> {
    match kind {
        Some(OutOfFlowKind::Fixed) => None,
        Some(OutOfFlowKind::IcbAbsolute) => Some(None),
        Some(OutOfFlowKind::AncestorAbsolute(cb)) => Some(Some(chain_end(tree, cb)?)),
        None => Some(Some(layout_parent(tree, node_id)?)),
    }
}

/// `overflow` `hidden`, `scroll` or `auto` on either axis — a scroll
/// container, asked of a box [`Node::clip_axes`] says clips.
pub(crate) fn is_scroll_container(node: &Node) -> bool {
    use crate::computed_style::OverflowValue as O;
    let scrolls = |v: O| matches!(v, O::Hidden | O::Scroll | O::Auto);
    scrolls(node.computed_style.overflow_x) || scrolls(node.computed_style.overflow_y)
}
