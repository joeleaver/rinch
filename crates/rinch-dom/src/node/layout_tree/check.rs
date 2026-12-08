//! The check that rinch's layout tree and Taffy's agree
//! ([`NodeTree::layout_tree_violations`]).

use super::{LayoutBoxId, LayoutBoxKind, LayoutTree};
use crate::node::NodeTree;

impl LayoutTree {
    /// The `L count`, `L context`, `L children`, `L parent` and `L names`
    /// lines of [`NodeTree::layout_tree_violations`]: where this tree's boxes
    /// and its Taffy tree disagree, without looking at the nodes.
    pub(crate) fn disagreements(&self) -> Vec<String> {
        let mut out = Vec::new();
        let raw = self.raw();
        if raw.total_node_count() != self.box_count() {
            out.push(format!(
                "L count: Taffy holds {} nodes, the layout tree {} boxes",
                raw.total_node_count(),
                self.box_count()
            ));
        }
        for b in self.boxes() {
            if raw.get_node_context(b.taffy) != Some(&b.id) {
                out.push(format!(
                    "L context: {:?}'s Taffy node {:?} names {:?}",
                    b.id,
                    b.taffy,
                    raw.get_node_context(b.taffy)
                ));
                continue;
            }
            let taffy_children: Vec<Option<LayoutBoxId>> = raw
                .children(b.taffy)
                .unwrap_or_default()
                .into_iter()
                .map(|c| self.box_of(c))
                .collect();
            let ours: Vec<Option<LayoutBoxId>> = b.children.iter().map(|&c| Some(c)).collect();
            if taffy_children != ours {
                out.push(format!(
                    "L children: {:?} lists {:?}, its Taffy node {:?}",
                    b.id, b.children, taffy_children
                ));
            }
            let taffy_parent = raw.parent(b.taffy).map(|p| self.box_of(p));
            if taffy_parent != b.parent.some().map(Some) {
                out.push(format!(
                    "L parent: {:?}'s parent is {:?}, its Taffy node's {:?}",
                    b.id,
                    b.parent.some(),
                    taffy_parent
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
    /// Every way rinch's layout tree ([`super::LayoutTree`]) and Taffy's
    /// disagree, one line each; empty when they agree.
    ///
    /// The two are edited together by construction (every Taffy edit goes
    /// through `LayoutTree`), so a line here is a bug in that bookkeeping,
    /// or in the ids around it:
    ///
    /// - **`L count`**: Taffy holds a node that is no box, or the reverse.
    /// - **`L context`**: a Taffy node's context is not the box it lays out.
    /// - **`L children` / `L parent`**: a box's layout children or parent are
    ///   not its Taffy node's.
    /// - **`L names`**: a box's [`crate::node::NodeContext`] names a node
    ///   other than the box's own (a measure leaf's names its IFC root).
    /// - **`L freed` / `L taffy_id`**: a node box whose node is freed, or
    ///   whose node's `taffy_id` is another Taffy node; and a node whose
    ///   `taffy_id` lays out no box of its own.
    /// - **`L leaf`**: a measure leaf box `IfcState::ifc_measure_leaves`
    ///   does not list with its Taffy node, or the reverse.
    ///
    /// `resolve_layout` fails on any line under `RINCH_TREE_CHECK=1`, through
    /// `RinchDocument::tree_check_verdict`.
    pub fn layout_tree_violations(&self) -> Vec<String> {
        let tree = &self.taffy;
        let mut out = tree.disagreements();
        for b in tree.boxes() {
            if let LayoutBoxKind::MeasureLeaf(root) = b.id.kind()
                && self.ifc.ifc_measure_leaves.get(&root) != Some(&b.taffy)
            {
                out.push(format!(
                    "L leaf: {:?} (Taffy node {:?}) is not root {root}'s measure leaf, {:?}",
                    b.id,
                    b.taffy,
                    self.ifc.ifc_measure_leaves.get(&root)
                ));
            }
        }

        // A slot's box must be its node's: an entry of an earlier
        // generation is a box `remove_subtree` forgot.
        for b in tree.slot_boxes() {
            let LayoutBoxKind::Node(id) = b.id.kind() else {
                continue;
            };
            match self.nodes.get(id) {
                None => out.push(format!(
                    "L freed: {:?} (Taffy node {:?}) outlived its node",
                    b.id, b.taffy
                )),
                Some(node) if node.taffy_id != Some(b.taffy) => out.push(format!(
                    "L taffy_id: {:?} is laid out by {:?}, its node's taffy_id is {:?}",
                    b.id, b.taffy, node.taffy_id
                )),
                Some(_) => {}
            }
        }
        for (id, node) in self.nodes.iter() {
            if let Some(t) = node.taffy_id
                && tree.box_of(t) != Some(LayoutBoxId::node(id))
            {
                out.push(format!(
                    "L taffy_id: node {id}'s taffy_id {t:?} lays out {:?}",
                    tree.box_of(t)
                ));
            }
        }
        for (&root, &leaf) in &self.ifc.ifc_measure_leaves {
            if tree.box_of(leaf) != Some(LayoutBoxId::measure_leaf(root)) {
                out.push(format!(
                    "L leaf: root {root}'s measure leaf {leaf:?} lays out {:?}",
                    tree.box_of(leaf)
                ));
            }
        }
        out
    }
}
