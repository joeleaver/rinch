//! `position: fixed` and `position: absolute` boxes that escape the clips
//! open around them: which ancestors contain them, the floor a fixed box
//! does not escape ([`FixedFloor`]), and the clips taken off the painter
//! while an escaping entry paints ([`LiftedClips`]).

use super::*;

/// Whether `node` contains a `position: fixed` descendant's paint, so that
/// the clips open around it apply to such a descendant (#549): it is the
/// containing block of a fixed descendant ([`clips_fixed_descendants`]), or a
/// `mask-image` cuts everything under it to its border box. Every other clip
/// between a fixed box and the viewport is escaped.
pub fn contains_fixed_descendants(node: &Node) -> bool {
    node.computed_style.display != DisplayValue::Contents
        && (clips_fixed_descendants(node) || !node.computed_style.mask_image.is_empty())
}

/// Whether `node`'s own `overflow` clip applies to a `position: fixed`
/// descendant (#549): it is that descendant's containing block
/// ([`Node::establishes_fixed_containing_block`]: a `transform`, a `filter`,
/// `contain: paint`, …). Such a descendant reads `absolute`
/// ([`Node::box_position`], #1372) and is clipped as an absolute box is, so
/// no lift ever reaches one; the floor this sets keeps that true for any
/// that would. A `mask-image` is not a containing block (Chrome 155 places a
/// fixed box under one against the viewport and draws it over the masked
/// box's border, outside its padding box): the mask cuts the fixed box to the
/// border box, and the box's own `overflow` is escaped like any other.
pub fn clips_fixed_descendants(node: &Node) -> bool {
    node.establishes_fixed_containing_block()
}

/// Whether a `position: fixed` box under `id` escapes the clips above `id`
/// (#549): one that no box between the two contains
/// ([`contains_fixed_descendants`]). Memoised per node in the tree's hit cache,
/// so the subtree is walked once per generation however many probes or paints
/// ask. Hit testing asks it of a stacking context a probe is clipped away from;
/// paint asks it of a group layer opened under a clip such a box escapes.
pub fn holds_escaping_fixed(tree: &NodeTree, id: crate::node::RawNodeId) -> bool {
    if let Some(e) = tree.hit_cache.escaping_fixed(id) {
        return e;
    }
    let escapes = tree.get_live(id).is_some_and(|node| {
        node.children.iter().any(|&c| {
            tree.get_live(c).is_some_and(|child| {
                child.computed_style.display != DisplayValue::None
                    && (child.box_position() == PositionValue::Fixed
                        || (!contains_fixed_descendants(child) && holds_escaping_fixed(tree, c)))
            })
        })
    });
    tree.hit_cache.store_escaping_fixed(id, escapes);
    escapes
}

/// [`holds_escaping_fixed`], counting only a fixed box that can draw a
/// pixel: one at `opacity: 0` (a closed `Popover`) or a `visibility: hidden`
/// leaf draws none, and paint neither lifts a clip for it
/// ([`fixed_box_draws_nothing`]) nor sinks a group layer under the clips
/// for it ([`GroupLayer`]). The two must agree, or a group is split for a box
/// that draws nothing. Memoised beside the hit tester's bit.
pub(super) fn holds_painted_escaping_fixed(tree: &NodeTree, id: RawNodeId) -> bool {
    if let Some(e) = tree.hit_cache.escaping_fixed_paints(id) {
        return e;
    }
    let escapes = tree.get_live(id).is_some_and(|node| {
        node.children.iter().any(|&c| {
            tree.get_live(c).is_some_and(|child| {
                child.computed_style.display != DisplayValue::None
                    && if child.box_position() == PositionValue::Fixed {
                        !fixed_box_draws_nothing(child)
                    } else {
                        !contains_fixed_descendants(child) && holds_painted_escaping_fixed(tree, c)
                    }
            })
        })
    });
    tree.hit_cache.store_escaping_fixed_paints(id, escapes);
    escapes
}

