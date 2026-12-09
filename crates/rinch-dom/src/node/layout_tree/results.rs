//! What layout leaves on each box ([`BoxLayoutState`]), and its reads:
//! the rounded and unrounded layouts and the dirty flag, answered from
//! rinch's side table (stage 3 of `docs/design/taffy-own-storage.md`).
//!
//! The reads keep the names `TaffyTree` gave them (`layout`,
//! `unrounded_layout`, `dirty`), which every reader of a layout already
//! used; since stage 4 there is no `TaffyTree` behind them, as rinch's view
//! ([`super::view`]) is what lays the tree out.

use super::{LayoutBoxId, LayoutTree};

/// What a box keeps between layouts.
///
/// The rounded layout is not stored: like the fork's `TaffyTree` (its
/// `NodeData::parent_rounding_origin`), the box keeps where its parent's
/// rounding origin was the last time it was rounded, and the rounded layout
/// is computed from that and the unrounded layout when it is read
/// ([`taffy::rounded_layout`]), which gives exactly what
/// [`taffy::round_layout`] would have stored.
#[derive(Debug, Clone)]
pub(crate) struct BoxLayoutState {
    /// Taffy's layout cache: both the incremental-layout store and the
    /// dirty flag (empty is dirty).
    pub(crate) cache: taffy::Cache,
    /// The unrounded layout, relative to the layout parent. Rounded values
    /// cannot stand in for it: a cache hit skips the subtree, and rounding
    /// re-rounds from absolute positions.
    pub(crate) unrounded: taffy::Layout,
    /// The layout parent's rounding origin as the last rounding left it.
    pub(crate) parent_rounding_origin: taffy::Point<f32>,
}

impl BoxLayoutState {
    /// A box never laid out: dirty, at the zero layout.
    pub(crate) fn new() -> Self {
        Self {
            cache: taffy::Cache::new(),
            unrounded: taffy::Layout::new(),
            parent_rounding_origin: taffy::Point::ZERO,
        }
    }

    /// The rounded layout (see the type's docs).
    #[inline]
    pub(crate) fn rounded(&self) -> taffy::Layout {
        taffy::rounded_layout(&self.unrounded, self.parent_rounding_origin)
    }
}

impl LayoutTree {
    /// Box `id`'s layout relative to its layout parent, rounded to whole
    /// pixels; `None` for a box not in the tree.
    #[inline]
    pub fn box_layout(&self, id: LayoutBoxId) -> Option<taffy::Layout> {
        self.boxes.try_state(id).map(BoxLayoutState::rounded)
    }

    /// Box `id`'s unrounded layout; `None` for a box not in the tree.
    #[inline]
    pub fn box_unrounded_layout(&self, id: LayoutBoxId) -> Option<&taffy::Layout> {
        self.boxes.try_state(id).map(|s| &s.unrounded)
    }

    /// Node `node`'s own box's rounded layout; `None` for a node with no
    /// box. Found by the node's id, with no lookup through Taffy's ids: for
    /// the readers that run for every node.
    #[inline]
    pub fn node_layout(&self, node: &crate::node::Node) -> Option<taffy::Layout> {
        node.taffy_id?;
        self.box_layout(LayoutBoxId::node(node.id))
    }

    /// Node `node`'s own box's unrounded layout; `None` for a node with no
    /// box.
    #[inline]
    pub fn node_unrounded_layout(&self, node: &crate::node::Node) -> Option<&taffy::Layout> {
        node.taffy_id?;
        self.box_unrounded_layout(LayoutBoxId::node(node.id))
    }

    /// The rounded layout of the box `node` lays out (as
    /// `TaffyTree::layout` answered; panics on a node that is not a box).
    #[inline]
    #[track_caller]
    pub fn layout(&self, node: taffy::NodeId) -> super::LayoutResult<taffy::Layout> {
        Ok(self.boxes.state(self.expect_box(node)).rounded())
    }

    /// The unrounded layout of the box `node` lays out (as
    /// `TaffyTree::unrounded_layout` answered).
    #[inline]
    #[track_caller]
    pub fn unrounded_layout(&self, node: taffy::NodeId) -> &taffy::Layout {
        &self.boxes.state(self.expect_box(node)).unrounded
    }

    /// Whether the box `node` lays out must be laid out again: its cache is
    /// empty (as `TaffyTree::dirty` answered).
    #[inline]
    #[track_caller]
    pub fn dirty(&self, node: taffy::NodeId) -> super::LayoutResult<bool> {
        Ok(self.boxes.state(self.expect_box(node)).cache.is_empty())
    }
}
