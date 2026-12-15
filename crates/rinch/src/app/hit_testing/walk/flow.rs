//! A plain box's children: the ones not hoisted to an ancestor's sequence,
//! in reverse tree order.
//!
//! [`probe_flow`] is on the walk's path once per level that is not a
//! stacking root, so it keeps only its children and the loop across the call
//! into the level below; whether to enter a child is [`may_hit`], and a run
//! painted in phases is [`phased_hit`] (#3554).

use super::super::extent::flow_subtree_may_contain;
use super::super::paint_order::{in_relative_split_inline, phased_run_hit};
use super::super::probe::Probe;
use super::{Frame, Level, hit_test_node};
use rinch_dom::stacking::paints_at_stacking_root;

/// Probe the children of `node`, which is not a stacking root and whose clip,
/// if it has one, the probe point is inside.
///
/// The boxes in a relative split inline first (`lifted`). A run painted in
/// Appendix E phases (#2276): its lines and floats are over every child's
/// background, so after the lifted boxes they answer first, and the plain
/// walk is the backgrounds pass.
pub(super) fn probe_flow<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    node: &rinch_dom::Node,
    level: &Level,
) -> Option<u64> {
    let f = &level.frame;
    // The children's origin: the node's scrolled content origin.
    let ox = f.nx - node.scroll_offset.0 as f32;
    let oy = f.ny - node.scroll_offset.1 as f32;
    let kids = rinch_dom::RinchDocument::box_tree_children(&tree.nodes, node.id);
    let phased = rinch_dom::paint::run_paints_in_phases(tree, node);
    for lifted in [true, false] {
        if phased && !lifted {
            let hit = phased_hit(probe, tree, &kids, ox, oy, level);
            if hit.is_some() {
                return hit;
            }
        }
        let mut i = kids.len();
        while i > 0 {
            i -= 1;
            if may_hit(tree, kids[i], lifted, ox, oy, f.x, f.y) {
                let hit = hit_test_node(probe, tree, kids[i], ox, oy, f.x, f.y, f.vx, f.vy, None);
                if hit.is_some() {
                    return hit;
                }
            }
        }
    }
    None
}

/// Whether the walk enters child `child_id` in the pass for `lifted` boxes
/// (or the others): one painted at a stacking root, an IFC's stretched text,
/// one of the other pass, and one whose flow subtree reaches nowhere near the
/// point are not.
///
/// A function of its own (#3554), so in a debug build, which never inlines,
/// its locals are not held by [`probe_flow`] while the walk is below it. It
/// runs once per child the walk passes over, so a release build inlines it:
/// out of line, it and the sequence walk's per-entry helpers cost
/// `shell::pointer_move_warm` 24% more instructions.
#[inline]
fn may_hit(
    tree: &rinch_dom::NodeTree,
    child_id: u64,
    lifted: bool,
    ox: f32,
    oy: f32,
    x: f32,
    y: f32,
) -> bool {
    let Some(child) = tree.get_live(child_id) else {
        return false;
    };
    // An IFC text node's layout is stretched to the whole container
    // (write_inline_positions, for scroll-height): see `entry_clip`.
    !(paints_at_stacking_root(child)
        || (child.is_text() && child.ifc_root.is_some())
        || in_relative_split_inline(tree, child) != lifted)
        && flow_subtree_may_contain(tree, child, ox, oy, x, y)
}

/// The children's run, painted in phases, probed as one (#2276).
#[inline(never)]
fn phased_hit<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    kids: &[u64],
    ox: f32,
    oy: f32,
    level: &Level,
) -> Option<u64> {
    let Frame { x, y, vx, vy, .. } = level.frame;
    phased_run_hit(
        probe,
        tree,
        kids.iter().map(|&id| (id, ox, oy)),
        x,
        y,
        vx,
        vy,
    )
}
