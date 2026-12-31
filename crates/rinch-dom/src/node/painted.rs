//! What a node was last painted with ([`PaintedState`], [`PaintedTransform`],
//! [`SubtreeReach`]) and snapping to the device pixel grid.

use super::{Node, RawNodeId};

/// What a node was last painted with, besides its box ([`Node::painted`]).
#[derive(Clone, Debug, Default)]
pub struct PaintedState {
    /// How far the node's **own** ink reached past its border box, in CSS px:
    /// `[left, top, right, bottom]` — the largest of its shadows, `outline`,
    /// text stroke and inline content, plus the spread of its `filter`
    /// (`paint::ink_outsets_in`). Its descendants carry their own.
    pub ink: [f32; 4],
    /// The node's own transform, with its origin resolved against the box it
    /// was painted in. `None` for the identity.
    pub transform: Option<Box<PaintedTransform>>,
    /// Whether the node clipped its content on the x axis
    /// ([`Node::clips_overflow_x`], and a box to clip with: not
    /// `display: contents`). Per-axis (#535) rather than one `clips: bool`,
    /// because `crate::paint::clip_chain_bounds` needs to know which axis a
    /// painted ancestor bounded, not merely whether it bounded either.
    pub clips_x: bool,
    /// [`Self::clips_x`], for `overflow-y`.
    pub clips_y: bool,
    /// Its `position`, which decides which clippers above it it escapes.
    pub position: crate::computed_style::PositionValue,
    /// Whether it was a containing block for absolute descendants
    /// ([`Node::establishes_abs_containing_block`]), which ends their escape.
    pub contains_abs: bool,
    /// Whether it was a `position: fixed` box contained by an ancestor
    /// ([`Node::is_contained_fixed`], #1372): its `position` above reads
    /// `absolute`, and only [`Self::contains_fixed`] ends its escape.
    pub contained_fixed: bool,
    /// Whether it was a containing block for fixed descendants
    /// ([`Node::establishes_fixed_containing_block`]).
    pub contains_fixed: bool,
    /// Where it sat in the paint order ([`crate::stacking::PaintOrderKey`]).
    /// A node whose answer has changed since owes the damage everything its
    /// subtree paints, not only its own rect (#1384).
    pub order: crate::stacking::PaintOrderKey,
    /// Its unrounded Taffy rect `[x, y, width, height]` when painted
    /// (`unrounded_rect`; `None` for a box with no Taffy node), written by
    /// [`NodeTree::consume_paint_dirty`](super::NodeTree::consume_paint_dirty). A scroller's range is measured from
    /// it (#2116), so a change that leaves the rounded `layout` alone can
    /// still move a bar: `paint::bar_watch_scrollers` compares it.
    pub unrounded: Option<[f32; 4]>,
    /// How far its `filter` spread its whole stacking context's ink, in CSS
    /// px (the largest side of `paint::filter::list_outsets`; `0` for a
    /// list that moves no pixel, #2719): a filter change damages the
    /// subtree's extent grown by the old reach as well as the new.
    pub filter_reach: f32,
    /// Its scroll offset when painted: a scroll moves its content without
    /// moving a descendant box, so a recorded [`Self::subtree_reach`] is
    /// kept only while it holds.
    pub scroll: (f64, f64),
    /// What its subtree painted, as `paint::layer_bounds::measure_subtree_reach`
    /// measured it right after the paint (#2222). It is about **that paint**,
    /// and only the consume of one writes it. `None` when not measured, or
    /// not known to hold of the newest paint: a node under it changed, or its
    /// own size, scroll offset, ink or clip, or the whole document was
    /// restyled. A box that only moved keeps it, which is what lets a reflow
    /// that shifts a long list damage each moved row without walking its
    /// subtree. What the subtree reaches *now* is asked of
    /// `Node::kept_reach`.
    pub subtree_reach: Option<SubtreeReach>,
    /// What [`Self::subtree_reach`] does not say of the subtree, which a
    /// change that composites all of it has to know (#1395).
    pub reach_apart: ReachApart,
    /// Whether its lines reached past it: a box of no area still drew them,
    /// and they counted in its scroll container's range.
    pub lines_past_box: bool,
    /// Whether it had no area because it was `display: none`, or under a box
    /// that was: neither it nor anything under it was drawn. A displayed box
    /// of no area may still have had content past it.
    pub hidden: bool,
}

/// What a box did to its whole subtree when it was last painted, content past
/// the box included, that no box in it says of itself: a change of one
/// repaints the subtree (#1395). Kept for the boxes that have one, beside the tree
/// (`PaintDamage::painted_effects`), as every `Node` holds a [`PaintedState`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PaintedEffects {
    pub opacity: f32,
    pub filter: Vec<crate::computed_style::FilterOp>,
    /// Whether it had a `mask-image`, which cuts the subtree to the box.
    pub masked: bool,
    /// The scroll offset it moved its content by past itself: on an axis it
    /// does not clip, where such an offset stands as it was written.
    pub shift: (f64, f64),
}

