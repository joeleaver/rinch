//! Which focused elements match `:focus-visible` whatever moved the focus
//! (#3758).
//!
//! Blink's `SelectorChecker::MatchesFocusVisiblePseudoClass`
//! (`third_party/blink/renderer/core/css/selector_checker.cc`) matches a
//! focused element when `MayTriggerVirtualKeyboard()` holds, besides the
//! keyboard-modality and last-focus-type terms rinch keeps on
//! [`Node::is_focus_visible`](super::Node::is_focus_visible)
//! (`rinch::app::focus_modality`). So a text field clicked with the mouse
//! shows the ring in Chrome, where a clicked button does not.
//!
//! The term is evaluated live, as Blink evaluates the whole predicate on each
//! match: a focused text field whose `type` becomes `checkbox` stops
//! matching. It is folded into the element state Stylo sees
//! (`stylo_impl::element_state`), so the snapshots taken before a focus move
//! or a write of `type` see it change, and so does the one taken after a
//! resolve that changed the focused element's editability.
//!
//! Measured in Chrome 159 on Linux with trusted mouse input (a click on each
//! element, nothing else focused, no key pressed), and with a script
//! `focus()` after a click on a button for the elements a click does not
//! focus by itself:
//!
//! - `<input>` matches for `text`, `search`, `email`, `password`, `number`,
//!   `tel`, `url`, `date`, `time`, `datetime-local`, `month`, `week`, a
//!   missing type and an unknown one, `readonly` or not. It does not for
//!   `range`, `checkbox`, `radio`, `button`, `submit`, `reset`, `image`,
//!   `color` and `file`.
//! - `<textarea>` (`readonly` too) and `<select>` (`multiple` too) match.
//! - An editable element matches: a `contenteditable` root (`""`, `true`,
//!   `TRUE`, `plaintext-only`), and a focusable element inside one (a
//!   `tabindex` span, an `<img>`, a `<label>`, a `<progress>`, a link) or
//!   inside an element with an invalid value, which inherits. One inside a
//!   `contenteditable="false"` island does not, nor an element whose only
//!   `contenteditable` is invalid.
//! - Editability is the computed `-webkit-user-modify` (#3768), which
//!   `contenteditable` sets through the UA sheet: a `tabindex` element
//!   styled `read-write` or `read-write-plaintext-only` matches, and so does
//!   a focusable element inside one; a `contenteditable` styled `read-only`
//!   does not. A style change on the focused element, or an inherited one,
//!   moves the match without a focus move (`el.matches(':focus-visible')`).
//!   Chrome's rendered `:focus-visible` style lags one style update behind
//!   that answer there; rinch restyles at once (`sync_focused_editable`).
//! - The other form controls, `<button>`, `<fieldset>` and `<output>`, do not
//!   match inside a `contenteditable` either (Blink's
//!   `HTMLFormControlElement` answers for them, not their editability).
//!
//! A focus made with a `focusVisible` option (`NodeHandle::focus_with`,
//! #3767) overrides all of this until the element loses the focus:
//! `focus({ focusVisible: false })` leaves even a text field unringed.

use super::{NodeTree, RawNodeId};

/// The `<input>` types a focus never rings by itself: Blink's input types
/// whose `MayTriggerVirtualKeyboard` is `false`. `hidden` takes no focus.
/// Matched ASCII case-insensitively and untrimmed, as Blink reads `type`.
const NON_TEXT_INPUT_TYPES: &[&str] = &[
    "range", "checkbox", "radio", "button", "submit", "reset", "image", "color", "file", "hidden",
];

/// Whether a focus on `id` matches `:focus-visible` however it came:
/// Blink's `Element::MayTriggerVirtualKeyboard`. See the module docs for the
/// measured cases.
pub fn rings_on_any_focus(tree: &NodeTree, id: RawNodeId) -> bool {
    let Some(node) = tree.get(id) else {
        return false;
    };
    match node.tag() {
        Some("input") => node.attributes().get("type").is_none_or(|t| {
            !NON_TEXT_INPUT_TYPES
                .iter()
                .any(|n| n.eq_ignore_ascii_case(t))
        }),
        Some("textarea" | "select") => true,
        Some("button" | "fieldset" | "output") => false,
        Some(_) => is_editable(tree, id),
        None => false,
    }
}

/// Whether `id` is editable: Blink's `IsEditable`, which reads the used
/// `-webkit-user-modify` of the element's style (#3768). The UA sheet maps
/// `contenteditable` onto it (`""`, `true`: `read-write`; `plaintext-only`:
/// `read-write-plaintext-only`; `false`: `read-only`, all ASCII
/// case-insensitive), and the property is inherited, so an invalid value
/// takes the parent's. An author rule outranks the attribute both ways.
///
/// For the focused element this is the copy kept on the tree
/// (`Interaction::focused_editable`): Stylo asks for the element's state
/// while its own style is borrowed for the cascade.
fn is_editable(tree: &NodeTree, id: RawNodeId) -> bool {
    if tree.interaction.focused_node == Some(id) {
        return tree.interaction.focused_editable;
    }
    editable_by_style(tree, id)
}

/// Whether `id`'s computed `-webkit-user-modify` is not `read-only`, from its
/// nearest ancestor-or-self that has a style, as Blink reads it from the
/// nearest one with a layout object; `false` when none has.
pub(crate) fn editable_by_style(tree: &NodeTree, id: RawNodeId) -> bool {
    use style::computed_values::_webkit_user_modify::T as UserModify;
    let mut cur = Some(id);
    while let Some(nid) = cur {
        let Some(node) = tree.get(nid) else {
            return false;
        };
        let data = node.stylo_element_data.borrow();
        if let Some(style) = data.as_ref().and_then(|d| d.styles.primary.as_ref()) {
            return style.get_inherited_ui().clone__webkit_user_modify() != UserModify::ReadOnly;
        }
        cur = node.parent;
    }
    false
}

/// Whether `id` matches `:focus-visible`: the ring the runtime set
/// ([`Node::is_focus_visible`](super::Node::is_focus_visible): Tab, a key, a
/// script focus), or a focus on an element that
/// [rings on any focus](rings_on_any_focus). A focus made with a
/// `focusVisible` option ([`Interaction::focus_visible_forced`](super::Interaction::focus_visible_forced),
/// #3767) decides alone, as Blink's forced focus-visible state does.
pub fn matches_focus_visible(tree: &NodeTree, id: RawNodeId) -> bool {
    let forced = tree.interaction.focus_visible_forced;
    match forced.filter(|_| tree.interaction.focused_node == Some(id)) {
        Some(forced) => forced,
        None => rings_unforced(tree, id),
    }
}

/// [`matches_focus_visible`] without a `focusVisible` option's answer: what
/// the input modality and the element say. HTML's option changes only the
/// focus indicator, so what reads this to decide where keys go
/// (`RinchApp::has_focused_key_consumer`, `wants_keyboard`) is not moved by
/// it: a `<select>` focused with `focusVisible: false` still takes its
/// arrows, and a button focused with `true` after a click is still a
/// clicked button (#3767).
pub fn rings_unforced(tree: &NodeTree, id: RawNodeId) -> bool {
    tree.get(id)
        .is_some_and(|n| n.is_focus_visible || (n.is_focused && rings_on_any_focus(tree, id)))
}
