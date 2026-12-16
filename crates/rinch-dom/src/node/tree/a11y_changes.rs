//! [`A11yChanges`], what changed for an accessibility tree since it last
//! looked (#2737, `docs/design/accessibility-tree.md`, section 3.1).
//!
//! `NodeTree::a11y_changes` is `None` until assistive technology activates
//! the document's window, and every `note_*` below tests that `Option` and
//! returns: a document no screen reader reads pays one branch per mutation,
//! no counter and no allocation. Active, it records the nodes whose own data
//! changed and the parents whose child list changed, which `rinch-a11y`
//! takes once per turn. It holds no AccessKit types, so `rinch-dom` keeps no
//! accessibility dependency.
//!
//! It also answers which subtrees may have moved or changed visibility
//! ([`NodeTree::take_a11y_moves`], #3672): the damage path's own list,
//! `PaintDamage::paint_dirty_nodes`. Every change that moves a box or
//! restyles it pushes the node there for the paint, so the subtrees of those
//! nodes are the only ones whose bounds or `hidden` an accessibility tree has
//! to compare again. The paint drains that list on its own schedule, so the
//! recorder keeps what a paint drained before the tree took it.

use std::collections::HashSet;

use crate::node::{NodeTree, RawNodeId};

/// The changes an accessibility tree has not taken yet.
#[derive(Debug, Default)]
pub struct A11yChanges {
    /// Nodes whose attributes or text changed.
    pub attrs: HashSet<RawNodeId>,
    /// Parents whose child list changed.
    pub children: HashSet<RawNodeId>,
    /// Paint-dirty nodes a paint drained before [`NodeTree::take_a11y_moves`]
    /// took them.
    moved: Vec<RawNodeId>,
    /// How many entries at the front of `paint_dirty_nodes` were already
    /// taken: the list only grows between two paints, so the rest are new.
    damage_taken: usize,
    /// A whole-document restyle came, which marks no node.
    everything: bool,
}

impl A11yChanges {
    /// Whether nothing has been recorded since the last take.
    pub fn is_empty(&self) -> bool {
        self.attrs.is_empty() && self.children.is_empty()
    }

    /// The paint is about to drain `paint_dirty_nodes`: keep what of it was
    /// not taken yet.
    fn paint_consumed(&mut self, dirty: &[RawNodeId]) {
        if let Some(fresh) = dirty.get(self.damage_taken..) {
            self.moved.extend_from_slice(fresh);
        }
        self.damage_taken = 0;
    }

    /// Empty every set in place, keeping its room, so the next turn's first
    /// write does not allocate.
    pub fn clear(&mut self) {
        self.attrs.clear();
        self.children.clear();
    }
}

impl NodeTree {
    /// Start recording accessibility changes (an AT activated the window).
    /// Recording that is already on is left as it is.
    pub fn enable_a11y_changes(&mut self) {
        if self.a11y_changes.is_none() {
            self.a11y_changes = Some(Box::default());
        }
    }

    /// Stop recording and drop what was recorded (the AT went away).
    pub fn disable_a11y_changes(&mut self) {
        self.a11y_changes = None;
    }

    /// `node`'s attributes or text changed. Free while recording is off.
    #[inline]
    pub(crate) fn note_a11y_attrs(&mut self, node: RawNodeId) {
        if let Some(c) = self.a11y_changes.as_deref_mut() {
            c.attrs.insert(node);
        }
    }

    /// The roots of the subtrees whose boxes may have moved, been restyled
    /// or changed visibility since the last call, into `out` (cleared
    /// first): the nodes the damage path marked paint-dirty since then. Answers
    /// `true` when a whole-document restyle came between, which marks no
    /// node: then every box may have changed. Nothing (`false`) while
    /// recording is off.
    ///
    /// An entry can name a node since removed, one no accessibility tree
    /// exposes (an anonymous block box, a list marker), or one pushed
    /// twice; the caller sorts that out.
    pub fn take_a11y_moves(&mut self, out: &mut Vec<RawNodeId>) -> bool {
        out.clear();
        let Some(c) = self.a11y_changes.as_deref_mut() else {
            return false;
        };
        out.append(&mut c.moved);
        let dirty = &self.damage.paint_dirty_nodes;
        if let Some(fresh) = dirty.get(c.damage_taken..) {
            out.extend_from_slice(fresh);
        }
        c.damage_taken = dirty.len();
        std::mem::take(&mut c.everything)
    }

    /// The paint is draining the damage lists (`consume_paint_dirty`): the
    /// recorder keeps what it has not taken. Free while recording is off.
    #[inline]
    pub(crate) fn note_a11y_paint_consumed(&mut self) {
        if let Some(c) = self.a11y_changes.as_deref_mut() {
            c.paint_consumed(&self.damage.paint_dirty_nodes);
            // Paints with no update between (a window whose tree has not
            // looked for a while) need not keep more entries than the tree
            // has nodes: past that, walking everything is cheaper.
            if c.moved.len() > self.nodes.len() {
                c.moved.clear();
                c.everything = true;
            }
        }
    }

    /// The whole document is being restyled (`note_full_restyle`), which
    /// pushes no node. Free while recording is off.
    #[inline]
    pub(crate) fn note_a11y_everything(&mut self) {
        if let Some(c) = self.a11y_changes.as_deref_mut() {
            c.everything = true;
        }
    }

    /// `parent`'s child list changed. Free while recording is off.
    #[inline]
    pub(crate) fn note_a11y_children(&mut self, parent: RawNodeId) {
        if let Some(c) = self.a11y_changes.as_deref_mut() {
            c.children.insert(parent);
        }
    }
}