/// Whether an absolutely positioned box under `id` has its containing block
/// above `id` (#2815): no box between the two establishes one for it, so it
/// escapes the clips paint opens around `id` that belong to that block's
/// descendants (`LiftedClips::lift_absolute`). A fixed box contained by a
/// transformed ancestor counts as such a box when no fixed containing block
/// is between. Memoised per node in the tree's hit cache, like
/// [`holds_escaping_fixed`]. Hit testing asks it of a stacking context a
/// probe is clipped away from, as it asks [`holds_escaping_fixed`].
pub fn holds_escaping_absolute(tree: &NodeTree, id: RawNodeId) -> bool {
    if let Some(e) = tree.hit_cache.escaping_absolute(id) {
        return e;
    }
    fn walk(tree: &NodeTree, id: RawNodeId, abs_open: bool, fixed_open: bool) -> bool {
        let Some(node) = tree.get_live(id) else {
            return false;
        };
        node.children.iter().any(|&c| {
            let Some(child) = tree.get_live(c) else {
                return false;
            };
            if child.computed_style.display == DisplayValue::None {
                return false;
            }
            if child.box_position() == PositionValue::Absolute
                && if child.is_contained_fixed() {
                    fixed_open
                } else {
                    abs_open
                }
            {
                return true;
            }
            let abs_open = abs_open && !child.establishes_abs_containing_block();
            let fixed_open = fixed_open && !child.establishes_fixed_containing_block();
            (abs_open || fixed_open) && walk(tree, c, abs_open, fixed_open)
        })
    }
    let escapes = tree.get_live(id).is_some_and(|node| {
        walk(
            tree,
            id,
            !node.establishes_abs_containing_block(),
            !node.establishes_fixed_containing_block(),
        )
    });
    tree.hit_cache.store_escaping_absolute(id, escapes);
    escapes
}

/// Whether a `position: fixed` box draws nothing whatever its position: it is
/// fully transparent, or hidden with no children that could be shown. Read
/// off its own style only, so it is as cheap as the walks that ask it.
pub(super) fn fixed_box_draws_nothing(node: &Node) -> bool {
    node.computed_style.opacity <= 0.0
        || (node.children.is_empty()
            && matches!(
                node.computed_style.visibility,
                VisibilityValue::Hidden | VisibilityValue::Collapse
            ))
}

/// Sets [`FIXED_FLOOR`] at the layers open now, for as long as it lives: a
/// fixed box painted meanwhile keeps every clip already open (#549). Also
/// taken around a nested paint into a raster of its own (a filter's, a
/// backdrop's), whose layers go on [`OPEN_LAYERS`] above the outer painter's:
/// a lift there must not reach the outer painter's. Taken for
/// a box [`contains_fixed_descendants`] answers for: by
/// [`paint_children_with_stacking`] for a transformed or filtered box, after
/// the box's own clip bracket is pushed, because it is the containing block
/// and its own `overflow` clips the fixed box too; and by [`paint_node`] for a
/// masked one, before it, because a mask is not (the bracket is lifted as
/// before, #545).
pub(super) struct FixedFloor(usize);

impl FixedFloor {
    pub(super) fn here() -> Self {
        let depth = OPEN_LAYERS.with(|l| l.borrow().len());
        FixedFloor(FIXED_FLOOR.with(|f| f.replace(depth)))
    }
}

impl Drop for FixedFloor {
    fn drop(&mut self) {
        FIXED_FLOOR.with(|f| f.set(self.0));
    }
}

/// The clips a `position: fixed` entry escapes, taken off the painter for the
/// length of the entry (#549): every clip from the lowest one above
/// [`FIXED_FLOOR`] to the top of the stack. The layers among them that are not
/// clips — an ancestor stacking context's `opacity` group — stay: they do
/// apply to a fixed descendant, and the fixed box is composited into the
/// group, as CSS does. [`Self::restore`] puts the clips back.
///
/// Where the painter can ([`Painter::lift_clips`], the software painter), the
/// clips are lifted in place: it draws with the clip in force below them, and
/// nothing is popped, pushed or rasterised again, so the lift costs the same
/// whatever the clips are (a rounded one's mask on the software painter cost
/// its area on every push, #2057). Meanwhile the floor is the top of the
/// stack, so a fixed box inside this one lifts only what was opened since.
///
/// Elsewhere (Vello) everything from that lowest clip up is popped, and the
/// layers among them that are not clips pushed again, in order. A non-clip
/// layer is then normally *below* every clip this pops, because the stacking
/// context that opened it sank it under them when it held a fixed box that
/// draws ([`GroupLayer`]); so the group stays whole. Only a layer opened some
/// other way can sit above a lifted clip, and that one is popped and
/// re-pushed: everything drawn into it before the fixed box, the fixed box,
/// and everything after it are then three groups composited one after the
/// other.
pub(super) enum LiftedClips {
    InPlace {
        _floor: FixedFloor,
    },
    Popped {
        popped: Vec<OpenLayer>,
        repushed: usize,
    },
}

