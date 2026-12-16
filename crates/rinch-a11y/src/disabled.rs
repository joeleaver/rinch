//! Whether a node is disabled, as Chrome's accessibility tree says it
//! (measured in Chrome 159 through the CDP `Accessibility` domain, #3762).
//!
//! - A form control (`<button>`, `<input>`, `<select>`, `<textarea>`) is
//!   disabled by its own `disabled`, or by a `<fieldset disabled>` around it
//!   unless it is inside that fieldset's first `<legend>` child: HTML's rule,
//!   which `rinch_dom::node_is_disabled_in_tree` spells. An `<option>` is
//!   disabled by its own `disabled`, its `<optgroup>`'s, or a disabled
//!   `<select>` it is in.
//! - A `<fieldset>` or `<optgroup>` is not itself disabled by `disabled`: it
//!   disables what is inside it.
//! - rinch's own `data-disabled` disables the element it is on, whatever it
//!   is (a menu row, say), as rinch's focus machinery reads it; on a
//!   fieldset it disables the fieldset's controls, as `disabled` does.
//! - `aria-disabled="true"` disables the element it is on, and every
//!   focusable element inside it, up to an `aria-disabled="false"` between
//!   (the nearest of the two decides). Chrome reads the value with white
//!   space trimmed and in any case. It never enables a natively disabled
//!   control.
//!
//! HTML's `disabled` on an element that is not a form control (`<div
//! disabled>`) disables nothing in Chrome, but rinch's focus machinery
//! takes it as disabling the element (`rinch_dom::node_is_disabled`), so it
//! is read here as rinch's runtime reads it.

use rinch_dom::{Node, NodeTree};

/// `aria-disabled` as Chrome reads it: `Some(true)` or `Some(false)` for
/// those words (white space trimmed, any case), `None` for anything else.
pub(crate) fn aria_disabled(node: &Node) -> Option<bool> {
    let v = node.attributes().get("aria-disabled")?.trim();
    if v.eq_ignore_ascii_case("true") {
        Some(true)
    } else if v.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// Whether `node` is disabled with no ARIA in it: a disabled form control,
/// or an element carrying rinch's `data-disabled` (or `disabled` off a form
/// control). A disabled `<fieldset>` or `<optgroup>` is not, itself.
pub(crate) fn natively_disabled(tree: &NodeTree, node: &Node) -> bool {
    match node.tag() {
        None => false,
        Some("button" | "input" | "select" | "textarea") => {
            rinch_dom::node_is_disabled_in_tree(tree, node.id)
        }
        Some("option") => {
            rinch_dom::node_is_disabled(node) || option_container_disabled(tree, node)
        }
        Some("fieldset" | "optgroup") => false,
        Some(_) => rinch_dom::node_is_disabled(node),
    }
}

/// Whether an `<option>`'s parent `<optgroup>` is disabled, or the
/// `<select>` it is in.
fn option_container_disabled(tree: &NodeTree, node: &Node) -> bool {
    let mut cur = node.parent;
    let mut first = true;
    while let Some(p) = cur {
        let Some(n) = tree.get(p) else { return false };
        match n.tag() {
            Some("optgroup") if first && rinch_dom::node_is_disabled(n) => return true,
            Some("select") => return natively_disabled(tree, n),
            _ => {}
        }
        first = false;
        cur = n.parent;
    }
    false
}

/// Whether `node` is announced disabled (see the module docs).
pub(crate) fn is_disabled(tree: &NodeTree, node: &Node) -> bool {
    if !node.is_element() {
        return false;
    }
    if natively_disabled(tree, node) {
        return true;
    }
    if let Some(own) = aria_disabled(node) {
        return own;
    }
    if rinch_dom::effective_tabindex(node).is_none() {
        return false;
    }
    let mut cur = node.parent;
    while let Some(p) = cur {
        let Some(n) = tree.get(p) else { return false };
        if let Some(v) = aria_disabled(n) {
            return v;
        }
        cur = n.parent;
    }
    false
}

/// Whether `node` disables what is inside it beyond itself: a `<fieldset>`
/// or `<optgroup>` carrying `disabled` (or `data-disabled`).
pub(crate) fn disables_inside(node: &Node) -> bool {
    matches!(node.tag(), Some("fieldset" | "optgroup")) && rinch_dom::node_is_disabled(node)
}
