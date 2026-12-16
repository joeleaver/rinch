//! The actions a node offers a screen reader (design 4.2). The shell carries
//! them out (`crates/rinch/src/a11y/`); a request for one a node did not
//! offer is dropped there.

use accesskit::{Action, Node as AkNode, Role};
use rinch_dom::form_control::step::{is_number_input, is_range_input};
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
    /// A `<fieldset>` disabled by `disabled` (or rinch's `data-disabled`)
    /// and not by `aria-disabled`: it stops the click of what is inside it
    /// except for its first `<legend>` child's subtree, which HTML exempts
    /// from the fieldset's disabling (`rinch_dom::node_is_disabled_in_tree`,
    /// whose answer the shell checks before it clicks). Which legend is
    /// first can change with the fieldset's children, so the tree derives
    /// its whole subtree again when they change (#3715).
    StopsBesideLegend,
}

/// `node`'s [`ClickGate`]. The tree keeps each element's as last derived,
/// and re-derives a subtree when its root's changes.
pub(crate) fn click_gate(node: &Node) -> ClickGate {
    if !node.is_element() {
        ClickGate::Through
    } else if node
        .attributes()
        .get("aria-disabled")
        .is_some_and(|v| v.trim() == "true")
    {
        ClickGate::Stops
    } else if rinch_dom::node::node_is_disabled(node) {
        if node.tag() == Some("fieldset") {
            ClickGate::StopsBesideLegend
        } else {
            ClickGate::Stops
        }
    } else if node.attributes().contains_key("data-rid") {
        ClickGate::Handler
    } else {
        ClickGate::Through
    }
}

/// Whether an ancestor of `node` has a click handler, with no disabled
/// element between: Chrome's "click ancestor" action, which it offers on
/// everything inside a clickable element, text included. A disabled
/// fieldset's first legend is not behind its fieldset
/// ([`ClickGate::StopsBesideLegend`]).
pub(crate) fn inherits_click(tree: &NodeTree, node: &Node) -> bool {
    let mut child = node.id;
    let mut cur = node.parent;
    while let Some(p) = cur {
        let Some(n) = tree.get(p) else { return false };
        match click_gate(n) {
            ClickGate::Handler => return true,
            ClickGate::Stops => return false,
            ClickGate::StopsBesideLegend
                if rinch_dom::first_legend_child(tree, n) != Some(child) =>
            {
                return false;
            }
            ClickGate::StopsBesideLegend | ClickGate::Through => {
                child = p;
                cur = n.parent;
            }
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
    // focus: a native range or number `<input>`, which rinch steps from the
    // keyboard as Chrome does (#3714; a read-only number does not step), or
    // an app's own control (`role=slider`/`spinbutton` with a key handler).
    // Another `<input>` given one of those roles has no such keys.
    let range = is_range_input(node);
    let number = is_number_input(node);
    let steps = if node.tag() == Some("input") {
        range || number && !ak.is_read_only()
    } else {
        matches!(role, Role::Slider | Role::SpinButton)
    };
    if focusable && steps {
        ak.add_action(Action::Increment);
        ak.add_action(Action::Decrement);
    }
    // A number field (`input type=number`, a spin button) takes typed text,
    // and a range input is set to a value (`readonly` does not apply to it).
    let typed = is_text_field(role) || (role == Role::SpinButton && node.tag() == Some("input"));
    if typed && !ak.is_read_only() || range {
        ak.add_action(Action::SetValue);
    }
}
