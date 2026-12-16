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

use std::collections::HashSet;

use crate::node::{NodeTree, RawNodeId};

/// The changes an accessibility tree has not taken yet.
#[derive(Debug, Default)]
pub struct A11yChanges {
    /// Nodes whose attributes or text changed.
    pub attrs: HashSet<RawNodeId>,
    /// Parents whose child list changed.
    pub children: HashSet<RawNodeId>,
}

impl A11yChanges {
    /// Whether nothing has been recorded since the last take.
    pub fn is_empty(&self) -> bool {
        self.attrs.is_empty() && self.children.is_empty()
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

    /// `parent`'s child list changed. Free while recording is off.
    #[inline]
    pub(crate) fn note_a11y_children(&mut self, parent: RawNodeId) {
        if let Some(c) = self.a11y_changes.as_deref_mut() {
            c.children.insert(parent);
        }
    }
}
