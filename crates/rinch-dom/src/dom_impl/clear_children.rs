//! Clearing an element's own children in one go: the bulk clears of
//! `set_inner_html` (which frees them) and `set_text_content` (which orphans
//! them).

use crate::RinchDocument;
use crate::node::RawNodeId;

/// What becomes of the children [`RinchDocument::clear_own_children`] takes
/// out.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cleared {
    /// Freed with their subtrees (`set_inner_html`): a handle kept to one
    /// names nothing afterwards (#723).
    Freed,
    /// Detached but kept alive (`set_text_content`): a handle app code still
    /// holds stays alive, styled and transitioning, and can be inserted again.
    Orphaned,
}

impl RinchDocument {
    /// Take `parent`'s own children out of its list, leaving its generated
    /// `::before` / `::after` boxes (#1630), and free or orphan each.
    ///
    /// One child at a time, from the last, each taken out of the list before
    /// the next one's hooks run (#3590). The next child's `:has()` removal
    /// hook reads its siblings from the list; a child freed while still
    /// listed was read there from a freed slot, and panicked. From the last,
    /// so each removal shifts only an `::after` box, not the rest of the
    /// list.
    ///
    /// The caller notes the child-list change itself, once, afterwards.
    pub(super) fn clear_own_children(&mut self, parent: RawNodeId, then: Cleared) {
        let (lo, hi) = self.own_children_range(parent);
        for at in (lo..hi).rev() {
            let child = self.tree.nodes[parent].children[at];
            // While it is still in the list: the `:has()` anchors it can be
            // completing (`relative_invalidation.rs`).
            self.note_relative_removal(child, at);
            // Its pixels are recorded where it was painted, under the parent
            // it was painted under, and its painted state forgotten, as
            // `remove_node` does (#966). Before a free: nothing can reach its
            // rects once `remove_subtree` has dropped it.
            self.mark_subtree_paint_dirty(child);
            // It leaves its inline-formatting state behind, as `remove_child`
            // and the moves do (#1073). The orphans' `ifc_root` marks are what
            // every IFC consumer reads: left in place, the orphaned roots
            // stayed roots, the next layout shaped them (#1069) and sized
            // their atomic inlines (#1040), for a subtree nothing paints.
            // Attaching the subtree again seeds a structural pass that marks
            // it. The two dirty sets are not scrubbed, for the same reason
            // `remove_child` does not: both are drained by the next layout,
            // and every consumer that measures or shapes asks for a mark
            // first — an atomic inline its own `ifc_root`, a text root a
            // marked child.
            self.clear_ifc_root_recursive(child);
            // Its contribution to the parent's Taffy children — for a spliced
            // `display: contents` child that is its children's slots, not its
            // own id (#517). Before a free, which drops the slab nodes the
            // contribution walk reads.
            if let Some(parent_taffy) = self.tree.taffy.taffy_of_node(parent) {
                self.taffy_detach_contribution(parent_taffy, child);
            }
            self.tree.nodes[parent].children.remove(at);
            self.tree.note_a11y_children(parent);
            self.tree.forget_press_in(parent, child);
            self.tree.nodes[child].parent = None;
            match then {
                Cleared::Freed => self.free_subtree(child),
                // The detach route that does not look like one (#699): the
                // orphaned subtree has no before-change style to animate from
                // if it is ever inserted again.
                Cleared::Orphaned => self.detach_subtree_styles(child),
            }
        }
    }
}
