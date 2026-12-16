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
/// on `ak`) offers. A `hidden` node offers nothing.
pub(crate) fn add_actions(node: &Node, role: Role, ak: &mut AkNode, hidden: bool) {
    if hidden {
        return;
    }
    ak.add_action(Action::ScrollIntoView);
    if ak.is_disabled() {
        return;
    }
    let focusable = rinch_dom::effective_tabindex(node).is_some();
    if focusable {
        ak.add_action(Action::Focus);
    }
    if is_clickable(role) || node.attributes().contains_key("data-rid") {
        ak.add_action(Action::Click);
    }
    // Stepped by arrow keys on the focused control, so only one that takes
    // focus, and only an app's own control (`role=slider`/`spinbutton`
    // with a key handler): rinch does not step a native range or number
    // `<input>` from the keyboard, so offering it there would do nothing.
    if focusable && node.tag() != Some("input") && matches!(role, Role::Slider | Role::SpinButton) {
        ak.add_action(Action::Increment);
        ak.add_action(Action::Decrement);
    }
    // A number field (`input type=number`, a spin button) takes typed text.
    let typed = is_text_field(role) || (role == Role::SpinButton && node.tag() == Some("input"));
    if typed && !ak.is_read_only() {
        ak.add_action(Action::SetValue);
    }
}
