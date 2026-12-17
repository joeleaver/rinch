//! What a screen reader's actions do to the page (#2737, design 4.2). The
//! window's bridge (`crate::a11y`) maps an `ActionRequest`'s target back to a
//! DOM node it emitted, then calls one of these. Each runs the path the same
//! action takes from the keyboard, so the app sees what it sees when a user
//! does it by hand. (`Increment`/`Decrement` are arrow keys, sent by the
//! shell through the ordinary key path: `shell/rinch_runtime/native_events.rs`.)

use rinch_editable::EditCommand;

use super::*;

impl RinchApp {
    /// Whether `node_id` is still in the document and enabled. The bridge
    /// checked the node as it last sent it; a handler run since (a submit
    /// button disabling itself) may have changed that.
    pub(crate) fn a11y_target_live(&self, node_id: u64) -> bool {
        self.doc.as_ref().is_some_and(|doc| {
            let d = doc.borrow();
            d.tree.get(node_id).is_some() && !Self::node_is_disabled_in_tree(&d.tree, node_id)
        })
    }

    /// Whether `node_id` is still in the document, enabled or not: what a
    /// `ScrollIntoView` needs (#3773), since Chrome scrolls a disabled
    /// control into view as readily as an enabled one.
    pub(crate) fn a11y_node_present(&self, node_id: u64) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|doc| doc.borrow().tree.get(node_id).is_some())
    }

    /// [`Self::a11y_target_live`] for a `Click`, by the rules the tree
    /// offered it by (`rinch_a11y::click_is_live`): Chrome's disabled state,
    /// and no disabled control between the node and the handler. Not rinch's
    /// focus rule, which also holds disabled the text and plain elements
    /// inside a disabled fieldset, where a mouse click reaches an
    /// ancestor's handler (#3762).
    pub(crate) fn a11y_click_live(&self, node_id: u64) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|doc| rinch_a11y::click_is_live(&doc.borrow().tree, node_id))
    }

    /// `Focus`: the script focus path, with the focus ring, since the user
    /// moved the focus from their keyboard.
    pub(crate) fn a11y_focus(&mut self, node_id: u64) {
        self.focus_element_with_ring(node_id, true);
    }

    /// `Click`: focus it if it takes focus, then activate it as Enter on a
    /// focused node does: the nearest live click handler, a `<select>`
    /// opening, a checkbox's label.
    pub(crate) fn a11y_click(&mut self, node_id: u64, (vp_w, vp_h): (f32, f32)) {
        let focusable = self.doc.as_ref().is_some_and(|doc| {
            doc.borrow()
                .tree
                .get(node_id)
                .is_some_and(|n| Self::effective_tabindex(n).is_some())
        });
        if focusable {
            self.focus_element_with_ring(node_id, true);
        }
        self.activate_focused_node(node_id, vp_w, vp_h);
    }

    /// `SetValue` on a text field: focus it, select all, then insert the
    /// value (or delete, for `""`) through the text-input path, so `oninput`
    /// fires and undo records it, as typing does, then commit it
    /// (`onchange`). Returns whether the field took the focus as a text
    /// field (a disabled one does not). On a range
    /// input, the value is set as Chrome's slider sets it, with no focus
    /// move (`set_range_value`, #3714).
    pub(crate) fn a11y_set_value(&mut self, node_id: u64, value: &str) -> bool {
        if self.set_range_value(node_id, value) {
            return true;
        }
        self.focus_element_with_ring(node_id, true);
        if self.focus_target != FocusTarget::Input(node_id) || self.focused_input_state.is_none() {
            return false;
        }
        self.handle_input_edit_command(EditCommand::SelectAll);
        if value.is_empty() {
            self.handle_input_edit_command(EditCommand::DeleteBackward);
        } else {
            self.handle_input_edit_command(EditCommand::InsertText(value.to_string()));
        }
        // And committed, `onchange` at once, as Chrome sets a field's value
        // for an assistive technology (input and change events, #3714).
        self.fire_focused_input_change(Some(node_id));
        self.focused_input_baseline = self.focused_input_value.clone();
        true
    }

    /// `ScrollIntoView`: scrolls its scroll containers after the next layout.
    pub(crate) fn a11y_scroll_into_view(&mut self, node_id: u64) {
        if let Some(doc) = &self.doc {
            doc.borrow_mut()
                .request_scroll_into_view(rinch_core::dom::NodeId(node_id));
            self.scene_dirty = true;
        }
    }
}
