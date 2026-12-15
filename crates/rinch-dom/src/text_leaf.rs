//! Taffy leaves for text nodes, kept only where Taffy lays the text out.
//!
//! A text node inside an inline formatting context is shaped by its IFC root
//! (Parley) and never laid out by Taffy: the root is measured as a whole. So
//! such a node has **no Taffy node at all** (`LayoutTree::taffy_of_node` is
//! `None`), the way a comment has none. Until this module it kept a detached leaf anyway —
//! a slot in Taffy's slotmap, a `NodeContext` and a second copy of its text
//! in the `TextMeasure` — which was half of every text-heavy document's Taffy
//! nodes (`docs/internals/memory.md`).
//!
//! The text nodes Taffy *does* lay out keep a leaf measured through
//! [`NodeContext::Text`]: a flex or grid container's own text (an anonymous
//! flex or grid item), text a `display: contents` wrapper splices into one,
//! and every other text node the IFC pass leaves unclaimed. Hidden text (a
//! `display: none` element at or above it) has no box and is given no leaf
//! (#3175).
//!
//! **The lifecycle.** A text node is born leafless
//! ([`RinchDocument::build_text`](crate::RinchDocument)). Before each
//! structural IFC pass, [`RinchDocument::materialize_text_leaves`] gives a
//! leaf to every connected text node in the pass's scope that may be a Taffy
//! box ([`may_be_taffy_box`]), attached where an append would have put it, so
//! everything after it (`sync_display_contents`, the anonymous boxes, the
//! blank-item hiding, the marking) sees the tree it saw when every text node
//! had a leaf, less the leaves of text no Taffy compute reaches (IFC content
//! and hidden text), which every Taffy list rebuild already skips. The
//! marking pass then **releases** the leaf of each
//! text node it claims for an IFC ([`RinchDocument::release_text_leaf`])
//! where it used to detach it. So the predicate decides only how often a leaf
//! is made and freed again, never whether a text node is laid out: one that
//! answers "may be a box" for text an IFC then claims costs a leaf for the
//! length of one pass. The other direction would lose the text, which is why
//! the predicate answers "no box" only when the text's formatting container
//! is certain to make it IFC content, and the tree check holds the result
//! (`taffy_tree_violations`' **F** and **G**).

use crate::RinchDocument;
use crate::computed_style::values::DisplayValue;
use crate::node::{DisplayMode, Node, NodeContext, NodeKind, RawNodeId};
use crate::node_slab::NodeSlab;

/// Whether the text node `id` may be laid out by Taffy, and so needs a leaf
/// before the structural pass runs.
///
/// The answer is read off the text's **formatting container**: the nearest
/// ancestor that is neither a non-atomic `display: inline` element nor a
/// `display: contents` wrapper, the two kinds the structural pass walks
/// through (`collect_run_units`, `mark_inline_descendants`). `false` when
///
/// - the container is a **block container** (`block`, `inline-block`, a list
///   item, a cell; block-level `grid` lands here too): its inline content is
///   always IFC content. Either the container is an IFC root that holds the
///   text, or — when it also holds an in-flow block, directly, inside a
///   `display: contents` wrapper or inside a split inline — it wraps every run
///   of inline content in an anonymous block box that is one
///   (`create_anonymous_block_boxes`, whose run units flatten the same
///   wrappers and split inlines this walk climbs through). Text inside or
///   after a wrapper holding a block is such run content (#3176): a leaf for
///   it was made and freed again by every structural pass over it.
/// - the text is **hidden**: a `display: none` element at or above the
///   container (#3175). Hidden text has no box, and a leafless text node reads
///   as the zero layout (`read_layout_results`), which is what Taffy gave its
///   hidden leaf. When the `display: none` goes, however far above the text,
///   the display change seeds that element's subtree (`IfcSeed::Subtree`),
///   and the scope of the structural pass that follows holds every formatting
///   container inside it, so the pass reaches this text again and gives it a
///   leaf if it is then a flex or grid item's. A leaf
///   made before the text was hidden is kept rather than freed, so hiding and
///   showing a flex item's text makes and frees nothing.
///
/// Everything else answers `true`: a flex or grid item's text (`flex`,
/// `inline-flex`, `inline-grid`), which Taffy lays out as an anonymous item,
/// and text with no element container at all.
///
/// A `true` for text the pass then claims costs a leaf made and freed in the
/// same pass; a `false` for text the pass leaves unclaimed would lose the
/// text. The tree check's **F** (`text without a box`) finds the second, and
/// it skips hidden subtrees, where no text has a box.
pub(crate) fn may_be_taffy_box(nodes: &NodeSlab, id: RawNodeId) -> bool {
    let mut current = id;
    loop {
        let Some(parent_id) = nodes.get_live(current).and_then(|n| n.parent) else {
            return true;
        };
        let Some(parent) = nodes.get_live(parent_id) else {
            return true;
        };
        if !parent.is_element() {
            return true;
        }
        match parent.computed_style.display {
            DisplayValue::None => return false,
            DisplayValue::Contents => {
                current = parent_id;
                continue;
            }
            _ => {}
        }
        if parent.display_mode == DisplayMode::Inline {
            current = parent_id;
            continue;
        }
        return !parent.display_mode.is_block_container()
            && !has_display_none_ancestor(nodes, parent_id);
    }
}

