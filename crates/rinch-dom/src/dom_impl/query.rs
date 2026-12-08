//! Queries over the document: selectors and text content.

use super::RinchDocument;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Every element of the document matching the CSS `selector`, in
    /// document order (`document.querySelectorAll`; [`crate::query`]).
    pub fn query_selector_all(&self, selector: &str) -> Vec<rinch_core::dom::NodeId> {
        crate::query::query_all(&self.tree, self.tree.root_id, selector)
            .into_iter()
            .map(rinch_core::dom::NodeId)
            .collect()
    }

    /// Recursively collect text content from a node and its descendants.
    pub(crate) fn collect_text_content(&self, node_id: RawNodeId, result: &mut String) {
        let Some(node) = self.tree.nodes.get(node_id) else {
            return;
        };
        match &node.kind {
            crate::node::NodeKind::Text(data) => result.push_str(&data.content),
            crate::node::NodeKind::Element(_) => {
                for &child_id in &node.children {
                    self.collect_text_content(child_id, result);
                }
            }
            _ => {}
        }
    }
}
