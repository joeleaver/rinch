//! Which selection the user has, and who has the keyboard with it.
//!
//! There is one selection, as in a browser, and it is somebody's: a text
//! field's or an editor's own, or read-only text of the page
//! ([`TextSelection`]), which belongs to whatever it **starts in**.
//!
//! **One rule: a text holder (a field, an editor, a widget with an input
//! method) keeps the keyboard and the page's selection together only when that
//! selection starts inside it.** So:
//!
//! - selecting the text of a focused widget, or of a component a focused
//!   editor's node view draws, leaves it the keyboard;
//! - selecting text anywhere else takes the keyboard from the holder;
//! - a holder that gets the keyboard, by whatever route, ends a selection that
//!   is not in it.
//!
//! What is no text holder (a button, a link, a `<select>`, a render surface)
//! has no selection to compete, and neither moves the other. A press in a
//! `data-nofocus` region while a holder has the keyboard selects nothing, as a
//! prevented `mousedown` does not.
//!
//! An editor has a selection of its own too, so inside one the later wins: its
//! range collapses to a caret when text in a node view is selected
//! ([`RinchApp::settle_selection_owner`]), and that text's selection goes when
//! the editor's is a range again ([`RinchApp::yield_node_view_selection`]).
//!
//! The table of what Chrome does, row by row, is in
//! `docs/internals/focus-and-keyboard.md` ("The selection and the keyboard").

use super::text_selection_all::is_within;
use super::text_selection_order::root_node;
use super::*;

impl RinchApp {
    /// Whether `target` is text with a selection of its own.
    fn is_text_holder(&self, target: FocusTarget) -> bool {
        match target {
            FocusTarget::Input(_) => true,
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(_) => true,
            FocusTarget::Node(id) => crate::focus_registry::wants_ime(self.doc_key(), id),
            FocusTarget::None | FocusTarget::Surface(_) | FocusTarget::Select(_) => false,
        }
    }

    /// Whether a text holder has the keyboard.
    pub(super) fn selection_is_the_holders(&self) -> bool {
        self.is_text_holder(self.focus_target)
    }

    /// Whether the page's selection starts inside `target`'s element. `None`
    /// with no selection, or when the text it started in is gone, which says
    /// nothing about whose it was. A page selected whole is in none.
    fn page_selection_starts_in(&self, target: FocusTarget) -> Option<bool> {
        let sel = self.text_selection.as_ref()?;
        let element = match target {
            FocusTarget::Input(id) | FocusTarget::Node(id) => id,
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => id,
            FocusTarget::None | FocusTarget::Surface(_) | FocusTarget::Select(_) => {
                return Some(false);
            }
        };
        let doc = self.doc.as_ref()?.borrow();
        doc.tree.get(sel.ifc_node_id)?;
        let start = root_node(&doc.tree, sel.ifc_node_id);
        Some(!sel.page && is_within(&doc.tree, start, element))
    }

    /// `target` takes the keyboard, perhaps again: the page's selection goes
    /// if `target` is a text holder it does not start in, with a drag that was
    /// making it.
    pub(super) fn yield_page_selection_to(&mut self, target: FocusTarget) {
        if self.is_text_holder(target) && self.page_selection_starts_in(target) != Some(true) {
            self.clear_text_selection();
        }
    }

    /// After a press or drag that selected page text: a text holder it does
    /// not start in, which kept the keyboard through the press (one on
    /// something clickable leaves an editor focused), loses it; an editor it
    /// does start in keeps it, with its own range collapsed. Runs the app's
    /// blur handlers, so no document borrow may be held.
    pub(super) fn settle_selection_owner(&mut self) {
        if !self.selection_is_the_holders()
            || self.text_selection.as_ref().is_none_or(|s| s.is_empty())
        {
            return;
        }
        match self.page_selection_starts_in(self.focus_target) {
            Some(false) => {
                self.set_focus_target(FocusTarget::None);
            }
            #[cfg(feature = "windowing")]
            Some(true) => {
                if let Some(handle) = self.editor_with_competing_range() {
                    handle.collapse_selection();
                    self.refresh_editor_overlays();
                }
            }
            _ => {}
        }
    }

    /// The focused editor's selection may have changed: the selection of text
    /// in one of its node views goes when the editor's own is a range.
    #[cfg(feature = "windowing")]
    pub(super) fn yield_node_view_selection(&mut self) {
        if self.text_selection.as_ref().is_some_and(|s| !s.is_empty())
            && self.editor_with_competing_range().is_some()
        {
            self.clear_text_selection();
        }
    }

    /// The focused editor, when its own selection is a range beside the page's.
    /// A node selection of the node whose view draws the selected text is not
    /// one: the user works inside the node that is selected.
    #[cfg(feature = "windowing")]
    fn editor_with_competing_range(&self) -> Option<crate::editor::EditorHandle> {
        let FocusTarget::Editor(container) = self.focus_target else {
            return None;
        };
        let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
        let own = handle.selection();
        if own.is_empty() {
            return None;
        }
        let sel = self.text_selection.as_ref()?;
        let doc = self.doc.as_ref()?.borrow();
        let mut at = Some(root_node(&doc.tree, sel.ifc_node_id));
        while let Some((id, node)) = at.and_then(|id| Some((id, doc.tree.get(id)?))) {
            if id == container {
                break;
            }
            if node.attributes().contains_key("data-pm-type")
                && handle.node_selection_at_host(id).as_ref() == Some(&own)
            {
                return None;
            }
            at = node.parent;
        }
        Some(handle)
    }

    /// Whether `pressed` is in a `<button>` with no `user-select` of its own
    /// that makes it selectable: a press there leaves the page's selection as
    /// it is, whatever the button stands in.
    pub(super) fn in_unselectable_button(tree: &rinch_dom::NodeTree, pressed: Option<u64>) -> bool {
        let mut at = pressed;
        while let Some(node) = at.and_then(|id| tree.get(id)) {
            if node.computed_style.user_select.is_selectable() {
                return false;
            }
            if node.tag() == Some("button") {
                return true;
            }
            at = node.parent;
        }
        false
    }
}