impl LiftedClips {
    // Out of line: a fixed entry is rare, and the sequence walk it sits in is
    // hot.
    #[inline(never)]
    pub(super) fn lift(painter: &mut dyn Painter) -> Self {
        let floor = FIXED_FLOOR.with(Cell::get);
        let first = OPEN_LAYERS.with(|l| {
            l.borrow()
                .get(floor..)
                .and_then(|above| above.iter().position(OpenLayer::is_clip))
                .map(|first| floor + first)
        });
        let Some(first) = first else {
            return LiftedClips::Popped {
                popped: Vec::new(),
                repushed: 0,
            };
        };
        Self::lift_from(painter, first)
    }

    /// The clips a `position: absolute` entry whose containing block `cb`
    /// is above the stacking context being painted escapes (#2815): the
    /// run of clips on top of the stack, above [`FIXED_FLOOR`], that are
    /// the `overflow` clips of `cb`'s descendants ([`push_box_clip`]'s
    /// owner tag). The run stops at the first clip that is not one — `cb`'s
    /// own, an ancestor's, a mask's — and the clips below it stay on even
    /// where one of them is escapable too: a lift takes a suffix of the
    /// stack. The layers among the run that are not clips stay, as for a
    /// fixed entry. `None` when there is nothing to lift.
    #[inline(never)]
    pub(super) fn lift_absolute(
        painter: &mut dyn Painter,
        tree: &NodeTree,
        cb: RawNodeId,
    ) -> Option<Self> {
        let floor = FIXED_FLOOR.with(Cell::get);
        let first = OPEN_LAYERS.with(|l| {
            let l = l.borrow();
            let mut first = None;
            for (i, layer) in l.iter().enumerate().skip(floor).rev() {
                if !layer.is_clip() {
                    continue;
                }
                if layer
                    .owner()
                    .is_some_and(|owner| is_strict_descendant(tree, owner, cb))
                {
                    first = Some(i);
                } else {
                    break;
                }
            }
            first
        })?;
        Some(Self::lift_from(painter, first))
    }

    /// Lift every clip from the layer at `first` to the top of the stack.
    fn lift_from(painter: &mut dyn Painter, first: usize) -> Self {
        let len = OPEN_LAYERS.with(|l| l.borrow().len());
        if painter.lift_clips(len - first) {
            return LiftedClips::InPlace {
                _floor: FixedFloor::here(),
            };
        }
        let popped: Vec<OpenLayer> = OPEN_LAYERS.with(|l| l.borrow()[first..].to_vec());
        for _ in &popped {
            painter.pop_layer();
        }
        let mut repushed = 0;
        for layer in popped.iter().filter(|l| !l.is_clip()) {
            layer.push(painter);
            repushed += 1;
        }
        LiftedClips::Popped { popped, repushed }
    }

    #[inline(never)]
    pub(super) fn restore(self, painter: &mut dyn Painter) {
        match self {
            LiftedClips::InPlace { _floor } => {
                drop(_floor);
                painter.restore_lifted_clips();
            }
            LiftedClips::Popped { popped, repushed } => {
                for _ in 0..repushed {
                    painter.pop_layer();
                }
                for layer in &popped {
                    layer.push(painter);
                }
            }
        }
    }
}

/// Whether lifting an absolute entry's clips in place would keep clips on
/// around a `position: fixed` box inside it that it escapes (#2815). A lift
/// in place raises [`FIXED_FLOOR`] to the top of the stack for its length
/// (a nested lift cannot reach under one), so a fixed descendant painted in
/// the absolute entry's own sequence would keep every clip still on below
/// the lifted run — its containing block's ancestors' clips, which the
/// absolute box keeps and a fixed box escapes. Only when there is such a
/// clip and such a box; the absolute entry is then left clipped as before
/// #2815 rather than the fixed box clipped wrongly where it was not.
pub(super) fn absolute_lift_would_trap_a_fixed_box(
    tree: &NodeTree,
    painter: &dyn Painter,
    node_id: RawNodeId,
) -> bool {
    painter.lifts_clips()
        && tree
            .get(node_id)
            .is_some_and(|n| n.creates_stacking_context())
        && holds_painted_escaping_fixed(tree, node_id)
}

