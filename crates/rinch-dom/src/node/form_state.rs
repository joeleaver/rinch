//! Form-control state: whether a node is disabled, required, optional,
//! read-only, read-write or showing its placeholder.
//!
//! ## The `disabled` rule
//!
//! Two consumers that must not drift: the desktop focus machinery in `rinch`
//! (Tab order, the mousedown claim, the edit gate — issue #315) and CSS
//! `:disabled`/`:enabled` matching in `stylo_impl` (issue #429). It lives here,
//! below both, because a second hand-rolled copy is exactly how a control comes
//! to refuse input while still *styling* itself as enabled.
//!
//! Two *spellings*, though, with one rule each (issue #612): HTML `disabled` by
//! presence, like a browser; rinch's `data-disabled` with rinch's `"false"`
//! escape. Both entry points below are private — everything outside asks
//! `node_is_disabled`, which is their union.

use super::{Node, NodeTree, RawNodeId};

/// Whether a node carries a **disabled** marker, in either spelling.
///
/// `data-disabled` is what rinch's own widgets write (`select_widget.rs`, for a
/// disabled `<option>`); the plain HTML `disabled` is what the component library
/// writes — `Button`, `ActionIcon`, `CloseButton`, `TextInput`, `Textarea`,
/// `NumberInput`, `PasswordInput`, `Checkbox`, `Radio`, `Switch`, `NavLink`,
/// `Pagination`, `Tabs`, `Accordion`, `DropdownMenu`, `Select`, `Fieldset`.
///
/// **The two spellings are read by two different rules**, each spelled once
/// below, because they answer to two different authorities:
///
/// - HTML `disabled` is read by **presence alone**, the way a browser reads it.
/// - `data-disabled` is rinch's own, and keeps rinch's `"false"` escape.
///
/// They used to share the escape, which made `disabled="false"` *enable* a
/// control on desktop and disable it in a browser — the same markup, opposite
/// behaviour, and the whole of issue #612.
pub fn node_is_disabled(node: &Node) -> bool {
    html_disabled_attribute_is_set(node) || data_disabled_attribute_is_on(node)
}

/// HTML's `disabled`, read by **presence alone**.
///
/// HTML gives a boolean attribute no falsey spelling: a present `disabled`
/// disables whatever string it holds, so `disabled="false"` is disabled.
/// Measured in Chrome 150 rather than recalled — `<button disabled="false">`
/// answers `.disabled === true` and matches `:disabled`
/// (`crates/rinch-web/tests/it/document/boolean_attributes.rs::html_reads_a_present_boolean_attribute_as_true_whatever_its_value`).
/// `rinch-web` inherits that for free by handing the attribute to the browser,
/// so reading it any other way here is a pure desktop/web divergence (#612).
///
/// There is therefore nothing to "opt out" with: removing the attribute is how
/// markup says *enabled*, which is what [`NodeHandle::write_attribute`] does for
/// a falsey reactive binding (#551).
///
/// [`NodeHandle::write_attribute`]: rinch_core::dom::NodeHandle::write_attribute
fn html_disabled_attribute_is_set(node: &Node) -> bool {
    node.attributes().contains_key("disabled")
}

/// rinch's own `data-disabled`, which **keeps** the `"false"` escape.
///
/// Not an HTML attribute, so the browser rule above has no jurisdiction: this is
/// rinch's convention, documented as "present unless the value is `false`" since
/// it was written. `data-disabled` has no web reader at all — the browser does not
/// know the attribute — so the escape's two-backend half is carried by its
/// siblings `data-nofocus` and `data-trap-focus`, whose web selectors are
/// `[data-nofocus]:not([data-nofocus="false" i])` and
/// `[data-trap-focus]:not([data-trap-focus="false" i])`.
///
/// The rule itself is [`rinch_core::dom::data_attr_is_on`], shared with
/// `RinchApp::node_is_nofocus` so the two spell one rule. Shared, not enforced:
/// each reader still picks its own helper, and `"0"` is the only value that can
/// tell which one it picked — pinned at both readers by
/// `computed_style_tests::the_data_escape_excuses_only_false_at_the_reader` and
/// `nofocus_tests::only_false_opts_out_not_zero`, because with every fixture
/// sampling `""` / `"false"` / `"true"` a reader could revert to
/// [`rinch_core::dom::attr_is_truthy`] with the whole suite green.
fn data_disabled_attribute_is_on(node: &Node) -> bool {
    node.attributes()
        .get("data-disabled")
        .is_some_and(rinch_core::dom::data_attr_is_on)
}

