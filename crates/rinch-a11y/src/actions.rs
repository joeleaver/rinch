//! The actions a node offers a screen reader (design 4.2). The shell carries
//! them out (`crates/rinch/src/a11y/`); a request for one a node did not
//! offer is dropped there.

use accesskit::{Action, Node as AkNode, Role};
use rinch_dom::{Node, NodeTree};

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

/// What an element is to the click of what sits inside it (design 4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ClickGate {
    /// Neither: the question goes on to its parent.
    #[default]
    Through,
    /// It has a click handler (`data-rid`) and is enabled: its descendants
    /// offer `Click`, which the shell carries to that handler (the nearest
    /// one, `activate_focused_node`).
    Handler,
    /// It is disabled (`disabled` or `aria-disabled="true"`, as the states
    /// say): nothing inside it is clicked through it.
    Stops,
}

/// `node`'s [`ClickGate`]. The tree keeps each element's as last derived,
/// and re-derives a subtree when its root's changes.
pub(crate) fn click_gate(node: &Node) -> ClickGate {
    if !node.is_element() {
        ClickGate::Through
    } else if rinch_dom::node::node_is_disabled(node)
        || node
            .attributes()
            .get("aria-disabled")
            .is_some_and(|v| v.trim() == "true")
    {
        ClickGate::Stops
    } else if node.attributes().contains_key("data-rid") {
        ClickGate::Handler
    } else {
        ClickGate::Through
    }
}

/// Whether an ancestor of `node` has a click handler, with no disabled
/// element between: Chrome's "click ancestor" action, which it offers on
/// everything inside a clickable element, text included.
pub(crate) fn inherits_click(tree: &NodeTree, node: &Node) -> bool {
    let mut cur = node.parent;
    while let Some(p) = cur {
        let Some(n) = tree.get(p) else { return false };
        match click_gate(n) {
            ClickGate::Handler => return true,
            ClickGate::Stops => return false,
            ClickGate::Through => cur = n.parent,
        }
    }
    false
}

/// Add the actions element `node` (sent as `role`, with its states already
/// on `ak`) offers. A `hidden` node offers nothing.
pub(crate) fn add_actions(tree: &NodeTree, node: &Node, role: Role, ak: &mut AkNode, hidden: bool) {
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
    if is_clickable(role)
        || node.attributes().contains_key("data-rid")
        || inherits_click(tree, node)
    {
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
