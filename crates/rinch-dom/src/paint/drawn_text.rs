//! Paint's read of an IFC root's glyphs, with where it draws them, for
//! [`crate::text_residency`]: paint is what decides which text is seen.

use crate::node::{Node, NodeTree, RawNodeId};
use peniko::kurbo::{Affine, Rect};

/// IFC root `node` (`node_id`), whose box grown by its ink is `ink` device px
/// before `transform`, is about to have its glyphs drawn, past every cull
/// paint asks: shape them again if they were evicted, and tell residency
/// where on the target the root can be seen. `ink` is the rect paint's own
/// prune tests (`paint::ink_rect`); through the transform, cut to the window
/// and to the clips open now, it is in the device pixels of a partial
/// frame's damage. Paint's prune lets a root through when that rect meets the
/// damage, the window's cull and the clip cull, each of which holds the cut
/// rect; so a later partial frame whose damage holds all of the rect and that
/// does not reach the root means the root has left the view (or moved, and
/// then its new place is damaged too). A box that is not an IFC root is not
/// read.
pub(super) fn ensure_drawn(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    ink: Rect,
    scale: f64,
    transform: Affine,
) {
    if node.text_layout.is_none() {
        return;
    }
    let mut visible = if transform == Affine::IDENTITY {
        ink
    } else {
        transform.transform_rect_bbox(ink)
    };
    // The window and the clips themselves, not the culls grown by the ink
    // margin: a rect inside both is one the culls let through, and a
    // scroller's damage (its box) can hold it.
    if let Some(vp) = super::VIEWPORT.with(std::cell::Cell::get) {
        visible = visible.intersect(vp.target);
    }
    if let Some(clip) = super::open_clip_cull() {
        let m = super::INK_MARGIN_CSS_PX * scale;
        visible = visible.intersect(clip.inflate(-m, -m));
    }
    crate::text_residency::ensure_drawn(tree, node_id, Some(visible));
}

/// Paint draws IFC root `node_id`'s glyphs somewhere it does not measure
/// here (a degenerate box's overflowing text, a layered span's line, a
/// `background-clip: text` mask): shape them again if they were evicted,
/// and keep the root until a full frame goes by without drawing it.
pub(super) fn ensure_drawn_somewhere(tree: &NodeTree, node_id: RawNodeId) {
    crate::text_residency::ensure_drawn(tree, node_id, None::<Rect>);
}
