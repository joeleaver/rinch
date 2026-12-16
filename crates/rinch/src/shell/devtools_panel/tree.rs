//! The tree view's data: the main document's nodes as `DomTreeNode`s, and
//! the rows the expanded ones flatten to.

use std::collections::HashSet;

use rinch_dom::node::{NodeKind, RawNodeId};

use crate::shell::devtools_store::DomTreeNode;

/// A flattened row for the tree view.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct FlatTreeRow {
    pub(super) id: u64,
    pub(super) depth: usize,
    pub(super) tag: String,
    pub(super) id_attr: Option<String>,
    pub(super) classes: Vec<String>,
    pub(super) text_preview: Option<String>,
    pub(super) is_text: bool,
    pub(super) layout: (f32, f32, f32, f32),
    pub(super) has_children: bool,
    pub(super) is_expanded: bool,
}

pub(super) fn flatten_tree(nodes: &[DomTreeNode], expanded: &HashSet<u64>) -> Vec<FlatTreeRow> {
    let mut rows = Vec::new();
    for node in nodes {
        flatten_node(node, expanded, &mut rows);
    }
    rows
}

fn flatten_node(node: &DomTreeNode, expanded: &HashSet<u64>, rows: &mut Vec<FlatTreeRow>) {
    let is_expanded = expanded.contains(&node.id);
    rows.push(FlatTreeRow {
        id: node.id,
        depth: node.depth,
        tag: node.tag.clone(),
        id_attr: node.id_attr.clone(),
        classes: node.classes.clone(),
        text_preview: node.text_preview.clone(),
        is_text: node.is_text,
        layout: node.layout,
        has_children: !node.children.is_empty(),
        is_expanded,
    });
    if !node.children.is_empty() && is_expanded {
        for child in &node.children {
            flatten_node(child, expanded, rows);
        }
    }
}

/// Collect all ancestor node IDs for a given node (excluding the node itself).
pub(super) fn collect_ancestors(doc: &rinch_dom::RinchDocument, node_id: u64) -> Vec<u64> {
    let mut ancestors = Vec::new();
    let mut current = node_id;
    while let Some(node) = doc.tree.get(current) {
        if let Some(parent) = node.parent {
            ancestors.push(parent);
            current = parent;
        } else {
            break;
        }
    }
    ancestors
}

// ── Tree / style extraction from main document ─────────────────────────────

pub(super) fn build_tree_nodes_from_doc(doc: &rinch_dom::RinchDocument) -> Vec<DomTreeNode> {
    let tree = &doc.tree;
    let mut result = Vec::new();
    for &child_id in &tree.nodes[tree.body_id].children {
        build_tree_node_recursive(tree, child_id, 0, &mut result);
    }
    result
}

fn build_tree_node_recursive(
    tree: &rinch_dom::node::NodeTree,
    id: RawNodeId,
    depth: usize,
    out: &mut Vec<DomTreeNode>,
) {
    let Some(node) = tree.get(id) else { return };

    // The box the node is painted in, so the panel's numbers agree with the
    // inspect overlay and with what a click on the screen would hit (#203).
    let painted = rinch_dom::paint::painted_border_box(tree, id, 1.0);

    let (tag, id_attr, classes, text_preview, is_text) = match &node.kind {
        NodeKind::Document => return,
        NodeKind::Comment(_) => return,
        NodeKind::Element(el) => {
            let id_attr = node.attributes().get("id").map(str::to_owned);
            let classes: Vec<String> = node
                .attributes()
                .get("class")
                .map(|c| c.split_whitespace().map(String::from).collect())
                .unwrap_or_default();
            (el.tag.clone(), id_attr, classes, None, false)
        }
        NodeKind::Text(t) => {
            let preview = t.content.trim().to_string();
            if preview.is_empty() {
                return;
            }
            ("text".to_string(), None, vec![], Some(preview), true)
        }
    };

    let mut children = Vec::new();
    if !is_text {
        for &child_id in &node.children {
            build_tree_node_recursive(tree, child_id, depth + 1, &mut children);
        }
    }

    out.push(DomTreeNode {
        id,
        tag,
        id_attr,
        classes,
        text_preview,
        layout: (
            painted.x0 as f32,
            painted.y0 as f32,
            painted.width() as f32,
            painted.height() as f32,
        ),
        children,
        depth,
        is_text,
    });
}

pub(super) fn count_nodes_in_doc(doc: &rinch_dom::RinchDocument) -> usize {
    doc.tree.nodes.len()
}
