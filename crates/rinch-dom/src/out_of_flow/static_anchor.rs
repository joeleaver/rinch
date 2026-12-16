//! Where an out-of-flow box sized from its static position sits in its
//! containing block, on each axis ([`StaticAnchor`], [`static_anchors`]): the
//! room a shrink-to-fit, `fit-content` or `stretch` size fills there
//! (#1404, rinch #3824).

use super::place::chain_to_containing_block;
use super::static_position::{inline_static_position, layout_parent, unscrolled_parent_origin};
use super::{ContainingBox, OutOfFlowKind, chain_end};
use crate::computed_style::DisplayValue;
use crate::node::Node;
use crate::node::NodeTree;
use crate::node::RawNodeId;

/// Where an absolute box sized from its static position sits on one axis,
/// in its containing block's padding box (`RareLayout::abs_static_anchor`
/// and `abs_static_anchor_y`, [`static_anchors`]) — what decides the room
/// it has. Kept apart from the block's size, so a bake against a resized
/// block stays right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum StaticAnchor {
    /// The box starts here and may run to the block's end.
    Start(f32),
    /// The box ends here (it is end-aligned) and may start at the block's
    /// start.
    End(f32),
    /// The box is centred here.
    Center(f32),
}

impl Default for StaticAnchor {
    fn default() -> Self {
        Self::EDGE
    }
}

impl StaticAnchor {
    /// At the block's start edge: the room is the whole block.
    pub(crate) const EDGE: Self = Self::Start(0.0);

    /// The room a block `cw` long on this axis leaves a box anchored here.
    pub(crate) fn room(self, cw: f32) -> f32 {
        match self {
            Self::Start(x) => cw - x,
            Self::End(x) => x,
            Self::Center(x) => 2.0 * x.min(cw - x),
        }
        .max(0.0)
    }

    pub(super) fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Start(a), Self::Start(b))
            | (Self::End(a), Self::End(b))
            | (Self::Center(a), Self::Center(b)) => (a - b).abs() <= 0.01,
            _ => false,
        }
    }
}

/// Where the static position of an absolute box lies on each axis, in its
/// containing block's padding box, as the room it gives the box needs it
/// (#1404): what an auto-width box with both inline insets `auto` is shrunk
/// to fit in is [`StaticAnchor::room`] of that block's width, and what a
/// `stretch` size fills with both insets `auto` on an axis is the room on
/// that axis (rinch #3824).
///
/// Measured from the layouts and lines **as they stand**, so the caller runs
/// after both are final. Never from the box's own width or margins, or sizing
/// the box from it would feed back (a percentage margin is re-resolved at
/// every bake).
///
/// A box among block or inline content, or in a grid, starts at its static
/// position. In a flex container it is placed as the sole flex item, and
/// Chrome gives a box the room on the side it is aligned to (Chrome 155,
/// `a11`/`a11b` in `tests/it/positioning/abs_shrink_to_fit_1404_tests.rs`): start-aligned,
/// from the container's content-start edge to the containing block's end;
/// end-aligned, from the containing block's start to the content-end edge;
/// centred, twice the shorter distance from the content box's centre to a
/// containing-block edge. The alignment on the inline axis is
/// `justify-content` in a row and `align-self` / `align-items` in a column.
///
/// `kind` is `None` for a box whose layout parent is its containing block.
pub(super) fn static_anchors(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
) -> Option<(StaticAnchor, StaticAnchor)> {
    let parent_id = layout_parent(tree, node_id)?;
    let (end, cb) = match kind {
        // The viewport; the parent's origin in it is the unscrolled sum its
        // static position is placed from (`place_fixed_static`, #893).
        Some(OutOfFlowKind::Fixed) => (None, ContainingBox::viewport(tree)),
        Some(OutOfFlowKind::IcbAbsolute) => (None, ContainingBox::viewport(tree)),
        Some(kind @ OutOfFlowKind::AncestorAbsolute(cb)) => {
            (Some(chain_end(tree, cb)?), ContainingBox::of(tree, kind)?)
        }
        None => (
            Some(parent_id),
            ContainingBox::of_ancestor(tree, parent_id)?,
        ),
    };
    let (ox, oy) = if kind == Some(OutOfFlowKind::Fixed) {
        unscrolled_parent_origin(tree, node_id)
    } else {
        chain_to_containing_block(tree, node_id, end, false)?.0
    };
    // The parent's border-box start, in the containing block's padding box.
    let origin = ox - cb.border_left;
    let origin_y = oy - cb.border_top;
    let parent = tree.get_live(parent_id)?;
    let parent_layout = tree
        .taffy
        .layout(tree.taffy.taffy_of_node(parent.id)?)
        .ok()?;
    let anchor = match parent.computed_style.display {
        DisplayValue::Flex | DisplayValue::InlineFlex => {
            let l = &parent_layout;
            let start = origin + l.border.left + l.padding.left;
            let end = origin + l.size.width - l.border.right - l.padding.right;
            let node = tree.get_live(node_id)?;
            match flex_inline_alignment(tree, parent, node) {
                Align::Start => StaticAnchor::Start(start),
                Align::End => StaticAnchor::End(end),
                Align::Center => StaticAnchor::Center((start + end) / 2.0),
            }
        }
        // A grid that is not the containing block aligns the box in its
        // content box (#1986, [`static_location_in_grid`]), so the room is
        // the one that alignment leaves, as in a flex container (Chrome 157).
        // (A grid that is the containing block sizes the box in its grid
        // area itself: [`fits_in_layout_parent_later`] passes no such box.)
        DisplayValue::Grid | DisplayValue::InlineGrid => {
            let l = &parent_layout;
            let start = origin + l.border.left + l.padding.left;
            let end = origin + l.size.width - l.border.right - l.padding.right;
            let own = tree
                .taffy
                .taffy_of_node(node_id)
                .and_then(|t| tree.taffy.style(t).ok())
                .and_then(|s| s.justify_self);
            let items = tree
                .taffy
                .taffy_of_node(parent.id)
                .and_then(|t| tree.taffy.style(t).ok())
                .and_then(|s| s.justify_items);
            match grid_alignment(own.or(items)) {
                Align::Start => StaticAnchor::Start(start),
                Align::End => StaticAnchor::End(end),
                Align::Center => StaticAnchor::Center((start + end) / 2.0),
            }
        }
        _ => match inline_static_position(tree, node_id) {
            Some((x, _)) => StaticAnchor::Start(origin + x),
            // A block-level box is aligned in the block container's content
            // box by its `justify-self`, else the container's
            // `justify-items` (#2541; Taffy's `static_aligned_x`): the room
            // is the one that alignment leaves, from the content edge it is
            // aligned to (Chrome 157, the `abs_fit_*` rows in
            // `justify_direction_1995_tests.rs`). Not from Taffy's location
            // of the box, which an aligned box's own width moves.
            None => {
                let l = &parent_layout;
                let start = origin + l.border.left + l.padding.left;
                let end = origin + l.size.width - l.border.right - l.padding.right;
                match block_inline_alignment(tree, parent, tree.get_live(node_id)?) {
                    Align::Start => StaticAnchor::Start(start),
                    Align::End => StaticAnchor::End(end),
                    Align::Center => StaticAnchor::Center((start + end) / 2.0),
                }
            }
        },
    };
    let anchor_y = block_axis_anchor(tree, node_id, parent_id, origin_y)?;
    Some((anchor, anchor_y))
}

