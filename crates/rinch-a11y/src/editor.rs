//! The rich-text editors' trees, merged into the window's (design 5).
//!
//! `rinch_editor_core::a11y` derives an editor's tree in its own ids; the
//! shell hands each new one to [`A11yTree::set_editor`](crate::A11yTree::set_editor),
//! which re-encodes it into the window's id space (`ids::editor_id`)
//! and holds it for the container. The container's node *is* the editor's
//! root: it takes the root's role, children, selection and actions, and keeps
//! its own name and bounds.

use std::collections::HashMap;

use accesskit::{Node as AkNode, NodeId, TextPosition, TextSelection, TreeUpdate};
use rinch_dom::node::RawNodeId;

use crate::ids::{dom_id, editor_id};

/// One editor's nodes: the latest it was handed, and what was sent of them.
#[derive(Debug, Default)]
pub(crate) struct EditorNodes {
    /// The root's node, ids re-encoded: overlaid on the container's.
    pub root: AkNode,
    /// Every other node, ids re-encoded.
    pub nodes: HashMap<NodeId, AkNode>,
    /// What the window's tree last sent of [`Self::nodes`], while the
    /// container was emitted. Emptied when the container leaves.
    pub sent: HashMap<NodeId, AkNode>,
    /// Handed a tree not yet sent.
    pub dirty: bool,
}

impl EditorNodes {
    /// Re-encode `update` (the editor's whole tree, in its own ids) for the
    /// editor at `container`. `None` when an id is past its field.
    pub(crate) fn remap(
        update: &TreeUpdate,
        number: u32,
        container: RawNodeId,
        root: RawNodeId,
    ) -> Option<Self> {
        let local_root = update.tree.as_ref().map_or(NodeId(0), |t| t.root);
        let map = |id: NodeId| {
            if id == local_root {
                Some(dom_id(container, root))
            } else {
                editor_id(number, id)
            }
        };
        let map_pos = |p: &TextPosition| {
            Some(TextPosition {
                node: map(p.node)?,
                character_index: p.character_index,
            })
        };
        let mut out = EditorNodes {
            dirty: true,
            ..Default::default()
        };
        for (id, node) in &update.nodes {
            let mut node = node.clone();
            let children: Option<Vec<NodeId>> = node.children().iter().map(|&c| map(c)).collect();
            node.set_children(children?);
            if let Some(sel) = node.text_selection() {
                let sel = TextSelection {
                    anchor: map_pos(&sel.anchor)?,
                    focus: map_pos(&sel.focus)?,
                };
                node.set_text_selection(sel);
            }
            if *id == local_root {
                out.root = node;
            } else {
                out.nodes.insert(map(*id)?, node);
            }
        }
        Some(out)
    }

    /// Lay the editor's root over the container's own derived node.
    pub(crate) fn overlay(&self, container: &mut AkNode) {
        container.set_role(self.root.role());
        container.set_children(self.root.children().to_vec());
        match self.root.text_selection() {
            Some(sel) => container.set_text_selection(*sel),
            None => container.clear_text_selection(),
        }
        for action in [
            accesskit::Action::Focus,
            accesskit::Action::SetTextSelection,
        ] {
            if self.root.supports_action(action) {
                container.add_action(action);
            }
        }
    }

    /// The nodes to send: every node that differs from what was sent (all
    /// of them when `full`), and remember them as sent.
    pub(crate) fn take_changed(&mut self, full: bool, out: &mut Vec<(NodeId, AkNode)>) {
        if full {
            self.sent.clear();
        }
        self.sent.retain(|id, _| self.nodes.contains_key(id));
        for (id, node) in &self.nodes {
            if self.sent.get(id) != Some(node) {
                out.push((*id, node.clone()));
                self.sent.insert(*id, node.clone());
            }
        }
        self.dirty = false;
    }
}