/// Whether paint has a clip open now, above [`FIXED_FLOOR`], that an
/// absolute box inside the stacking context `root` escapes when its
/// containing block is above `root` (#2815): the `overflow` clip of a
/// descendant of the nearest ancestor of `root` that contains fixed boxes
/// (or of the body) — the highest such a block can be, so the answer is
/// never `false` where one escapes. Asked by the off-window cull before it
/// prunes a context holding such a box (`layer_bounds`).
pub(super) fn open_clips_an_absolute_escapes(tree: &NodeTree, root: RawNodeId) -> bool {
    let mut cb = tree.body_id;
    let mut at = tree.get(root).and_then(|n| n.parent);
    while let Some(id) = at {
        let Some(n) = tree.get(id) else {
            break;
        };
        if id == tree.body_id || n.establishes_fixed_containing_block() {
            cb = id;
            break;
        }
        at = n.parent;
    }
    let floor = FIXED_FLOOR.with(Cell::get);
    OPEN_LAYERS.with(|l| {
        l.borrow().iter().skip(floor).any(|layer| {
            layer.is_clip()
                && layer
                    .owner()
                    .is_some_and(|owner| is_strict_descendant(tree, owner, cb))
        })
    })
}

/// Whether the box `child`, an entry of the stacking context `root`'s
/// sequence, escapes the `overflow` clip of `clipper`, a box above it (#2815):
/// `child` is absolutely positioned (or a fixed box contained by a
/// transformed ancestor, #1372), its containing block is above `root`, and
/// `clipper` is that block's descendant. Paint lifts such a clip around the
/// entry (`LiftedClips::lift_absolute`); hit testing asks this of the
/// outermost clip a probe is outside of, and enters the entry unclipped when
/// it answers `true`. A `position: fixed` box escapes every clip and is not
/// asked.
pub fn absolute_escapes_clip(
    tree: &NodeTree,
    root: RawNodeId,
    child: &Node,
    clipper: RawNodeId,
) -> bool {
    absolute_containing_block_above(tree, root, child)
        .is_some_and(|cb| is_strict_descendant(tree, clipper, cb))
}

/// Whether `node` is a strict descendant of `ancestor` in the element tree.
fn is_strict_descendant(tree: &NodeTree, node: RawNodeId, ancestor: RawNodeId) -> bool {
    let mut at = tree.get(node).and_then(|n| n.parent);
    while let Some(id) = at {
        if id == ancestor {
            return true;
        }
        at = tree.get(id).and_then(|n| n.parent);
    }
    false
}

/// The containing block of the `position: absolute` box `child`, an entry of
/// `root`'s sequence, when it is **above** `root` (#2815): the clips between
/// the two — `root`'s own bracket, and the chains of the stacking contexts
/// `root` was hoisted through — do not apply to the box, and paint lifts
/// them ([`LiftedClips::lift_absolute`]). `None` when the containing block is
/// `root` or inside it, where the entry's own chain (`Collector::span`,
/// truncated there) is exactly what clips it; and for any box that is not
/// absolute. A fixed box contained by a transformed ancestor reads
/// `absolute` (#1372) and is asked of its fixed containing block. With no
/// containing block at all (the initial one, #204) the body stands in: its
/// clip, and every clip above it, stay on.
///
/// An element with a `clip-path` between the box and its containing block
/// stands in for the block (Chrome 158, #2815's review): the clips above it
/// still apply to the box, so only its descendants' are escaped, and a
/// `clip-path` at `root` or inside it means nothing is lifted. (rinch paints
/// no clip path itself.) A `mask-image` needs no rule here: its border-box
/// clip is on the paint stack untagged, and the lift stops at it.
pub(super) fn absolute_containing_block_above(
    tree: &NodeTree,
    root: RawNodeId,
    child: &Node,
) -> Option<RawNodeId> {
    if child.box_position() != PositionValue::Absolute || root == tree.body_id {
        return None;
    }
    let contained_fixed = child.is_contained_fixed();
    let contains = |n: &Node| {
        (n.computed_style.clip_path && n.computed_style.display != DisplayValue::Contents)
            || if contained_fixed {
                n.establishes_fixed_containing_block()
            } else {
                n.establishes_abs_containing_block()
            }
    };
    let mut passed_root = false;
    let mut at = child.parent;
    while let Some(id) = at {
        let n = tree.get(id)?;
        if id == root {
            if contains(n) {
                return None;
            }
            passed_root = true;
        } else if contains(n) || id == tree.body_id {
            return passed_root.then_some(id);
        }
        at = n.parent;
    }
    None
}
