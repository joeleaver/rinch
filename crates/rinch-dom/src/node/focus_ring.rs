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
//! or a write of `type` or `contenteditable` see it change.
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
//! - The other form controls, `<button>`, `<fieldset>` and `<output>`, do not
//!   match inside a `contenteditable` either (Blink's
//!   `HTMLFormControlElement` answers for them, not their editability).
//!
//! A focus made with a `focusVisible` option (`NodeHandle::focus_with`,
//! #3767) overrides all of this until the element loses the focus:
//! `focus({ focusVisible: false })` leaves even a text field unringed.
//!
//! Not modelled: CSS `-webkit-user-modify: read-write`, which makes an
//! element editable in Chrome (rinch has no such property).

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

/// Whether `id` is editable content: its nearest ancestor-or-self with a
/// valid `contenteditable` value (`""`, `true` or `plaintext-only`, ASCII
/// case-insensitive) makes it editable, `false` makes it not, and an invalid
/// value is skipped, as the HTML spec's inherit state.
fn is_editable(tree: &NodeTree, id: RawNodeId) -> bool {
    let mut cur = Some(id);
    while let Some(nid) = cur {
        let Some(node) = tree.get(nid) else {
            return false;
        };
        if let Some(value) = node.attributes().get("contenteditable") {
            if value.is_empty()
                || value.eq_ignore_ascii_case("true")
                || value.eq_ignore_ascii_case("plaintext-only")
            {
                return true;
            }
            if value.eq_ignore_ascii_case("false") {
                return false;
            }
        }
        cur = node.parent;
    }
    false
}

/// Whether `id` matches `:focus-visible`: the ring the runtime set
/// ([`Node::is_focus_visible`](super::Node::is_focus_visible): Tab, a key, a
/// script focus), or a focus on an element that
/// [rings on any focus](rings_on_any_focus). A focus made with a
/// `focusVisible` option ([`Node::focus_visible_forced`](super::Node::focus_visible_forced),
/// #3767) decides alone, as Blink's forced focus-visible state does.
pub fn matches_focus_visible(tree: &NodeTree, id: RawNodeId) -> bool {
    tree.get(id).is_some_and(|n| match n.focus_visible_forced {
        Some(forced) => n.is_focused && forced,
        None => n.is_focus_visible || (n.is_focused && rings_on_any_focus(tree, id)),
    })
}