/// [`node_is_disabled`] for the node itself, **or** an enclosing
/// `<fieldset disabled>`.
///
/// `<fieldset>` is the one element whose `disabled` reaches past itself: HTML
/// disables every descendant control, which is the whole reason the element
/// exists. The exception HTML also carves — controls inside the fieldset's
/// **first `<legend>`** stay enabled, so a form can put its own "enable this
/// section" checkbox there — is honoured too.
///
/// Everything else disables only itself (a disabled `<button>` does not
/// disable a `<span>` inside it).
pub fn node_is_disabled_in_tree(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let mut cur = Some(node_id);
    let mut child = None;
    while let Some(nid) = cur {
        let Some(node) = tree.get(nid) else {
            return false;
        };
        let is_fieldset = node.tag() == Some("fieldset");
        // Skip the fieldset's own check when we arrived through its first
        // <legend>: that subtree is exempt.
        let exempt =
            is_fieldset && child.is_some_and(|c| first_legend_child(tree, node) == Some(c));
        if !exempt && (nid == node_id || is_fieldset) && node_is_disabled(node) {
            return true;
        }
        child = Some(nid);
        cur = node.parent;
    }
    false
}

/// The id of `parent`'s first `<legend>` child, if it has one.
///
/// Public because the Tab collector needs the same exemption while walking
/// top-down with an inherited-disable flag on its stack, rather than by asking
/// [`node_is_disabled_in_tree`] per node.
pub fn first_legend_child(tree: &NodeTree, parent: &Node) -> Option<RawNodeId> {
    parent
        .children
        .iter()
        .copied()
        .find(|&c| tree.get_live(c).and_then(|n| n.tag()) == Some("legend"))
}

/// Whether a tag names an element HTML lets be disabled — the set `:disabled`
/// and `:enabled` are defined over.
///
/// CSS is deliberately narrower here than the focus machinery, which applies
/// [`node_is_disabled`] to *any* node because rinch lets any `tabindex` node
/// opt out of the Tab order. `:disabled` is specified over form controls only,
/// so a `<div data-disabled>` must not match it — matching would style on
/// desktop what `rinch-web` leaves unstyled in a real browser.
pub fn tag_is_disableable(tag: Option<&str>) -> bool {
    matches!(
        tag,
        Some("button" | "input" | "select" | "textarea" | "option" | "optgroup" | "fieldset")
    )
}

/// Tags HTML lets be `required` — the set `:required`/`:optional` are
/// defined over (HTML Standard §4.10.5.3's "candidate for constraint
/// validation" minus the kinds rinch doesn't special-case per `type=`).
/// Narrower than [`tag_is_disableable`]: a `<button>`/`<option>`/`<optgroup>`/
/// `<fieldset>` has no `required` attribute at all.
pub fn tag_supports_required(tag: Option<&str>) -> bool {
    matches!(tag, Some("input" | "select" | "textarea"))
}

/// Tags `:read-only`/`:read-write`/`:placeholder-shown` apply to in this
/// implementation (#681): `input`, `textarea`. `select` has neither
/// `readonly` nor `placeholder` of its own.
///
/// **Narrower than the full CSS definition**, deliberately, same spirit as
/// [`tag_is_disableable`]'s own narrowing: Selectors 4 also matches
/// `:read-only` on every element that cannot be edited at all (a `<div>`,
/// which is never "mutable"), and factors a `<fieldset disabled>` ancestor
/// into whether an `<input>` inside it is "mutable". Neither is implemented
/// here — only the element's own `readonly` attribute decides — so do not
/// read `tag_is_readonly_capable` as the full predicate.
pub fn tag_is_readonly_capable(tag: Option<&str>) -> bool {
    matches!(tag, Some("input" | "textarea"))
}

/// `:required` (#681): a `required` attribute on a tag that supports one.
pub fn node_is_required(node: &Node) -> bool {
    tag_supports_required(node.tag()) && node.attributes().contains_key("required")
}

/// `:optional` (#681): the inverse of [`node_is_required`] — a tag that
/// supports `required` but doesn't carry it. `false` for a tag the
/// attribute doesn't apply to at all, matching `:required`'s own gate (a
/// `<div>` is neither required nor optional).
pub fn node_is_optional(node: &Node) -> bool {
    tag_supports_required(node.tag()) && !node.attributes().contains_key("required")
}