/// [`static_anchors`] on the vertical (block) axis, with `origin_y` the
/// layout parent's border-box top in the containing block's padding box
/// (rinch #3824): a box among block or inline content starts at its static
/// position; in a flex or grid container it is aligned in the content box,
/// the room on the side it is aligned to as on the inline axis. Chrome 159
/// gives a `height: stretch` box after a 50px block in a 300px block with a
/// 10px top padding 260 (the padding box less the 60 above it).
fn block_axis_anchor(
    tree: &NodeTree,
    node_id: RawNodeId,
    parent_id: RawNodeId,
    origin_y: f32,
) -> Option<StaticAnchor> {
    let parent = tree.get_live(parent_id)?;
    let node = tree.get_live(node_id)?;
    let l = tree
        .taffy
        .layout(tree.taffy.taffy_of_node(parent.id)?)
        .ok()?;
    let start = origin_y + l.border.top + l.padding.top;
    let end = origin_y + l.size.height - l.border.bottom - l.padding.bottom;
    let align = match parent.computed_style.display {
        DisplayValue::Flex | DisplayValue::InlineFlex => flex_block_alignment(tree, parent, node),
        DisplayValue::Grid | DisplayValue::InlineGrid => {
            let style = |n: &Node| {
                tree.taffy
                    .taffy_of_node(n.id)
                    .and_then(|t| tree.taffy.style(t).ok())
            };
            let own = style(node).and_then(|s| s.align_self);
            grid_alignment(own.or(style(parent).and_then(|s| s.align_items)))
        }
        // Where the flow put it: its place among the lines, else Taffy's
        // location of its margin box (its own margin taken off, so a margin
        // does not move what it is sized from).
        _ => {
            let y = match inline_static_position(tree, node_id) {
                Some((_, y)) => y,
                None => {
                    let own = tree.taffy.layout(tree.taffy.taffy_of_node(node.id)?).ok()?;
                    own.location.y - own.margin.top
                }
            };
            return Some(StaticAnchor::Start(origin_y + y));
        }
    };
    Some(match align {
        Align::Start => StaticAnchor::Start(start),
        Align::End => StaticAnchor::End(end),
        Align::Center => StaticAnchor::Center((start + end) / 2.0),
    })
}

/// Where a flex item lies on the inline axis: start, centre or end.
pub(super) enum Align {
    Start,
    Center,
    End,
}

