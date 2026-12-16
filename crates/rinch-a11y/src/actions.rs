//! The actions a node offers a screen reader (design 4.2). The shell carries
//! them out (`crates/rinch/src/a11y/`); a request for one a node did not
//! offer is dropped there.

use accesskit::{Action, Node as AkNode, Role};
use rinch_dom::form_control::step::{is_number_input, is_range_input};
use rinch_dom::node::RawNodeId;
use rinch_dom::{Node, NodeTree};

use crate::disabled;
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

/// What an element hands the nodes inside it: whether it has a click
/// handler, whether it stops their click, and what decides their disabled
/// state. The tree keeps each element's as last derived, and derives its
/// whole subtree again when it changes (`tree.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ClickGate {
    /// It has a click handler (`data-rid`): what is inside it offers
    /// `Click`, which the shell carries to the nearest handler
    /// (`activate_focused_node`). `aria-disabled` takes nothing from it:
    /// Chrome offers its click-ancestor action through one, and a mouse
    /// click there reaches the handler (Chrome 159, #3762).
    handler: bool,
    /// It is natively disabled (`disabled::natively_disabled`): a disabled
    /// form control, or a `data-disabled` element. Nothing inside it is
    /// clicked through it, since a mouse click on what is inside a disabled
    /// `<button>` dispatches no click at all. (Chrome's tree offers
    /// click-ancestor there too, and carries it out as a scripted
    /// `click()`, which runs the disabled button's own handler; rinch does
    /// not offer what a click there would not do.) It reads its
    /// `<fieldset>` ancestors, whose own gate changing re-derives it.
    stops: bool,
    /// A `<fieldset>` or `<optgroup>` disabled by `disabled` or
    /// `data-disabled` (`disabled::disables_inside`): it stops nothing
    /// itself, but its controls are disabled, so a change re-derives them.
    /// Which legend is first can change with a fieldset's children, so the
    /// tree derives its whole subtree again when they change (#3715).
    disables_inside: bool,
    /// Its `aria-disabled`, which disables the focusable elements inside it
    /// (`disabled::is_disabled`).
    aria: Option<bool>,
}

impl ClickGate {
    /// Whether it is a disabled fieldset or optgroup.
    pub(crate) fn disables_inside(self) -> bool {
        self.disables_inside
    }
}

/// `node`'s [`ClickGate`].
pub(crate) fn click_gate(tree: &NodeTree, node: &Node) -> ClickGate {
    if !node.is_element() {
        return ClickGate::default();
    }
    ClickGate {
        handler: node.attributes().contains_key("data-rid"),
        stops: disabled::natively_disabled(tree, node),
        disables_inside: disabled::disables_inside(node),
        aria: disabled::aria_disabled(node),
    }
}

/// Whether the nearest ancestor of `node` that decides its click has a
/// click handler: the first one above it that is natively disabled
/// ([`ClickGate::stops`]: no) or has a handler (yes). Nothing above
/// either: no.
fn handler_above(tree: &NodeTree, node: &Node) -> Option<bool> {
    let mut cur = node.parent;
    while let Some(p) = cur {
        let n = tree.get(p)?;
        let gate = click_gate(tree, n);
        if gate.stops {
            return Some(false);
        }
        if gate.handler {
            return Some(true);
        }
        cur = n.parent;
    }
    None
}

/// Whether an ancestor of `node` has a click handler, with no natively
/// disabled element between: Chrome's "click ancestor" action, which it
/// offers on everything inside a clickable element, text included. A
/// disabled fieldset stops nothing itself; only the disabled controls in
/// it do ([`ClickGate::stops`]).
pub(crate) fn inherits_click(tree: &NodeTree, node: &Node) -> bool {
    handler_above(tree, node) == Some(true)
}

/// Whether an assistive technology's `Click` on `node` still goes ahead
/// when it arrives: the node is there and not disabled now
/// (`disabled::is_disabled`), and no natively disabled element stands
/// between it and the nearest click handler above it. The tree offered the
/// click by the same rules; a handler may have changed them since.
pub fn click_is_live(tree: &NodeTree, node: RawNodeId) -> bool {
    let Some(n) = tree.get(node) else {
        return false;
    };
    !disabled::is_disabled(tree, n) && handler_above(tree, n) != Some(false)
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
    // Click goes ahead whatever rinch's focus rules say (`click_is_live`);
    // the other actions the shell refuses on a node rinch's runtime holds
    // disabled (`rinch_dom::node_is_disabled_in_tree`), which takes in
    // every node inside a disabled fieldset, not only its controls. So such
    // a node offers none of them, though Chrome reads it as enabled.
    let refused = rinch_dom::node_is_disabled_in_tree(tree, node.id);
    let focusable = !refused && rinch_dom::effective_tabindex(node).is_some();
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
    if !refused && (typed && !ak.is_read_only() || range) {
        ak.add_action(Action::SetValue);
    }
}