/// `:read-only` (#681): a `readonly` attribute on a tag that supports one.
/// See [`tag_is_readonly_capable`] for the scope this deliberately leaves out.
pub fn node_is_read_only(node: &Node) -> bool {
    tag_is_readonly_capable(node.tag()) && node.attributes().contains_key("readonly")
}

/// `:read-write` (#681): the inverse of [`node_is_read_only`], gated the
/// same way.
pub fn node_is_read_write(node: &Node) -> bool {
    tag_is_readonly_capable(node.tag()) && !node.attributes().contains_key("readonly")
}

/// `:placeholder-shown` (#681): a `placeholder` attribute present and the
/// field's current value empty — "current" meaning the `value` attribute,
/// which the desktop runtime mirrors every edit into before dispatching
/// `oninput` (see `value_fn`/`live_value` in CLAUDE.md), so this also tracks
/// a live edit, not only the initial markup.
///
/// An `<input>`'s value is read sanitized for its type
/// ([`crate::form_control::input_value`], #1554), so a `value` of only line
/// breaks shows the placeholder, as in Chrome 155.
pub fn node_is_placeholder_shown(node: &Node) -> bool {
    if !tag_is_readonly_capable(node.tag()) || !node.attributes().contains_key("placeholder") {
        return false;
    }
    let value = if node.tag() == Some("input") {
        crate::form_control::input_value(node)
    } else {
        node.attributes().get("value").map(Into::into)
    };
    value.is_none_or(|v| v.is_empty())
}

/// A node's `tabindex` as an integer, if it carries a parseable one.
///
/// The single spelling of "does this node opt into focus", shared by the
/// Tab collector, the mousedown claim, the programmatic-focus path, the
/// arbiter's liveness probe and the accessibility tree's `Focus` action
/// (`rinch-a11y`) — they must agree, and four hand-rolled copies
/// of `get("tabindex").and_then(parse)` could not be relied on to.
///
/// Read by HTML's rules for parsing integers (#1138), as a browser reads
/// it: `" 3"`, `"2.5"` and `"3abc"` are 3, 2 and 3, and a value past `i32`
/// is not a `tabindex` at all. `i32::from_str` rejected the first three.
pub fn node_tabindex(node: &Node) -> Option<i32> {
    node.attributes()
        .get("tabindex")
        .and_then(rinch_core::dom::parse_html_integer)
}

/// The `tabindex` a node **behaves as** — explicit, or implied by its tag
/// (issue #252).
///
/// An explicit parseable `tabindex` always wins. That is the browser rule,
/// and it is what keeps the `tabindex="-1"` opt-outs on `NumberInput`'s and
/// `PasswordInput`'s stepper buttons working unchanged now that a
/// `<button>` is focusable by tag.
///
/// Otherwise the **implicitly focusable** tags answer `0`: `<button>`,
/// `<select>`, `<textarea>`, `<input>`, and `<a>` **with a non-empty
/// `href`** (a bare `<a>` is not a link and is not focusable, in a browser
/// either). Before this, the desktop Tab order was text fields and `Tree`
/// nodes and *nothing else* — `Button`, `ActionIcon`, `CloseButton`, `Tab`,
/// `AccordionControl`, `Pagination`, `DropdownMenuItem`, `NavLink`, every
/// Modal/Drawer/Alert/Notification closer and the `BorderlessWindow`
/// controls were all unreachable by keyboard, while the same components are
/// ordinary Tab stops on `rinch-web`.
///
/// `<summary>` is deliberately **not** in the set: rinch has no `<details>`
/// disclosure behaviour, so a focusable `<summary>` would be a Tab stop
/// that does nothing.
pub fn effective_tabindex(node: &Node) -> Option<i32> {
    if let Some(explicit) = node_tabindex(node) {
        return Some(explicit);
    }
    tag_is_focusable(node).then_some(0)
}

/// Whether this node's **tag** makes it focusable without a `tabindex`.
pub fn tag_is_focusable(node: &Node) -> bool {
    match node.tag() {
        Some("button" | "select" | "textarea" | "input") => true,
        // A link is focusable because it navigates; one with no href does
        // not, and a browser does not focus it either.
        Some("a") => node
            .attributes()
            .get("href")
            .is_some_and(|h| !h.trim().is_empty()),
        _ => false,
    }
}
