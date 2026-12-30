//! What a box whose whole subtree is drawn anew repaints: one whose
//! `opacity`, `filter` or mask changed, whose place in the paint order did, or
//! whose clip came or went (#1395, #1384, #2222).
//!
//! The subtree is measured as a **group** — what it draws under the clips
//! around it — and each box in it that is drawn apart from it (a `fixed` one,
//! an absolute one that escapes a clip) as a group of its own, where it is.

use super::layer_bounds::{GroupBudget, group_reach, placed_subtree_reach};
use super::*;

/// The boxes with a paint-dirty node (or a removed subtree's parent) under
/// them, built the first time it is asked: such a box's recorded subtree
/// reach describes its old subtree only (#2222).
pub(super) struct DirtyAncestors<'a> {
    tree: &'a NodeTree,
    // The paint-dirty nodes themselves, sorted.
    dirty: std::cell::OnceCell<Vec<RawNodeId>>,
    // Sorted, for a binary search: a reflow's moved rows share a parent, so
    // the list is a handful of ids however many rows moved, and hashing each
    // row was most of what the check cost.
    ids: std::cell::OnceCell<Vec<RawNodeId>>,
}

impl<'a> DirtyAncestors<'a> {
    pub(super) fn new(tree: &'a NodeTree) -> Self {
        Self {
            tree,
            dirty: std::cell::OnceCell::new(),
            ids: std::cell::OnceCell::new(),
        }
    }

    /// Whether something under `id` changed since the last paint.
    pub(super) fn contains(&self, id: RawNodeId) -> bool {
        self.ids
            .get_or_init(|| self.collect())
            .binary_search(&id)
            .is_ok()
    }

    /// Whether neither `id` nor anything under it changed since the last
    /// paint: what that recorded of its subtree still stands.
    pub(super) fn untouched(&self, id: RawNodeId) -> bool {
        self.dirty
            .get_or_init(|| {
                let mut dirty = self.tree.damage.paint_dirty_nodes.clone();
                dirty.sort_unstable();
                dirty
            })
            .binary_search(&id)
            .is_err()
            && !self.contains(id)
    }

    // The anonymous box round a run of inline content is on no `parent`
    // chain of what it holds: each step names its own (`Node::run_box`).
    // `NodeTree::record_subtree_reaches` climbs the same way.
    fn collect(&self) -> Vec<RawNodeId> {
        let tree = self.tree;
        let mut above = Vec::new();
        let mut last = None;
        let starts = tree
            .damage
            .paint_dirty_nodes
            .iter()
            .map(|&d| tree.get(d).map_or((None, None), |n| (n.run_box, n.parent)))
            .chain(
                tree.damage
                    .bar_check_parents
                    .iter()
                    .map(|&p| (None, Some(p))),
            );
        for (run_box, start) in starts {
            above.extend(run_box);
            // A sibling of the last one: its chain is in already.
            if start.is_none() || start == last {
                continue;
            }
            last = start;
            let mut cur = start;
            while let Some(a) = cur {
                above.push(a);
                let node = tree.get(a);
                above.extend(node.and_then(|n| n.run_box));
                cur = node.and_then(|n| n.parent);
            }
        }
        above.sort_unstable();
        above.dedup();
        above
    }
}

/// The group of one box, measured for its damage.
pub(super) struct Group {
    /// What it draws, in the box's own space, before its transform. `None`
    /// for a subtree too large to measure, which holds nothing that escapes
    /// the clips around the box: anything they let through.
    pub(super) bounds: Option<Rect>,
    /// The boxes drawn apart from it.
    pub(super) apart: Vec<RawNodeId>,
}

