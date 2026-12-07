//! The styles an element cascades against: its parent's, the one Stylo's
//! adjuster blockifies against, and how deep the element sits in the tree.

use servo_arc::Arc as ServoArc;
use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Walk up to find the nearest ancestor with a valid computed style.
    pub(super) fn find_parent_computed_style(
        &self,
        node_id: RawNodeId,
    ) -> Option<ServoArc<ComputedValues>> {
        let mut current = self.tree.nodes.get(node_id)?.parent;
        while let Some(pid) = current {
            let node = self.tree.nodes.get_live(pid)?;
            let data = node.stylo_element_data.borrow();
            if let Some(style) = data.as_ref().and_then(|d| d.styles.primary.clone()) {
                return Some(style);
            }
            current = node.parent;
        }
        None
    }

    /// The **layout parent** style of `node_id`, given the style of its DOM
    /// parent: that style, unless it is `display: contents`, in which case
    /// the style of the nearest styled ancestor that is not (#998).
    ///
    /// Stylo's `StyleAdjuster` blockifies an element whose *layout* parent is
    /// a flex or grid container (`blockify_if_necessary`). A
    /// `display: contents` element generates no box, so its children are
    /// items of *its* parent's container (css-display-3 §2.5), and Stylo's own
    /// traversal hands the adjuster the nearest non-contents ancestor for
    /// exactly that reason. rinch hand-rolls the cascade and used to pass the
    /// DOM parent in both slots, so an inline-level child of an `rsx!` wrapper
    /// inside a `Stack` or `Group` kept its inline display.
    ///
    /// Inheritance still comes from the DOM parent — only the second slot
    /// changes. The ancestors are read from their stored styles, which the
    /// walk writes before it descends, so they are this pass's.
    pub(crate) fn layout_parent_style(
        &self,
        node_id: RawNodeId,
        parent_style: Option<&ServoArc<ComputedValues>>,
    ) -> Option<ServoArc<ComputedValues>> {
        let parent = parent_style?;
        if !parent.clone_display().is_contents() {
            return Some(parent.clone());
        }
        let start = self.tree.nodes.get(node_id).and_then(|n| n.parent);
        self.nearest_non_contents_style(start)
            .or_else(|| Some(parent.clone()))
    }

    /// The stored style of `start` or its nearest ancestor that has one and is
    /// not `display: contents`.
    pub(crate) fn nearest_non_contents_style(
        &self,
        start: Option<RawNodeId>,
    ) -> Option<ServoArc<ComputedValues>> {
        let mut current = start;
        while let Some(id) = current {
            let node = self.tree.nodes.get_live(id)?;
            let style = node
                .stylo_element_data
                .borrow()
                .as_ref()
                .and_then(|d| d.styles.primary.clone());
            if let Some(style) = style
                && !style.clone_display().is_contents()
            {
                return Some(style);
            }
            current = node.parent;
        }
        None
    }

    /// The node's depth below the document node (0 = the document node
    /// itself), or `None` when the node is **not connected to it**.
    ///
    /// One walk answers both questions, which is the whole reason they share a
    /// function: the depth is only wanted for a node that has one.
    ///
    /// The anchor is `tree.root_id` — the document node, `<html>`'s parent —
    /// rather than `html_id`, so this refuses nothing the targeted path used to
    /// resolve. A node parented directly to the document node is outside the
    /// full-tree walk (which starts at `html_id`) and inside this one; that
    /// asymmetry is unchanged from before the connectivity test existed.
    /// `a_sibling_of_html_is_connected_because_the_anchor_is_the_document_node`
    /// is the pin, and it fails against an `html_id` anchor.
    ///
    /// The `node_id == root_id` self-case is not decoration: without it the walk
    /// starts at the document node's parent, finds `None`, and answers
    /// "detached" for the one node that *is* the document — so an entry for it
    /// would be dropped and the recascade it asks for would not happen.
    /// `the_document_nodes_own_entry_is_resolved` is the pin.
    ///
    /// Both of those shapes are reachable only by handing a DOM method the
    /// document node's own id, which nothing in rinch does. They are pinned
    /// because they are the only things that tell the two anchors apart.
    ///
    /// A `None` also covers an id that is no longer in the slab, or whose
    /// ancestor chain leaves it — a `style_roots` entry outlives the node it
    /// names.
    pub(crate) fn depth_if_connected(&self, node_id: RawNodeId) -> Option<usize> {
        if node_id == self.tree.root_id {
            return self.tree.nodes.get(node_id).map(|_| 0);
        }
        let mut depth = 0;
        let mut current = self.tree.nodes.get(node_id)?.parent;
        while let Some(pid) = current {
            depth += 1;
            if pid == self.tree.root_id {
                return Some(depth);
            }
            current = self.tree.nodes.get_live(pid)?.parent;
        }
        None
    }
}
