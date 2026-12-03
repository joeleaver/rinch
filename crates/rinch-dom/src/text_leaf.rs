//! Taffy leaves for text nodes, kept only where Taffy lays the text out.
//!
//! A text node inside an inline formatting context is shaped by its IFC root
//! (Parley) and never laid out by Taffy: the root is measured as a whole. So
//! such a node has **no Taffy node at all** (`Node::taffy_id` is `None`), the
//! way a comment has none. Until this module it kept a detached leaf anyway —
//! a slot in Taffy's slotmap, a `NodeContext` and a second copy of its text
//! in the `TextMeasure` — which was half of every text-heavy document's Taffy
//! nodes (`docs/internals/memory.md`).
//!
//! The text nodes Taffy *does* lay out keep a leaf measured through
//! [`NodeContext::Text`]: a flex or grid container's own text (an anonymous
//! flex or grid item), text a `display: contents` wrapper splices into one,
//! and every other text node the IFC pass leaves unclaimed.
//!
//! **The lifecycle.** A text node is born leafless
//! ([`RinchDocument::build_text`](crate::RinchDocument)). Before each
//! structural IFC pass, [`RinchDocument::materialize_text_leaves`] gives a
//! leaf to every connected text node in the pass's scope that may be a Taffy
//! box ([`may_be_taffy_box`]), attached where an append would have put it, so
//! everything after it (`sync_display_contents`, the anonymous boxes, the
//! blank-item hiding, the marking) sees exactly the tree it saw when every
//! text node had a leaf. The marking pass then **releases** the leaf of each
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
use crate::node::{
    DisplayMode, InlineFlowRole, Node, NodeContext, NodeKind, RawNodeId, TextMeasure,
};
use crate::node_slab::NodeSlab;
use peniko::color::{AlphaColor, Srgb};
use std::collections::HashMap;

/// A text node's measure context before its parent's styles are copied in
/// (`TextContextFields::apply_to`, run by the text-context sync after every
/// structural pass and for every node in `dirty_text_contexts`).
pub(crate) fn unstyled_text_measure(node_id: RawNodeId, text: &str) -> TextMeasure {
    TextMeasure {
        content: text.to_string(),
        font_size: 16.0,
        font_weight: 400.0,
        font_family: String::new(),
        line_height_css: String::new(),
        node_id,
        color: AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 255),
        no_wrap: false,
        letter_spacing: 0.0,
        word_spacing: 0.0,
        white_space: crate::computed_style::WhiteSpaceValue::Normal,
        overflow_wrap: crate::computed_style::OverflowWrapValue::default(),
        word_break: crate::computed_style::WordBreakValue::default(),
        line_break: crate::computed_style::LineBreakValue::default(),
        hyphens_none: false,
        base_direction: parley::BaseDirection::Ltr,
        text_indent: crate::computed_style::TextIndentValue::default(),
        text_overflow: crate::computed_style::TextOverflowValue::default(),
        parent_overflow_hidden: false,
    }
}

/// Whether the text node `id` may be laid out by Taffy, and so needs a leaf
/// before the structural pass runs.
///
/// `false` only when its **formatting container** — the nearest ancestor
/// that is neither a non-atomic `display: inline` element nor a transparent
/// `display: contents` wrapper, both of which the marking pass walks through —
/// is an element that the pass makes an IFC root with this text in it: a
/// block container (`block`, `inline-block`, a list item, a cell; block-level
/// `grid` lands here too, and wraps its text runs in anonymous boxes that are
/// IFC roots), displayed, with no `display: none` ancestor. Everything else
/// answers `true`:
///
/// - a flex or grid item's text (`display: flex`, `inline-flex`,
///   `inline-grid`): Taffy lays it out;
/// - text inside a `display: contents` wrapper that holds an in-flow
///   block-level box, or after such a wrapper at any level: the marking pass
///   stops at it (`mark_inline_descendants`' `break`), leaving the text in
///   Taffy;
/// - hidden text (`display: none` on the container or above): it has no box,
///   and the zero layout Taffy gives a hidden leaf is what it always had.
///
/// Whether a wrapper holds such a box is worked out here from the DOM
/// ([`ContentsScan`]), not read from `Node::contributes_in_flow_block`: that
/// flag is the previous pass's until the structural pass recomputes it,
/// which is after the leaves are made. rsx wraps every `if`, `match` and
/// `for` in a `display: contents` element, so reading text under one as
/// "may be a box" would make and free a leaf for every such text node in
/// every structural pass.
///
/// A `true` for text the pass then claims costs a leaf made and freed in the
/// same pass; a `false` for text the pass leaves unclaimed would lose the
/// text. The tree check's **F** finds the second.
pub(crate) fn may_be_taffy_box(nodes: &NodeSlab, id: RawNodeId, scan: &mut ContentsScan) -> bool {
    let mut current = id;
    loop {
        let Some(node) = nodes.get_live(current) else {
            return true;
        };
        let Some(parent_id) = node.parent else {
            return true;
        };
        if follows_opaque_contents(nodes, parent_id, current, scan) {
            return true;
        }
        let Some(parent) = nodes.get_live(parent_id) else {
            return true;
        };
        if !parent.is_element() {
            return true;
        }
        match parent.computed_style.display {
            DisplayValue::None => return true,
            DisplayValue::Contents => {
                if scan.holds_block(nodes, parent_id) {
                    return true;
                }
                current = parent_id;
                continue;
            }
            _ => {}
        }
        if parent.display_mode == DisplayMode::Inline {
            current = parent_id;
            continue;
        }
        return !(parent.display_mode.is_block_container()
            && !has_display_none_ancestor(nodes, parent_id));
    }
}

