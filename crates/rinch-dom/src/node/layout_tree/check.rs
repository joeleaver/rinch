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
    /// the ids around it name other boxes, one line each; empty when all is
    /// well.
    ///
    /// - **`L count`**: the box count is not the number of boxes held.
    /// - **`L parent`**: a box's layout parent does not list it (a parent
    ///   that is no box lists nothing). `TaffyTree::add_child`'s quirk, kept
    ///   by the layout tree, lets an old parent list a box whose parent is
    ///   now another, so the converse is not checked.
    /// - **`L names`**: a box's [`crate::node::NodeContext`] names a node
    ///   other than the box's own (a measure leaf's names its IFC root).
    /// - **`L freed` / `L taffy_id`**: a node box whose node is freed, or
    ///   whose node's `taffy_id` is not the box's id; and a node whose
    ///   `taffy_id` names no box of its own.
    /// - **`L leaf`**: a measure leaf box `IfcState::ifc_measure_leaves`
    ///   does not list by its id, or the reverse.
    ///
    /// `resolve_layout` fails on any line under `RINCH_TREE_CHECK=1`, through
    /// `RinchDocument::tree_check_verdict`.
    pub fn layout_tree_violations(&self) -> Vec<String> {
        let tree = &self.taffy;
        let mut out = tree.disagreements();
        for b in tree.boxes() {
            if let LayoutBoxKind::MeasureLeaf(root) = b.id.kind()
                && self.ifc.ifc_measure_leaves.get(&root) != Some(&b.id.view_node())
            {
                out.push(format!(
                    "L leaf: {:?} is not root {root}'s measure leaf, {:?}",
                    b.id,
                    self.ifc.ifc_measure_leaves.get(&root)
                ));
            }
        }

        for b in tree.slot_boxes() {
            let LayoutBoxKind::Node(id) = b.id.kind() else {
                continue;
            };
            match self.nodes.get(id) {
                None => out.push(format!("L freed: {:?} outlived its node", b.id)),
                Some(node) if node.taffy_id != Some(b.id.view_node()) => out.push(format!(
                    "L taffy_id: {:?}'s node's taffy_id is {:?}",
                    b.id,
                    node.taffy_id.map(LayoutBoxId::of_view_node)
                )),
                Some(_) => {}
            }
        }
        for (id, node) in self.nodes.iter() {
            if let Some(t) = node.taffy_id
                && tree.box_of(t) != Some(LayoutBoxId::node(id))
            {
                out.push(format!(
                    "L taffy_id: node {id}'s taffy_id names {:?}, {}",
                    LayoutBoxId::of_view_node(t),
                    if tree.box_of(t).is_some() {
                        "another node's box"
                    } else {
                        "no box"
                    }
                ));
            }
        }
        for (&root, &leaf) in &self.ifc.ifc_measure_leaves {
            if tree.box_of(leaf) != Some(LayoutBoxId::measure_leaf(root)) {
                out.push(format!(
                    "L leaf: root {root}'s measure leaf is {:?}, not a measure leaf of it",
                    LayoutBoxId::of_view_node(leaf)
                ));
            }
        }
        out
    }
}
