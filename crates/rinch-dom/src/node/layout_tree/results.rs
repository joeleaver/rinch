//! What layout leaves on each box ([`BoxLayoutState`]), and its reads:
//! the rounded and unrounded layouts and the dirty flag, answered from
//! rinch's side table (stage 3 of `docs/design/taffy-own-storage.md`).
//!
//! The same names on Taffy (`TaffyTree::layout`, `unrounded_layout`,
//! `dirty`) are shadowed, so every reader of a layout reads the boxes'
//! state: Taffy's own copies are no longer written, as rinch's view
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

    /// The rounded layout of the box `node` lays out (shadows
    /// `TaffyTree::layout`, and panics as it does on a node not in the
    /// tree).
    #[inline]
    #[track_caller]
    pub fn layout(&self, node: taffy::NodeId) -> taffy::TaffyResult<taffy::Layout> {
        Ok(self.boxes.state(self.expect_box(node)).rounded())
    }

    /// The unrounded layout of the box `node` lays out (shadows
    /// `TaffyTree::unrounded_layout`).
    #[inline]
    #[track_caller]
    pub fn unrounded_layout(&self, node: taffy::NodeId) -> &taffy::Layout {
        &self.boxes.state(self.expect_box(node)).unrounded
    }

    /// Whether the box `node` lays out must be laid out again: its cache is
    /// empty (shadows `TaffyTree::dirty`).
    #[inline]
    #[track_caller]
    pub fn dirty(&self, node: taffy::NodeId) -> taffy::TaffyResult<bool> {
        Ok(self.boxes.state(self.expect_box(node)).cache.is_empty())
    }
}
