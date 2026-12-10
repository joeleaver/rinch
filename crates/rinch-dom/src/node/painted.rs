//! What a node was last painted with ([`PaintedState`], [`PaintedTransform`],
//! [`SubtreeReach`]) and snapping to the device pixel grid.

use super::{Node, RawNodeId};

/// What a node was last painted with, besides its box ([`Node::painted`]).
#[derive(Clone, Debug, Default)]
pub struct PaintedState {
    /// How far the node's **own** ink reached past its border box, in CSS px:
    /// `[left, top, right, bottom]` — outset `box-shadow` and `outline`. Its
    /// descendants carry their own.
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
    /// measured it right after the paint (#2222). `None` when not measured,
    /// or dropped since: by a change to a node under it, by a new size, scroll
    /// offset or clip of its own, or by a whole-document restyle. A box that
    /// only moved keeps it, which is what lets a reflow that shifts a long
    /// list damage each moved row without walking its subtree.
    pub subtree_reach: Option<SubtreeReach>,
    /// For SVG content (a shape or a group, which have no box of their own),
    /// the ink of what it drew, in its `<svg>`'s border-box space in CSS px
    /// ([`crate::paint::svg_content_ink`], #3308): its old pixels, which a
    /// change damages along with the new. `Some(None)` when it drew nothing;
    /// `None` when it was no SVG content.
    pub svg_ink: Option<Option<peniko::kurbo::Rect>>,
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
        let svg_ink = crate::paint::svg_content_ink(&get, node).map(|(_, ink)| ink);
        Self {
            svg_ink,
            ink: crate::paint::ink_outsets_in(node, members, get),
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
