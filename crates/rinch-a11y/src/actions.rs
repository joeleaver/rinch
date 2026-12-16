//! The actions a node offers a screen reader (design 4.2). The shell carries
//! them out (`crates/rinch/src/a11y/`); a request for one a node did not
//! offer is dropped there.

use accesskit::{Action, Node as AkNode, Role};
use rinch_dom::Node;

use crate::role::is_text_field;

/// The roles that are clicked: controls whose activation is their point.
fn is_clickable(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::Link
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::Tab
            | Role::ComboBox
            | Role::ListBoxOption
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::TreeItem
            | Role::DisclosureTriangle
    )
}

/// Add the actions element `node` (sent as `role`, with its states already
/// on `ak`) offers.
pub(crate) fn add_actions(node: &Node, role: Role, ak: &mut AkNode) {
    ak.add_action(Action::ScrollIntoView);
    if ak.is_disabled() {
        return;
    }
    if rinch_dom::effective_tabindex(node).is_some() {
        ak.add_action(Action::Focus);
    }
    if is_clickable(role) || node.attributes().contains_key("data-rid") {
        ak.add_action(Action::Click);
    }
    if matches!(role, Role::Slider | Role::SpinButton) {
        ak.add_action(Action::Increment);
        ak.add_action(Action::Decrement);
    }
    if is_text_field(role) && !ak.is_read_only() {
        ak.add_action(Action::SetValue);
    }
}