fn has_display_none_ancestor(nodes: &NodeSlab, id: RawNodeId) -> bool {
    let mut current = nodes.get(id).and_then(|n| n.parent);
    while let Some(pid) = current {
        let Some(parent) = nodes.get_live(pid) else {
            return false;
        };
        if parent.computed_style.display == DisplayValue::None {
            return true;
        }
        current = parent.parent;
    }
    false
}

fn is_leafless_text(taffy: &crate::node::LayoutTree, node: &Node) -> bool {
    matches!(node.kind, NodeKind::Text(_)) && taffy.taffy_of_node(node.id).is_none()
}

impl RinchDocument {
    /// Give a leaf to every connected text node the structural pass is about
    /// to set up that may be a Taffy box ([`may_be_taffy_box`]) and has none:
    /// the whole document (`scope` `None`) or the scope's nodes.
    ///
    /// Runs first in the structural pass, before `sync_display_contents`, and
    /// attaches each new leaf to its DOM parent's Taffy node at the index an
    /// append or insert would have used ([`Self::compute_taffy_child_index`]),
    /// so the rest of the pass sees what it saw when every text node had a
    /// leaf from birth. Its measure reads its parent's text styles when it
    /// runs (`TextMeasure::of`).
    pub(crate) fn materialize_text_leaves(&mut self, scope: Option<&crate::ifc_scope::IfcScope>) {
        let mut wanted: Vec<RawNodeId> = match scope {
            // A scope holds no disconnected node.
            Some(scope) => scope
                .nodes
                .iter()
                .copied()
                .filter(|&id| {
                    self.tree
                        .nodes
                        .get_live(id)
                        .is_some_and(|n| is_leafless_text(&self.tree.taffy, n))
                })
                .collect(),
            None => {
                let mut out = Vec::new();
                let mut stack = vec![self.tree.root_id];
                while let Some(id) = stack.pop() {
                    let Some(node) = self.tree.nodes.get_live(id) else {
                        continue;
                    };
                    if is_leafless_text(&self.tree.taffy, node) {
                        out.push(id);
                    }
                    stack.extend(node.children.iter().copied());
                }
                out
            }
        };
        wanted.retain(|&id| may_be_taffy_box(&self.tree.nodes, id));
        // DOM order is not needed for placement (each index is derived from
        // the siblings already attached), but a fixed order keeps the Taffy
        // ids a document gets independent of hashing.
        wanted.sort_unstable();
        for id in wanted {
            self.attach_new_text_leaf(id);
        }
    }

    /// Make `id`'s leaf and attach it under its DOM parent.
    fn attach_new_text_leaf(&mut self, id: RawNodeId) {
        let Some(parent_id) = self.tree.nodes[id].parent else {
            return;
        };
        if !matches!(self.tree.nodes[id].kind, NodeKind::Text(_)) {
            return;
        }
        // The parent lists every child it has; a text node missing from its
        // parent's list is a corrupt tree, and attaching its leaf at a
        // guessed index would put it out of DOM order.
        let dom_index = self.tree.nodes[parent_id]
            .children
            .iter()
            .position(|&c| c == id);
        debug_assert!(
            dom_index.is_some(),
            "text node {id:?} is not among its parent {parent_id:?}'s children"
        );
        let Some(dom_index) = dom_index else {
            return;
        };
        // The measure reads the text and its parent's style off the DOM
        // (`TextMeasure::of`), so the context only names the node.
        let context = NodeContext::Text(id);
        let Ok(leaf) = self.tree.taffy.new_box(
            crate::node::LayoutBoxId::node(id),
            crate::node::text_leaf_taffy_style(),
            Some(context),
        ) else {
            return;
        };
        self.tree.perf.bump(crate::perf::Counter::TextLeavesMade);
        if let Some(parent_taffy) = self.tree.taffy.taffy_of_node(parent_id) {
            let index = self.compute_taffy_child_index(parent_id, dom_index);
            self.attach_taffy_child_at(parent_taffy, index, leaf, parent_id, id);
            let _ = self.tree.taffy.mark_dirty(leaf);
        }
    }

    /// Free text node `id`'s leaf, if it has one: the marking pass has made
    /// it IFC content, which Taffy never lays out. Its old Taffy parent is
    /// marked dirty (`taffy.remove` detaches without dirtying), and the leaf
    /// layout a flex or grid item's text answered caret and glyph queries
    /// from goes with it (#970).
    pub(crate) fn release_text_leaf(&mut self, id: RawNodeId) {
        let Some(node) = self.tree.nodes.get_live_mut(id) else {
            return;
        };
        if !matches!(node.kind, NodeKind::Text(_)) {
            return;
        }
        node.cached_text_parley = None;
        let Some(leaf) = self.tree.taffy.taffy_of_node(id) else {
            return;
        };
        if let Some(parent) = self.tree.taffy.parent(leaf) {
            let _ = self.tree.taffy.mark_dirty(parent);
        }
        let _ = self.tree.taffy.remove(leaf);
        self.tree.perf.bump(crate::perf::Counter::TextLeavesFreed);
    }
}