impl PaintedEffects {
    /// `node`'s, or `None` when it does nothing to its subtree.
    #[inline]
    pub fn of(node: &Node) -> Option<Self> {
        let cs = &node.computed_style;
        // Nearly every box.
        if cs.opacity >= 1.0
            && cs.filter.is_empty()
            && cs.mask_image.is_empty()
            && node.scroll_offset == (0.0, 0.0)
        {
            return None;
        }
        Self::of_composited(node)
    }

    /// Whether the filter spreads what the subtree draws by another amount.
    #[inline(never)]
    pub(super) fn spread_changed(old: Option<&Self>, new: Option<&Self>) -> bool {
        let spread = |e: Option<&Self>| {
            e.map(|e| crate::paint::filter::list_outsets(&e.filter))
                .unwrap_or_default()
        };
        spread(old) != spread(new)
    }

    /// [`Self::of`] a box that has an effect or a scroll offset.
    fn of_composited(node: &Node) -> Option<Self> {
        let cs = &node.computed_style;
        let masked = !cs.mask_image.is_empty();
        let (clips_x, clips_y) = node.clip_axes();
        let (x, y) = node.scroll_offset;
        let shift = (if clips_x { 0.0 } else { x }, if clips_y { 0.0 } else { y });
        if (cs.opacity >= 1.0 && cs.filter.is_empty() && !masked && shift == (0.0, 0.0))
            || cs.display == crate::computed_style::DisplayValue::Contents
        {
            return None;
        }
        Some(Self {
            opacity: cs.opacity,
            filter: cs.filter.clone(),
            masked,
            shift,
        })
    }
}

/// A subtree's painted reach ([`PaintedState::subtree_reach`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SubtreeReach {
    /// Everything it painted lies in `rect` (`[x0, y0, x1, y1]`), in CSS px
    /// from its border-box origin, before its own transform, measured with no
    /// box on the device grid. Contains the box.
    ///
    /// Paint snaps each box to the device grid in its own space, before its
    /// transform (#2368), and the reach is read at any scale and wherever the
    /// box has moved to. A box no transform inside the subtree moves is
    /// snapped on the subtree's own grid, so the rect's snapped self bounds
    /// it. A transformed one moves by at most half a device pixel per edge
    /// in its own space, and `snap_gain` is how far, per axis (x, y), its
    /// transforms carry each such pixel: the largest of any transformed box,
    /// `[0, 0]` when there is none. What the subtree paints is within the
    /// rect, scaled and placed, snapped out, grown by half a device pixel
    /// times the gain (`paint::layer_bounds::placed_subtree_reach`).
    Within { rect: [f32; 4], snap_gain: [f32; 2] },
    /// A descendant the walk could not place, which a clip above may still
    /// bound (`position: sticky`).
    Unknown,
    /// The walk could not bound it at all.
    Escapes,
}

impl SubtreeReach {
    /// Grow the reach to hold `ink` round a box of `size`: what a box that
    /// changed in place draws of its own is measured anew, never taken from
    /// the record.
    #[inline(never)]
    pub(super) fn hold_ink(&mut self, ink: [f32; 4], (w, h): (f32, f32)) {
        let Self::Within { rect, snap_gain } = self else {
            return;
        };
        let grown = [
            rect[0].min(-ink[0]),
            rect[1].min(-ink[1]),
            rect[2].max(w + ink[2]),
            rect[3].max(h + ink[3]),
        ];
        if grown != *rect {
            *rect = grown;
            // The new edges are on no device grid.
            *snap_gain = snap_gain.map(|g| g.max(1.0));
        }
    }
}

impl Node {
    /// What the last paint recorded of the subtree, as an answer to what it
    /// reaches **now**: for a caller that knows nothing under the box changed
    /// since. `None` for a text node, which draws with its parent's shadow and
    /// stroke and has nothing under it: it is measured each time it is asked.
    /// What the node drew *then* is [`PaintedState::subtree_reach`].
    #[inline]
    pub(crate) fn kept_reach(&self) -> Option<&SubtreeReach> {
        if self.is_text() {
            return None;
        }
        self.painted.as_ref()?.subtree_reach.as_ref()
    }

    /// The rect and snap gain of [`Self::kept_reach`], where they are all the
    /// subtree draws: nothing in it is drawn apart.
    pub(crate) fn whole_kept_reach(&self) -> Option<([f32; 4], [f32; 2])> {
        match *self.kept_reach()? {
            SubtreeReach::Within { rect, snap_gain }
                if self.painted.as_ref()?.reach_apart == ReachApart::Nothing =>
            {
                Some((rect, snap_gain))
            }
            _ => None,
        }
    }
}

