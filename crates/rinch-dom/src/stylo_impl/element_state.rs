//! The element state and `:lang()` facts Stylo matches and invalidates by.

use stylo_dom::ElementState;

use crate::node::{NodeTree, RawNodeId};

/// The attributes [`element_state`] reads, the value of any of which can
/// change an element's state bits. A write of one is snapshotted whether or
/// not a selector names it (`RinchDocument::snapshot_attribute_change`):
/// Stylo finds a `:checked` or `:placeholder-shown` that changed by comparing
/// the snapshot's state with the element's, so without a snapshot it would
/// find nothing. `type` is here because an `<input>`'s value is read
/// sanitized for it (`form_control::input_value`), which decides
/// `:placeholder-shown`, and because it decides whether a focused `<input>`
/// matches `:focus-visible` on any focus (`node::rings_on_any_focus`, #3758).
/// `contenteditable` is not: it decides that for other elements through the
/// `-webkit-user-modify` it maps to, which is read after the resolve that
/// computes it (`RinchDocument::sync_focused_editable`, #3768). `multiple` is not, though the
/// sanitizing reads it too: it splits an email field's value into addresses,
/// and the value is empty with it exactly when it is empty without. `element_state_tests.rs`
/// fails for an entry that moves no state bit, and for an attribute of its
/// list of form-control and global attributes that moves one while not
/// listed here (an attribute it does not know is not caught: add it there).
pub(crate) const STATE_ATTRIBUTES: &[&str] = &[
    "checked",
    "required",
    "readonly",
    "placeholder",
    "value",
    "type",
];

/// The element state Stylo sees for `node`: the interaction states rinch
/// tracks, plus `CHECKED` from the `checked` attribute — the same fact
/// `:checked` is matched from, so Stylo's state-dependency map can say which
/// selectors a checkbox toggle reaches. Shared by [`TElement::state`](style::dom::TElement::state) and the
/// invalidation snapshots, which must agree.
pub(crate) fn element_state(tree: &NodeTree, id: RawNodeId) -> ElementState {
    let node = &tree.nodes[id];
    let mut state = ElementState::empty();
    if node.is_hovered {
        state |= ElementState::HOVER;
    }
    if node.is_focused {
        state |= ElementState::FOCUS;
    }
    // The ring the runtime set, or a focus on a text field or editable
    // content, which Chrome rings however it came (#3758).
    if crate::node::matches_focus_visible(tree, id) {
        state |= ElementState::FOCUSRING;
    }
    if node.is_active {
        state |= ElementState::ACTIVE;
    }
    if node.attributes().contains_key("checked") {
        state |= ElementState::CHECKED;
    }
    // #681: fed from the same facts `match_non_ts_pseudo_class` reads, so
    // Stylo's invalidation maps see a state dependency on each and restyle
    // precisely (self/descendants/siblings) when `note_attribute_change`
    // snapshots an element whose `required`/`readonly`/`placeholder`/`value`
    // is about to change — the generic mechanism `:checked` above already
    // rides, not the manual "restyle self+subtree+later-siblings" forcing
    // `:disabled`/`:enabled`/`href` use (those need the forcing because a
    // `<fieldset disabled>` changes a *descendant's* answer without that
    // descendant's own attributes moving, which no per-element state bit can
    // express; none of these four has that problem).
    if crate::node::tag_supports_required(node.tag()) {
        if node.attributes().contains_key("required") {
            state |= ElementState::REQUIRED;
        } else {
            state |= ElementState::OPTIONAL_;
        }
    }
    if crate::node::tag_is_readonly_capable(node.tag()) {
        if node.attributes().contains_key("readonly") {
            state |= ElementState::READONLY;
        } else {
            state |= ElementState::READWRITE;
        }
        if crate::node::node_is_placeholder_shown(node) {
            state |= ElementState::PLACEHOLDER_SHOWN;
        }
    }
    // `:defined` (#681): constant — rinch has no custom-element registry, so
    // nothing is ever "undefined". Included for `state()` callers that read
    // it as a fact rather than matching through `match_non_ts_pseudo_class`.
    state |= ElementState::DEFINED;
    state
}

/// The effective `lang` for `:lang()` (#681): `node`'s own `lang` attribute,
/// or the nearest ancestor's. An explicit `lang=""` means "no language" per
/// HTML and stops the walk there (`None`), rather than falling through to an
/// ancestor that happens to have one.
pub(crate) fn resolve_lang(tree: &NodeTree, id: RawNodeId) -> Option<String> {
    let mut cur = Some(id);
    while let Some(nid) = cur {
        let node = tree.get(nid)?;
        if let Some(lang) = node.attributes().get("lang") {
            return if lang.is_empty() {
                None
            } else {
                Some(lang.to_owned())
            };
        }
        cur = node.parent;
    }
    None
}

/// Selectors 4 §16.5's basic filtering (RFC 4647 §3.3.1): `want` matches
/// `resolved` exactly (ASCII case-insensitive), or as a prefix followed by
/// `-` — so `en` matches `en-US` but not `english`.
pub(crate) fn lang_tag_matches(resolved: &str, want: &str) -> bool {
    if resolved.eq_ignore_ascii_case(want) {
        return true;
    }
    resolved.len() > want.len()
        && resolved.as_bytes()[want.len()] == b'-'
        && resolved[..want.len()].eq_ignore_ascii_case(want)
}

#[cfg(test)]
#[path = "element_state_tests.rs"]
mod tests;
