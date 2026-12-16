//! Stepping `<input type=range>` and `<input type=number>` from the keyboard,
//! as Chrome's default actions do (#3714), and setting a range input's value
//! from an assistive technology. The numbers are rinch-dom's
//! ([`rinch_dom::form_control::step`]); this is where the key arrives and
//! the app hears it.
//!
//! - A **range input** takes generic focus (`FocusTarget::Node`; it is no
//!   text field, whatever handlers it carries). ArrowUp and ArrowRight raise
//!   it a step, ArrowDown and ArrowLeft lower it (Left and Right swap in a
//!   right-to-left input), Page Up and Page Down move a tenth of the range,
//!   Home and End go to the ends. A step that changes the value writes the
//!   `value` attribute and fires `oninput`, then `onchange`; the key is the
//!   input's either way, so it does not scroll the page.
//! - A **number input** is a text field. ArrowUp and ArrowDown (not
//!   Alt+ArrowDown) replace its text with the stepped value through the edit
//!   path, so `oninput` fires as typing does, then commit it, so `onchange`
//!   fires at once as Chrome's spin does, not at the blur. A read-only one
//!   does not step.

use rinch_core::dom::NodeId;
use rinch_dom::form_control::step::{
    StepKey, StepRange, format_number, is_number_input, is_range_input,
};
use rinch_editable::EditCommand;

use super::*;

impl RinchApp {
    /// A key on the focused range input; answers whether the input took it.
    pub(super) fn step_focused_range(&mut self, key: KeyCode) -> bool {
        let FocusTarget::Node(id) = self.focus_target else {
            return false;
        };
        let step_key = match key {
            KeyCode::ArrowUp => StepKey::Up,
            KeyCode::ArrowDown => StepKey::Down,
            KeyCode::ArrowLeft => StepKey::Left,
            KeyCode::ArrowRight => StepKey::Right,
            KeyCode::PageUp => StepKey::PageUp,
            KeyCode::PageDown => StepKey::PageDown,
            KeyCode::Home => StepKey::Home,
            KeyCode::End => StepKey::End,
            _ => return false,
        };
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let next = {
            let d = doc.borrow();
            let Some(node) = d.tree.get(id) else {
                return false;
            };
            if !is_range_input(node) || Self::node_is_disabled_in_tree(&d.tree, id) {
                return false;
            }
            let Some(range) = StepRange::of(node) else {
                return false;
            };
            let current = range.range_value(node.attributes().get("value"));
            range
                .range_key(current, step_key, node.computed_style.direction_rtl)
                .filter(|&v| v != current)
        };
        if let Some(v) = next {
            self.write_range_value(id, v, true);
        }
        true
    }

    /// `SetValue` on a range input: `value` sanitized onto its range and
    /// step, and, when that changes it, `oninput` then `onchange`, as
    /// Chrome's slider takes the action. Answers whether the node is a
    /// range input.
    #[cfg(feature = "a11y")]
    pub(crate) fn set_range_value(&mut self, id: u64, value: &str) -> bool {
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let next = {
            let d = doc.borrow();
            let Some(node) = d.tree.get(id).filter(|n| is_range_input(n)) else {
                return false;
            };
            let Some(range) = StepRange::of(node) else {
                return false;
            };
            let current = range.range_value(node.attributes().get("value"));
            Some(range.range_value(Some(value))).filter(|&v| v != current)
        };
        if let Some(v) = next {
            self.write_range_value(id, v, true);
        }
        true
    }

