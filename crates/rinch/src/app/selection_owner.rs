//! Which selection the user has: a field's or editor's own, or the page's.
//!
//! There is one, as in a browser (Chrome 159, measured for Tab, a press and
//! `focus()`, on every kind of field):
//!
//! - **Text that takes the keyboard takes the selection.** The page's
//!   ([`TextSelection`]) goes when a text field, an editor or a widget with an
//!   input method gets the keyboard, whatever moved it there. A button, a
//!   link, a `<select>` or a render surface has no selection of its own, so
//!   the page's stays and Ctrl+C still copies it.
//! - **Page text that gets selected takes the keyboard from them**, unless the
//!   press was in a `data-nofocus` region: that one selects nothing, as a
//!   prevented `mousedown` does not.
//!
//! So the two never stand together, and copy need not choose. The arbiter
//! ([`RinchApp::set_focus_target_deferred`]) asks the first, for every route
//! the focus moves by; the two gestures that select by pointer end with the
//! second. Select All and the Shift chords act on the page only while nothing
//! here holds the keyboard.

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

    /// Whether the selection is that of the text holding the keyboard.
    pub(super) fn selection_is_the_holders(&self) -> bool {
        self.is_text_holder(self.focus_target)
    }

    /// `target` takes the keyboard, perhaps again: the page's selection goes
    /// if `target` has its own, with a drag that was making it.
    pub(super) fn yield_page_selection_to(&mut self, target: FocusTarget) {
        if self.is_text_holder(target) {
            self.clear_text_selection();
        }
    }

    /// After a press or drag in page text: a field or editor that kept the
    /// keyboard through it (a press on something clickable leaves an editor
    /// focused) loses it once something is selected. Runs the app's blur
    /// handlers, so no document borrow may be held.
    pub(super) fn claim_selection_for_page(&mut self) {
        if self.selection_is_the_holders()
            && self.text_selection.as_ref().is_some_and(|s| !s.is_empty())
        {
            self.set_focus_target(FocusTarget::None);
        }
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