/// Measures the group of `node_id`, whose border box is at `(ax, ay)`: from
/// the reach its last paint recorded where that still says it, else by a
/// walk. `unfade` measures a box now at `opacity: 0` as though it showed.
/// `None` when nothing bounds it, and the frame repaints in full.
pub(super) fn measure_group(
    tree: &NodeTree,
    dirty: &DirtyAncestors,
    budget: &mut GroupBudget,
    node_id: RawNodeId,
    scale: f64,
    (ax, ay): (f64, f64),
    unfade: bool,
) -> Option<Group> {
    let node = tree.get(node_id)?;
    let painted = node.painted.as_ref();
    let contains = (
        node.establishes_abs_containing_block(),
        node.establishes_fixed_containing_block(),
    );
    let contained = painted.map_or(contains, |p| (p.contains_abs, p.contains_fixed));
    let clip_changed = painted.is_some_and(|p| (p.clips_x, p.clips_y) != node.clip_axes());
    let filtered =
        painted.is_some_and(|p| p.filter_reach > 0.0) || node.computed_style.has_raster_filter();
    if let Some(p) = painted
        && let Some((rect, snap_gain)) = p.whole_reach()
        && contained == contains
        && !clip_changed
        && !filtered
        && p.scroll == node.scroll_offset
        && (node.prev_layout.width, node.prev_layout.height)
            == (node.layout.width, node.layout.height)
        && !dirty.contains(node_id)
    {
        return Some(Group {
            bounds: Some(placed_subtree_reach(rect, snap_gain, scale, ax, ay)),
            apart: Vec::new(),
        });
    }
    let reach = group_reach(
        tree,
        dirty,
        node_id,
        scale,
        (ax, ay),
        clip_changed,
        unfade,
        contained,
        budget,
    )?;
    Some(Group {
        bounds: reach.rect,
        apart: reach.apart,
    })
}

/// Names what each box of `roots` draws as a group, and the boxes drawn apart
/// from those in turn, to `add` (a rect, its clip, how far filters spread it):
/// where each is, and where it was painted, each under its own clips.
/// `old_spread` is how far a filter the changed box has lost spread them.
///
/// Answers `true` when the frame repaints in full: `add` said so, or nothing
/// bounds what one of them draws.
#[allow(clippy::too_many_arguments)]
pub(super) fn add_groups(
    tree: &NodeTree,
    dirty: &DirtyAncestors,
    budget: &mut GroupBudget,
    mut roots: Vec<RawNodeId>,
    scale: f64,
    old_spread: f64,
    unfade: bool,
    add: &mut dyn FnMut(Rect, Option<Rect>, f64) -> bool,
) -> bool {
    let mut seen: HashSet<RawNodeId> = HashSet::new();
    while let Some(id) = roots.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(node) = tree.get_live(id) else {
            continue;
        };
        if !budget.take_group() {
            return true;
        }
        let (x, y, transform) = compute_absolute_position_and_transform(tree, id, scale);
        let Some(group) = measure_group(tree, dirty, budget, id, scale, (x, y), unfade) else {
            return true;
        };
        roots.extend(group.apart);
        let old_reach = node.painted.as_ref().map_or(0.0, |p| p.filter_reach);
        let grow = old_reach as f64 * scale;
        let spread = filter::ancestor_reach(tree, id, scale) + old_spread;
        let now = clip_chain_bounds(tree, id, scale, false);
        let Some(bounds) = group.bounds else {
            // Too large to measure: all that its clips let through.
            let then = clip_chain_bounds(tree, id, scale, true);
            let (Some(now), Some(then)) = (now, then) else {
                return true;
            };
            if add(now, None, spread) || add(then, None, spread) {
                return true;
            }
            continue;
        };
        let bounds = bounds.inflate(grow, grow);
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            continue;
        }
        if add(transform.transform_rect_bbox(bounds), now, spread) {
            return true;
        }
        if node.painted.is_some() {
            let (px, py, pt) = position_and_transform_in(tree, id, scale, Frame::Painted);
            let old = bounds + Vec2::new(px - x, py - y);
            let then = clip_chain_bounds(tree, id, scale, true);
            if add(pt.transform_rect_bbox(old), then, spread) {
                return true;
            }
        }
    }
    false
}

/// The boxes in an inline element's text, which it composites with it and
/// which neither its lines nor a rect of its own reach (#1395): those in it,
/// and in the inline elements in it. An atomic inline (an `inline-flex`
/// button, an icon) is such a box, and has a rect and a subtree of its own.
pub(super) fn boxes_in_inline(tree: &NodeTree, node: &Node) -> Vec<RawNodeId> {
    let mut boxes = Vec::new();
    let mut stack = node.children.clone();
    while let Some(id) = stack.pop() {
        let Some(child) = tree.get_live(id) else {
            continue;
        };
        if child.tag().is_none() {
            continue;
        }
        if flows_in_text(child) || child.computed_style.display == DisplayValue::Contents {
            stack.extend(child.children.iter().copied());
        } else {
            boxes.push(id);
        }
    }
    boxes
}

/// Whether `node` is an inline element whose text is drawn with the lines
/// around it, so that it has no box of its own.
pub(super) fn flows_in_text(node: &Node) -> bool {
    node.computed_style.display == DisplayValue::Inline
        && (node.is_split_inline() || node.layout.width <= 0.0 || node.layout.height <= 0.0)
}
