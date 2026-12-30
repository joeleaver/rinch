//! What a change that composites a whole subtree anew repaints, for damage:
//! an `opacity`, a `filter`, a mask, or a new place in the paint order.

use peniko::kurbo::{Affine, Rect};

use super::{Extent, MAX_DAMAGE_DEPTH, MAX_DAMAGE_VISITS, Walk};
use crate::node::{NodeTree, RawNodeId};
use crate::paint::recomposited::DirtyAncestors;
use crate::paint::{holds_escaping_absolute, holds_escaping_fixed};

/// The group one box and its descendants are drawn as.
pub(in crate::paint) struct GroupReach {
    /// What the subtree draws under the clips around it, in the box's own
    /// space, empty when that is nothing;
    /// `None` when there was too much to measure and nothing in `apart`.
    pub(in crate::paint) rect: Option<Rect>,
    /// The boxes in it that are drawn somewhere else, or that a clip in or
    /// around the subtree may not cut: `fixed` ones, and absolute ones whose
    /// containing block is past such a clip. Each is a group to ask about in
    /// its own right, where it is.
    pub(in crate::paint) apart: Vec<RawNodeId>,
}

/// The nodes one changed box's groups may visit between them, however many
/// boxes are drawn apart from it.
pub(in crate::paint) struct GroupBudget(u32);

impl GroupBudget {
    /// What placing a box costs, in nodes: its position and its clips are
    /// found by climbing to the body.
    const GROUP: u32 = 8;

    pub(in crate::paint) fn new() -> Self {
        Self(MAX_DAMAGE_VISITS)
    }

    /// Pays for placing one more group; `false` when nothing is left.
    pub(in crate::paint) fn take_group(&mut self) -> bool {
        self.0 = self.0.saturating_sub(Self::GROUP);
        self.0 > 0
    }
}

/// The [`GroupReach`] of `node_id`, whose border box is at `(x, y)`.
///
/// `skip_root_clip` leaves the box's own clip out, for one whose clipping
/// changed; `contained` is whether the box contained absolute and fixed boxes
/// when it was painted, as well as now. A box at `opacity: 0` is measured as
/// though it showed when `unfade` is set. A box in it that nothing touched
/// since the last paint (`dirty`) is not entered where that paint recorded
/// all it draws: the walk visits what changed and what is beside it.
///
/// `None` past the `budget`, when something in the subtree
/// may be drawn anywhere. A subtree that large which holds no such box
/// answers a `rect` of `None`: it may reach any pixel its clips let through.
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn group_reach(
    tree: &NodeTree,
    dirty: &DirtyAncestors,
    node_id: RawNodeId,
    scale: f64,
    (x, y): (f64, f64),
    skip_root_clip: bool,
    unfade: bool,
    contained: (bool, bool),
    budget: &mut GroupBudget,
) -> Option<GroupReach> {
    let node = tree.get(node_id)?;
    let mut walk = Walk {
        for_damage: true,
        collected: Some(Vec::new()),
        untouched: Some(dirty),
        budget: budget.0,
        max_depth: MAX_DAMAGE_DEPTH,
        unfade_root: unfade,
        root_contained: contained,
        ..Walk::new(tree, scale, skip_root_clip, false)
    };
    let extent = walk.node(
        node_id,
        x - node.layout.x as f64 * scale,
        y - node.layout.y as f64 * scale,
        Affine::IDENTITY,
        true,
        0,
    );
    budget.0 = walk.budget;
    let newly_contains = walk.newly_contains(node);
    let apart = walk.collected.unwrap_or_default();
    match extent {
        Extent::Nothing => Some(GroupReach {
            rect: Some(Rect::new(x, y, x, y)),
            apart,
        }),
        Extent::Within(r) => Some(GroupReach {
            rect: Some(r),
            apart,
        }),
        Extent::Unknown | Extent::Escapes => {
            let bounded = !holds_escaping_fixed(tree, node_id)
                && !holds_escaping_absolute(tree, node_id)
                && !newly_contains;
            bounded.then_some(GroupReach {
                rect: None,
                apart: Vec::new(),
            })
        }
    }
}