/// Whether a subtree holds a box that is drawn apart from it: at a place, or
/// under clips, that are not the subtree's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReachApart {
    /// None: the recorded reach is everything the subtree draws.
    #[default]
    Nothing,
    /// An absolute box whose containing block is above the subtree, with no
    /// clip of the subtree between: the reach holds it, but the clips around
    /// the subtree may not cut it.
    Uncontained,
    /// A viewport-`fixed` box, which the reach leaves out as it does not move
    /// with the subtree, or an absolute one that escapes a clip in it, which
    /// the reach has cut there.
    Omitted,
}

/// `node`'s unrounded Taffy rect `[x, y, width, height]`, in its Taffy
/// parent's frame — what a scroller's range is measured from (#2116).
pub(crate) fn unrounded_rect(taffy: &crate::node::LayoutTree, node: &Node) -> Option<[f32; 4]> {
    let u = taffy.node_unrounded_layout(node)?;
    Some([u.location.x, u.location.y, u.size.width, u.size.height])
}

/// A painted transform: the value and its resolved origin, in CSS px.
#[derive(Clone, Debug)]
pub struct PaintedTransform {
    pub value: crate::computed_style::TransformValue,
    pub origin: (f32, f32),
    /// `backface-visibility: hidden` (#997).
    pub backface_hidden: bool,
}

impl PaintedState {
    /// What `node` paints with now.
    pub fn of(node: &Node) -> Self {
        Self::of_in(node, false, |_| None)
    }

    /// [`Self::of`], with the ink an IFC root's text casts through its
    /// inline elements' own `text-shadow`s (#1048) — `get` looks them up —
    /// when `members` ([`PaintFeatures::inline_text_shadows`](crate::PaintFeatures::inline_text_shadows)).
    pub fn of_in<'a>(
        node: &'a Node,
        members: bool,
        get: impl Fn(RawNodeId) -> Option<&'a Node> + 'a,
    ) -> Self {
        let cs = &node.computed_style;
        let transform = node.has_applied_transform().then(|| {
            Box::new(PaintedTransform {
                value: cs.transform.clone(),
                origin: (
                    cs.transform_origin_x.resolve(node.layout.width),
                    cs.transform_origin_y.resolve(node.layout.height),
                ),
                backface_hidden: cs.backface_visibility_hidden,
            })
        });
        let (clips_x, clips_y) = node.clip_axes();
        let lines = crate::paint::lines_past_box(node);
        let ink = crate::paint::ink_outsets_with_lines(node, lines, members, get);
        Self {
            ink,
            transform,
            clips_x,
            clips_y,
            position: node.box_position(),
            contains_abs: node.establishes_abs_containing_block(),
            contained_fixed: node.is_contained_fixed(),
            contains_fixed: node.establishes_fixed_containing_block(),
            order: crate::stacking::PaintOrderKey::of(node),
            unrounded: None,
            scroll: node.scroll_offset,
            subtree_reach: None,
            reach_apart: ReachApart::Nothing,
            // All a text node's ink is its lines'.
            lines_past_box: lines.is_some() || (node.is_text() && ink != [0.0; 4]),
            hidden: false,
            filter_reach: if cs.filter.is_empty() {
                0.0
            } else {
                crate::paint::filter::list_outsets(&cs.filter)
                    .into_iter()
                    .fold(0.0, f32::max)
            },
        }
    }
}

/// [`NodeTree::snap_scroll_offset`](super::NodeTree::snap_scroll_offset) with the scale passed in.
///
/// Rounds the magnitude down to the grid — a positive offset floors, a
/// negative one (an rtl container's `scrollLeft`, #2546) ceils — with a
/// millionth of a device pixel of slack, so an offset already on it (whose
/// product with `scale` lands a hair inside an integer) is not moved a pixel;
/// the answer is never further from 0 than `v` whatever that slack does, so
/// an offset clamped to a range that ends at 0 stays inside it. A scale that
/// is not a positive finite number leaves `v` alone.
pub fn snap_to_device(v: f64, scale: f64) -> f64 {
    if !v.is_finite() || !scale.is_finite() || scale <= 0.0 {
        return v;
    }
    if v < 0.0 {
        // `+ 0.0`: an offset that snaps to 0 is `0.0`, never `-0.0`, so a
        // `scrollLeft` read back is never negative zero.
        return -snap_to_device(-v, scale) + 0.0;
    }
    ((v * scale + 1e-6).floor() / scale).min(v) + 0.0
}
