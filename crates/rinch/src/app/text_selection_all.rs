//! Select All (Ctrl+A) of read-only text: the text a selection is in, or the
//! whole page's when there is none (#3985).
//!
//! Chrome 159 always takes the page, whatever is selected or focused, short of
//! a text field; with a modal dialog open, the dialog's text only. rinch keeps
//! to the element a selection is in (a mail, a message), as a browser keeps to
//! a mail in its own frame, and takes the page otherwise.
//!
//! **A page selected whole stays whole** (Chrome 159, measured by what it
//! highlights and copies): after Ctrl+A, text added at either end, a list's row
//! dropped, or all the content replaced by other content leaves everything
//! there is now selected. A selection made by a drag does not behave so: its
//! ends stay where they were, and with their text gone nothing is selected.
//! `TextSelection::page` tells the two apart.

use super::text_selection_order::{outermost_root, root_node};
use super::text_selection_roots::{root_len, selectable_roots, selection_host};
use super::text_selection_text::has_content;
use super::*;

impl RinchApp {
    /// Select all the read-only text the current selection is in: every
    /// selectable root under the element that makes it selectable. With no
    /// selection, or after a Select All of the page, all the page's, if `page`
    /// says so. With a widget that has an input method focused, its own text.
    ///
    /// An open `trap_focus` overlay is the page: nothing behind it is
    /// selected. An open menu has the keyboard, and nothing is selected; one
    /// that is not on screen, or is behind that overlay, does not count.
    ///
    /// `false` when there is nothing to select.
    pub(super) fn select_all_text(&mut self, page: bool) -> bool {
        // A field or an editor answers for itself. A widget with an input
        // method has its own text selected, as Chrome's `EditContext` has.
        let widget = match self.focus_target {
            FocusTarget::Node(id) if self.selection_is_the_holders() => Some(id),
            _ if self.selection_is_the_holders() => return false,
            _ => None,
        };
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let trap = self.page_trap();
        let menu_open = {
            let d = doc.borrow();
            events::open_popup_roots(self.doc_key()).iter().any(|root| {
                let id = root.node_id();
                rinch_core::dom::DomFocus::is_rendered(&*d, id)
                    && trap.is_none_or(|t| is_within(&d.tree, id.0, t))
            })
        };
        if menu_open {
            return false;
        }
        let held = {
            let d = doc.borrow();
            let tree = &d.tree;
            self.text_selection
                .as_ref()
                .filter(|s| !s.page)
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
        if let Some(widget) = widget {
            return (page || held.is_some()) && self.select_all_under(widget, false);
        }
        match held {
            Some(host) => self.select_all_under(host, false),
            None if page => {
                let root = doc.borrow().tree.root_id;
                let top = trap.unwrap_or(root);
                self.select_all_under(top, true)
            }
            None => false,
        }
    }

    /// The open overlay that traps the focus, which is then the page.
    fn page_trap(&self) -> Option<u64> {
        let focused = match self.focus_target {
            FocusTarget::Input(id) | FocusTarget::Node(id) => Some(id),
            _ => None,
        };
        self.tab_trap_root(focused)
    }

    /// After a layout, for [`Self::refresh_text_selection`]: select the page
    /// again if it was selected whole (see the module docs). A page with no
    /// text for now (a route still loading) keeps an empty selection, which
    /// the text that comes fills. `false` for any other selection.
    pub(super) fn renew_page_selection(&mut self) -> bool {
        // Both ends as Select All left them: a Shift+click or Shift+Arrow
        // since has put the focus where the user wants it.
        if !self
            .text_selection
            .as_ref()
            .is_some_and(|s| s.page && s.anchor_side.takes_floats && s.focus_side.takes_floats)
        {
            return false;
        }
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let root = doc.borrow().tree.root_id;
        let top = self.page_trap().unwrap_or(root);
        if !self.select_all_under(top, true) {
            self.clear_text_selection();
            let mut empty = TextSelection::at(root, 0);
            empty.page = true;
            empty.anchor_side.takes_floats = true;
            empty.focus_side.takes_floats = true;
            empty.painted_generation = doc.borrow().tree.hit_cache.shape_generation();
            self.text_selection = Some(empty);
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
        sel.page = page;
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
pub(super) fn is_within(tree: &rinch_dom::NodeTree, node: u64, top: u64) -> bool {
    let mut at = Some(node);
    while let Some(id) = at {
        if id == top {
            return true;
        }
        at = tree.get(id).and_then(|n| n.parent);
    }
    false
}