/// Whether a `display: contents` sibling before `child` in `parent`'s
/// children holds an in-flow block-level box: the marking pass stops at one
/// (`mark_inline_descendants`' `break`), so nothing after it is claimed.
fn follows_opaque_contents(
    nodes: &NodeSlab,
    parent: RawNodeId,
    child: RawNodeId,
    scan: &mut ContentsScan,
) -> bool {
    let Some(parent) = nodes.get_live(parent) else {
        return true;
    };
    for &sibling in &parent.children {
        if sibling == child {
            return false;
        }
        if nodes
            .get_live(sibling)
            .is_some_and(|s| s.inline_flow_role() == InlineFlowRole::Contents)
            && scan.holds_block(nodes, sibling)
        {
            return true;
        }
    }
    false
}

/// `Node::contributes_in_flow_block` worked out from the DOM as it is now,
/// for the `display: contents` wrappers [`may_be_taffy_box`] meets, each
/// answered once per [`RinchDocument::materialize_text_leaves`].
///
/// The rule is `recompute_contributes_in_flow_block`'s: a node contributes
/// when it is an in-flow block-level box, or when it is a `display: contents`
/// wrapper or a non-atomic `display: inline` element (the kinds the inline
/// walk descends through) with a child that contributes.
#[derive(Default)]
pub(crate) struct ContentsScan {
    answers: HashMap<RawNodeId, bool>,
}

impl ContentsScan {
    fn holds_block(&mut self, nodes: &NodeSlab, id: RawNodeId) -> bool {
        if let Some(&answer) = self.answers.get(&id) {
            return answer;
        }
        // Post-order, iterative: author markup may be deep.
        let mut stack = vec![(id, false)];
        while let Some((node_id, folded)) = stack.pop() {
            if self.answers.contains_key(&node_id) {
                continue;
            }
            let Some(node) = nodes.get_live(node_id) else {
                self.answers.insert(node_id, false);
                continue;
            };
            let role = node.inline_flow_role();
            let descends = role == InlineFlowRole::Contents
                || (role == InlineFlowRole::Inline
                    && node.is_element()
                    && node.display_mode == DisplayMode::Inline);
            if role == InlineFlowRole::InFlowBlock || !descends {
                self.answers
                    .insert(node_id, role == InlineFlowRole::InFlowBlock);
                continue;
            }
            if !folded {
                stack.push((node_id, true));
                stack.extend(node.children.iter().map(|&c| (c, false)));
                continue;
            }
            let value = node
                .children
                .iter()
                .any(|c| self.answers.get(c).copied().unwrap_or(false));
            self.answers.insert(node_id, value);
        }
        self.answers.get(&id).copied().unwrap_or(false)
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

fn is_leafless_text(node: &Node) -> bool {
    matches!(node.kind, NodeKind::Text(_)) && node.taffy_id.is_none()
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
    /// leaf from birth. The node is queued in `dirty_text_contexts` for its
    /// parent's text styles.
    pub(crate) fn materialize_text_leaves(&mut self, scope: Option<&crate::ifc_scope::IfcScope>) {
        let mut wanted: Vec<RawNodeId> = match scope {
            // A scope holds no disconnected node.
            Some(scope) => scope
                .nodes
                .iter()
                .copied()
                .filter(|&id| self.tree.nodes.get_live(id).is_some_and(is_leafless_text))
                .collect(),
            None => {
                let mut out = Vec::new();
                let mut stack = vec![self.tree.root_id];
                while let Some(id) = stack.pop() {
                    let Some(node) = self.tree.nodes.get_live(id) else {
                        continue;
                    };
                    if is_leafless_text(node) {
                        out.push(id);
                    }
                    stack.extend(node.children.iter().copied());
                }
                out
            }
        };
        let mut scan = ContentsScan::default();
        wanted.retain(|&id| may_be_taffy_box(&self.tree.nodes, id, &mut scan));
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
        let text = match &self.tree.nodes[id].kind {
            NodeKind::Text(t) => t.content.clone(),
            _ => return,
        };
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
        let context = NodeContext::Text(unstyled_text_measure(id, &text));
        let Ok(leaf) = self
            .tree
            .taffy
            .new_leaf_with_context(taffy::Style::default(), context)
        else {
            return;
        };
        self.tree.nodes[id].taffy_id = Some(leaf);
        self.tree.taffy_map.insert(leaf, id);
        self.tree.ifc.dirty_text_contexts.insert(id);
        self.tree.perf.bump(crate::perf::Counter::TextLeavesMade);
        if let Some(parent_taffy) = self.tree.nodes[parent_id].taffy_id {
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
        let Some(leaf) = node.taffy_id.take() else {
            return;
        };
        if let Some(parent) = self.tree.taffy.parent(leaf) {
            let _ = self.tree.taffy.mark_dirty(parent);
        }
        self.tree.taffy_map.remove(&leaf);
        let _ = self.tree.taffy.remove(leaf);
        self.tree.ifc.dirty_text_contexts.remove(&id);
        self.tree.perf.bump(crate::perf::Counter::TextLeavesFreed);
    }
}