/// Which physical side of a block container's content box `node`, an
/// absolutely positioned child with both inline insets `auto`, is aligned to
/// (#2541): its `justify-self`, else `parent`'s `justify-items`, as Taffy's
/// block layout reads them (`BlockJustify::resolve`). `normal` and `stretch`
/// start it; the inline start is the right under `direction: rtl`, and
/// `self-start` / `self-end` follow the box's own direction.
fn block_inline_alignment(tree: &NodeTree, parent: &Node, node: &Node) -> Align {
    use taffy::AlignItemsKeyword as I;
    let style = |n: &Node| {
        tree.taffy
            .taffy_of_node(n.id)
            .and_then(|t| tree.taffy.style(t).ok())
    };
    let (Some(own), Some(container)) = (style(node), style(parent)) else {
        return Align::Start;
    };
    let rtl = container.direction == taffy::Direction::Rtl;
    let same = own.direction == container.direction;
    let to_end = match own
        .justify_self
        .or(container.justify_items)
        .map(|a| a.keyword)
    {
        Some(I::Center) => return Align::Center,
        Some(I::End | I::FlexEnd) => true,
        Some(I::SelfEnd) => same,
        Some(I::SelfStart) => !same,
        _ => false,
    };
    if to_end != rtl {
        Align::End
    } else {
        Align::Start
    }
}

/// How the flex container `parent` would place `node`, as its sole item, on
/// the inline (horizontal) axis — as Taffy's absolute layout places it
/// (`compute/flexbox.rs`), writing-mode left to right.
fn flex_inline_alignment(tree: &NodeTree, parent: &Node, node: &Node) -> Align {
    use taffy::{AlignContentKeyword as C, AlignItemsKeyword as I, FlexDirection, FlexWrap};
    let Some(ps) = tree
        .taffy
        .taffy_of_node(parent.id)
        .and_then(|t| tree.taffy.style(t).ok())
    else {
        return Align::Start;
    };
    match ps.flex_direction {
        FlexDirection::Row | FlexDirection::RowReverse => {
            let reversed = ps.flex_direction == FlexDirection::RowReverse;
            match ps.justify_content.map(|j| j.keyword) {
                Some(C::Center | C::SpaceAround | C::SpaceEvenly) => Align::Center,
                Some(C::End) => Align::End,
                Some(C::Start) => Align::Start,
                Some(C::FlexEnd) if !reversed => Align::End,
                Some(C::FlexEnd) => Align::Start,
                _ if reversed => Align::End,
                _ => Align::Start,
            }
        }
        FlexDirection::Column | FlexDirection::ColumnReverse => {
            let reversed = ps.flex_wrap == FlexWrap::WrapReverse;
            let own = tree
                .taffy
                .taffy_of_node(node.id)
                .and_then(|t| tree.taffy.style(t).ok())
                .and_then(|s| s.align_self);
            match own.or(ps.align_items).map(|a| a.keyword) {
                Some(I::Center) => Align::Center,
                Some(I::End) => Align::End,
                Some(I::FlexEnd) if !reversed => Align::End,
                Some(I::FlexStart | I::Stretch) | None if reversed => Align::End,
                _ => Align::Start,
            }
        }
    }
}

/// How the flex container `parent` would place `node`, as its sole item, on
/// the vertical axis (rinch #3824), as Taffy's absolute layout places it
/// (`flexbox/static_edge.rs`): `align-self` / `align-items` in a row,
/// `justify-content` in a column.
fn flex_block_alignment(tree: &NodeTree, parent: &Node, node: &Node) -> Align {
    use taffy::{AlignContentKeyword as C, AlignItemsKeyword as I, FlexDirection, FlexWrap};
    let Some(ps) = tree
        .taffy
        .taffy_of_node(parent.id)
        .and_then(|t| tree.taffy.style(t).ok())
    else {
        return Align::Start;
    };
    match ps.flex_direction {
        FlexDirection::Column | FlexDirection::ColumnReverse => {
            let reversed = ps.flex_direction == FlexDirection::ColumnReverse;
            match ps.justify_content.map(|j| j.keyword) {
                Some(C::Center | C::SpaceAround | C::SpaceEvenly) => Align::Center,
                Some(C::End) => Align::End,
                Some(C::Start) => Align::Start,
                Some(C::FlexEnd) if !reversed => Align::End,
                Some(C::FlexEnd) => Align::Start,
                _ if reversed => Align::End,
                _ => Align::Start,
            }
        }
        FlexDirection::Row | FlexDirection::RowReverse => {
            let reversed = ps.flex_wrap == FlexWrap::WrapReverse;
            let own = tree
                .taffy
                .taffy_of_node(node.id)
                .and_then(|t| tree.taffy.style(t).ok())
                .and_then(|s| s.align_self);
            match own.or(ps.align_items).map(|a| a.keyword) {
                Some(I::Center) => Align::Center,
                Some(I::End) => Align::End,
                Some(I::FlexEnd) if !reversed => Align::End,
                Some(I::FlexStart | I::Stretch) | None if reversed => Align::End,
                _ => Align::Start,
            }
        }
    }
}

/// Where a grid places a box on one axis by this alignment (left to right):
/// `normal`, `stretch` and the baselines as the start.
pub(super) fn grid_alignment(a: Option<taffy::AlignItems>) -> Align {
    use taffy::AlignItemsKeyword as I;
    match a.map(|a| a.keyword) {
        Some(I::Center) => Align::Center,
        Some(I::End | I::FlexEnd | I::SelfEnd) => Align::End,
        _ => Align::Start,
    }
}
