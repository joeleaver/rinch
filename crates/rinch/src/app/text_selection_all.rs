//! Select All (Ctrl+A) of read-only text: the text a selection is in, or the
//! whole page's when there is none (#3985).
//!
//! Chrome 159 always takes the page, whatever is selected or focused, short of
//! a text field; with a modal dialog open, the dialog's text only. rinch keeps
//! to the element a selection is in (a mail, a message), as a browser keeps to
//! a mail in its own frame, and takes the page otherwise.

use super::text_selection_order::{outermost_root, root_node};
use super::text_selection_roots::{root_len, selectable_roots, selection_host};
use super::text_selection_text::has_content;
use super::*;

impl RinchApp {
    /// Select all the read-only text the current selection is in: every
    /// selectable root under the element that makes it selectable. With no
    /// selection, or after a Select All of the page, all the page's, if `page`
    /// says so.
    ///
    /// An open `trap_focus` overlay is the page: nothing behind it is
    /// selected. An open menu has the keyboard, and nothing is.
    ///
    /// `false` when there is nothing to select.
    pub(super) fn select_all_text(&mut self, page: bool) -> bool {
        if events::popup_is_open(self.doc_key()) {
            return false;
        }
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let focused = match self.focus_target {
            FocusTarget::Input(id) | FocusTarget::Node(id) => Some(id),
            _ => None,
        };
        let trap = self.tab_trap_root(focused);
        let held = {
            let d = doc.borrow();
            let tree = &d.tree;
            self.text_selection
                .as_ref()
                .filter(|s| s.page.is_none())
                .map(|s| s.ifc_node_id)
                .filter(|&a| tree.get(a).is_some())
                .filter(|&a| trap.is_none_or(|t| is_within(tree, root_node(tree, a), t)))
                .map(|a| selection_host(tree, a))
                // The element that makes it selectable may hold the overlay.
                .map(|host| match trap {
                    Some(t) if is_within(tree, t, host) => t,
                    _ => host,
                })
        };
        match held {
            Some(host) => self.select_all_under(host, false),
            None if page => {
                let top = trap.unwrap_or_else(|| doc.borrow().tree.root_id);
                self.select_all_under(top, true)
            }
            None => false,
        }
    }

    /// After a layout, for [`Self::refresh_text_selection`]: a page selected
    /// whole whose first or last text is gone (a virtual list dropped the row)
    /// is selected again, where a browser moves the lost end to the nearest
    /// place left. `false` when there is nothing of the kind to do.
    pub(super) fn renew_page_selection(&mut self) -> bool {
        let (Some(doc), Some(sel)) = (self.doc.clone(), &mut self.text_selection) else {
            return false;
        };
        let Some(top) = sel.page else {
            return false;
        };
        // Both ends as Select All left them: a Shift+click or Shift+Arrow
        // since has put the focus where the user wants it.
        if !(sel.anchor_side.takes_floats && sel.focus_side.takes_floats) {
            return false;
        }
        let (first, last) = (sel.ifc_node_id, sel.focus_node);
        let stand = {
            let d = doc.borrow();
            let cache = sel.cache(&d.tree);
            cache.index.contains_key(&first) && cache.index.contains_key(&last)
        };
        if stand {
            return false;
        }
        if !self.select_all_under(top, true) {
            self.clear_text_selection();
        }
        true
    }

    /// Select every selectable root under `top`, as the whole page or as the
    /// text a selection was in. `false`, and nothing changes, when there is
    /// none.
    fn select_all_under(&mut self, top: u64, page: bool) -> bool {
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let ends = {
            let d = doc.borrow();
            let mut roots = selectable_roots(&d.tree, top);
            if page {
                // A page is full of roots with nothing to select in them.
                roots.retain(|&r| has_content(&d.tree, r));
            }
            roots.first().zip(roots.last()).map(|(&first, &last)| {
                // The last root may be an inline-block inside the last
                // paragraph: the selection ends at the paragraph's end.
                let last = outermost_root(&d.tree, last, top);
                (first, last, root_len(&d.tree, last))
            })
        };
        let Some((first, last, end)) = ends else {
            return false;
        };
        let sel = self
            .text_selection
            .get_or_insert_with(|| TextSelection::at(first, 0));
        sel.ifc_node_id = first;
        sel.anchor_offset = 0;
        sel.focus_node = last;
        sel.focus_offset = end;
        sel.dragged = true;
        // A Shift+click after it extends by characters again (Chrome 158).
        sel.unit = None;
        sel.goal_x = None;
        sel.page = page.then_some(top);
        // Its ends are outside the paragraphs: every box is in.
        sel.anchor_side = EndSide {
            after_inline: false,
            takes_floats: true,
        };
        sel.focus_side = EndSide {
            after_inline: true,
            takes_floats: true,
        };
        self.paint_text_selection();
        true
    }
}

/// Whether `node` is `top` or inside it.
fn is_within(tree: &rinch_dom::NodeTree, node: u64, top: u64) -> bool {
    let mut at = Some(node);
    while let Some(id) = at {
        if id == top {
            return true;
        }
        at = tree.get(id).and_then(|n| n.parent);
    }
    false
}
