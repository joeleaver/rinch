//! The check that rinch's layout tree is whole, and that the ids naming its
//! boxes name them ([`NodeTree::layout_tree_violations`]).

use super::{LayoutBoxId, LayoutBoxKind, LayoutTree};
use crate::node::NodeTree;

impl LayoutTree {
    /// The `L count`, `L parent` and `L names` lines of
    /// [`NodeTree::layout_tree_violations`]: where the boxes' own links
    /// disagree, without looking at the nodes.
    pub(crate) fn disagreements(&self) -> Vec<String> {
        let mut out = Vec::new();
        let counted = self.boxes().count();
        if counted != self.box_count() {
            out.push(format!(
                "L count: the layout tree counts {} boxes and holds {counted}",
                self.box_count()
            ));
        }
        for b in self.boxes() {
            if let Some(parent) = b.parent.some()
                && !self.layout_children(parent).contains(&b.id)
            {
                out.push(format!(
                    "L parent: {:?}'s parent {parent:?} does not list it",
                    b.id
                ));
            }
            if let Some(context) = &b.context
                && context.named_node() != b.id.named_node()
            {
                out.push(format!(
                    "L names: {:?} is measured with {context:?}, which names another node",
                    b.id
                ));
            }
        }
        out
    }
}

impl NodeTree {
    /// Every way rinch's layout tree ([`super::LayoutTree`]) is not whole, or
    /// its boxes outlive the nodes they are named by, one line each; empty
    /// when all is well.
    ///
    /// - **`L count`**: the box count is not the number of boxes held.
    /// - **`L parent`**: a box's layout parent does not list it (a parent
    ///   that is no box lists nothing). `TaffyTree::add_child`'s quirk, kept
    ///   by the layout tree, lets an old parent list a box whose parent is
    ///   now another, so the converse is not checked.
    /// - **`L names`**: a box's [`crate::node::NodeContext`] names a node
    ///   other than the box's own (a measure leaf's names its IFC root).
    /// - **`L freed`**: a node box whose node is freed (an earlier
    ///   generation's box left in a reused slot included), or a measure leaf
    ///   whose IFC root is freed.
    ///
    /// A node's box and an IFC root's measure leaf are named by the node's
    /// id ([`LayoutBoxId`]), so no id beside the tree can name the wrong box.
    ///
    /// `resolve_layout` fails on any line under `RINCH_TREE_CHECK=1`, through
    /// `RinchDocument::tree_check_verdict`.
    pub fn layout_tree_violations(&self) -> Vec<String> {
        let tree = &self.taffy;
        let mut out = tree.disagreements();
        for b in tree.slot_boxes() {
            if let LayoutBoxKind::Node(id) = b.id.kind()
                && !self.nodes.contains(id)
            {
                out.push(format!("L freed: {:?} outlived its node", b.id));
            }
        }
        for root in tree.measure_leaf_roots() {
            if !self.nodes.contains(root) {
                out.push(format!(
                    "L freed: {:?} outlived its IFC root",
                    LayoutBoxId::measure_leaf(root)
                ));
            }
        }
        out
    }
}
