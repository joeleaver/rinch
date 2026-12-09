//! [`LayoutBoxId`], the name of a box in rinch's layout tree.

use crate::node::RawNodeId;

/// Bit 63 marks a measure leaf. A [`RawNodeId`] never sets it: its slot is
/// 32 bits and its generation 21 (`crate::node_slab::GENERATION_BITS`).
const MEASURE_LEAF_BIT: u64 = 1 << 63;

/// The value [`LayoutBoxId::NONE`] holds, standing for "no box" in a
/// parent link. No node id or measure leaf id reaches it.
const NONE_BITS: u64 = u64::MAX;

/// A box in rinch's layout tree ([`super::LayoutTree`]).
///
/// Most boxes are a node's own: an element, a text leaf, an anonymous block
/// box (a rinch node minted by `create_anonymous_block_boxes`), named by the
/// node's id. The one kind of box no node stands for is an **IFC measure
/// leaf**: the childless box an inline formatting context root measures its
/// lines through while its out-of-flow children stay attached to it
/// (`IfcState::ifc_measure_leaves`, #466). A root has at most one, so a leaf
/// is named by its root's id with bit 63 set.
///
/// Eight bytes, so it is also what each Taffy node carries as its context:
/// the way back from a Taffy id to the box it stands for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayoutBoxId(u64);

/// What a [`LayoutBoxId`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutBoxKind {
    /// Node `id`'s own box.
    Node(RawNodeId),
    /// The measure leaf of IFC root `root`.
    MeasureLeaf(RawNodeId),
}

impl LayoutBoxId {
    /// "No box", for a parent link that has none. Never a key.
    pub(crate) const NONE: Self = Self(NONE_BITS);

    /// Node `id`'s own box.
    #[inline]
    pub fn node(id: RawNodeId) -> Self {
        debug_assert_eq!(id & MEASURE_LEAF_BIT, 0, "node id {id:#x} sets bit 63");
        Self(id)
    }

    /// The measure leaf of IFC root `root`.
    #[inline]
    pub fn measure_leaf(root: RawNodeId) -> Self {
        debug_assert_eq!(root & MEASURE_LEAF_BIT, 0, "node id {root:#x} sets bit 63");
        Self(root | MEASURE_LEAF_BIT)
    }

    /// What this box is.
    #[inline]
    pub fn kind(self) -> LayoutBoxKind {
        if self.0 & MEASURE_LEAF_BIT == 0 {
            LayoutBoxKind::Node(self.0)
        } else {
            LayoutBoxKind::MeasureLeaf(self.0 & !MEASURE_LEAF_BIT)
        }
    }

    /// The node this box is the own box of; `None` for a measure leaf.
    #[inline]
    pub fn dom_node(self) -> Option<RawNodeId> {
        match self.kind() {
            LayoutBoxKind::Node(id) => Some(id),
            LayoutBoxKind::MeasureLeaf(_) => None,
        }
    }

    /// The node whose id names this box: the node itself, or a measure
    /// leaf's IFC root.
    #[inline]
    pub(crate) fn named_node(self) -> RawNodeId {
        self.0 & !MEASURE_LEAF_BIT
    }

    /// The [`taffy::NodeId`] that names this box to Taffy's algorithms when
    /// rinch's own view lays the tree out ([`super::view`]): its bits. There
    /// is no other Taffy id for a box: rinch keeps no `TaffyTree`.
    #[inline]
    pub(crate) fn view_node(self) -> taffy::NodeId {
        taffy::NodeId::from(self.0)
    }

    /// The box a [`Self::view_node`] names.
    #[inline]
    pub(crate) fn of_view_node(node: taffy::NodeId) -> Self {
        Self(u64::from(node))
    }

    /// `None` for [`Self::NONE`].
    #[inline]
    pub(crate) fn some(self) -> Option<Self> {
        (self.0 != NONE_BITS).then_some(self)
    }
}

impl std::fmt::Debug for LayoutBoxId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.some().map(Self::kind) {
            None => f.write_str("LayoutBoxId::NONE"),
            Some(LayoutBoxKind::Node(id)) => write!(f, "box(node {id})"),
            Some(LayoutBoxKind::MeasureLeaf(root)) => write!(f, "box(measure leaf of {root})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_measure_leaf_is_told_apart_from_its_root() {
        let root = crate::node_slab::pack(7, crate::node_slab::MAX_GENERATION);
        assert_eq!(LayoutBoxId::node(root).kind(), LayoutBoxKind::Node(root));
        assert_eq!(
            LayoutBoxId::measure_leaf(root).kind(),
            LayoutBoxKind::MeasureLeaf(root)
        );
        assert_ne!(LayoutBoxId::node(root), LayoutBoxId::measure_leaf(root));
        assert_eq!(LayoutBoxId::measure_leaf(root).named_node(), root);
        assert_eq!(LayoutBoxId::measure_leaf(root).dom_node(), None);
        assert_eq!(LayoutBoxId::node(root).dom_node(), Some(root));
    }

    #[test]
    fn none_is_no_box() {
        assert_eq!(LayoutBoxId::NONE.some(), None);
        let id = LayoutBoxId::node(0);
        assert_eq!(id.some(), Some(id));
    }
}