    /// Write a range input's new value and tell the app: `oninput`, then
    /// (`change`) `onchange`, each the nearest one up from the input
    /// (`input` and `change` bubble on the web), dispatched with no borrow
    /// held. A pointer drag fires only `oninput` per move, and `onchange`
    /// at the release ([`Self::release_range_drag`]).
    pub(super) fn write_range_value(&mut self, id: u64, value: f64, change: bool) {
        let Some(doc) = self.doc.clone() else { return };
        let text = format_number(value);
        let (input, change_handler) = {
            let mut d = doc.borrow_mut();
            // The live value: its default, which the step counts from, stays.
            d.set_live_value(id, &text);
            d.mark_dirty(NodeId(id));
            (
                Self::input_attr_handler_up(&d.tree, id, "data-oninput"),
                Self::input_attr_handler_up(&d.tree, id, "data-onchange"),
            )
        };
        if let Some(hid) = input {
            events::dispatch_input_event(events::EventHandlerId(hid), text.clone());
        }
        if change {
            // A key during a pointer drag commits its value: the release
            // owes a `change` only for a move after it (Chrome fires one).
            if let Some(drag) = self.range_drag.as_mut().filter(|d| d.node == id) {
                drag.start = value;
            }
            if let Some(hid) = change_handler {
                events::dispatch_input_event(events::EventHandlerId(hid), text);
            }
        }
        self.scene_dirty = true;
    }

    /// Whether the focused text field is an `<input type=number>`.
    pub(super) fn focused_input_is_number(&self) -> bool {
        let (Some(id), Some(doc)) = (self.focused_input_node_id, &self.doc) else {
            return false;
        };
        doc.borrow().tree.get(id).is_some_and(is_number_input)
    }

    /// ArrowUp (`up`) or ArrowDown on the focused number input; answers
    /// whether the input took the key (a read-only one does not, nor
    /// Alt+ArrowDown).
    pub(super) fn step_focused_number(&mut self, up: bool, alt: bool) -> bool {
        if !up && alt || self.live_focused_input_handler().is_none() {
            return false;
        }
        let Some(id) = self.focused_input_node_id else {
            return false;
        };
        if self.focused_input_is_readonly() {
            return false;
        }
        // Step what the field displays (issue #238).
        self.adopt_focused_input_value_from_dom();
        let next = {
            let Some(doc) = &self.doc else { return false };
            let d = doc.borrow();
            let Some(range) = d.tree.get(id).and_then(StepRange::of) else {
                return false;
            };
            range.number_step(&self.focused_input_value, if up { 1 } else { -1 })
        };
        if let Some(v) = next {
            self.handle_input_edit_command(EditCommand::SelectAll);
            self.handle_input_edit_command(EditCommand::InsertText(format_number(v)));
            self.fire_focused_input_change(Some(id));
            self.focused_input_baseline = self.focused_input_value.clone();
        }
        true
    }

    /// The focused field's `data-onchange` (the nearest one up from it), fired
    /// when its value changed since the last commit point
    /// (`focused_input_baseline`, issue #226), with the `value` the field
    /// displays. Answers whether it fired. The caller moves the baseline.
    pub(super) fn fire_focused_input_change(&mut self, node_id: Option<u64>) -> bool {
        let (handler, payload) = match (node_id, &self.doc) {
            (Some(nid), Some(doc)) => {
                let d = doc.borrow();
                (
                    Self::input_attr_handler_up(&d.tree, nid, "data-onchange"),
                    rinch_dom::form_control::control_value(&d.tree.nodes, nid)
                        .map(|v| v.into_owned()),
                )
            }
            _ => (None, None),
        };
        let Some(hid) = handler.filter(|&hid| {
            self.focused_input_value != self.focused_input_baseline
                && events::has_input_handler(events::EventHandlerId(hid))
        }) else {
            return false;
        };
        // Payload: the live `value` attribute — what the field displays and
        // what the web backend delivers — falling back to the keystroke
        // buffer. The buffer-vs-baseline gate above stays authoritative for
        // "did the user change anything".
        let payload = payload.unwrap_or_else(|| self.focused_input_value.clone());
        events::dispatch_input_event(events::EventHandlerId(hid), payload);
        // A controlled change handler may have rewritten the value (e.g. a
        // normalize-on-commit); pull the rewrite into the editable state (a
        // no-op when nothing was rewritten, so the caret stays put).
        self.adopt_focused_input_value_from_dom();
        true
    }
}
