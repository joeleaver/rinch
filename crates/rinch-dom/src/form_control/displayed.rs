//! What a text control shows for its value: the one rule paint
//! (`paint::field_value`) and the 1x readers of the field's geometry (the
//! scroll, the caret reveal, the extent, [`super::scroll`]) all read (#3817).
//! They used to be two copies, and they already disagreed on the
//! placeholder.

use std::borrow::Cow;

use crate::node::Node;

/// A control's value as it is shown: the value with an IME composition
/// spliced in at the caret, password bullets, or the placeholder, and the
/// caret, the selection anchor and the composition in it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Displayed<'a> {
    /// The text drawn.
    pub(crate) text: Cow<'a, str>,
    /// Whether [`Self::text`] is the placeholder (an empty value, no
    /// composition).
    pub(crate) is_placeholder: bool,
    /// The caret's byte in [`Self::text`] (in the value, for a placeholder).
    pub(crate) cursor: usize,
    /// The selection anchor's byte, as [`Self::cursor`].
    pub(crate) anchor: usize,
    /// The composition's byte range in [`Self::text`].
    pub(crate) preedit: Option<(usize, usize)>,
    /// Whether an IME composition is shown.
    pub(crate) composing: bool,
}

impl Displayed<'_> {
    /// What the 1x geometry is measured on: the text and its caret, or
    /// `None` for an empty field or one showing its placeholder, which
    /// never scrolls and whose caret stands where its alignment puts an
    /// empty line (`field_empty_caret_x`).
    pub(crate) fn measured(&self) -> Option<(&str, usize)> {
        (!self.is_placeholder && !self.text.is_empty()).then_some((&*self.text, self.cursor))
    }
}

/// Byte `at` of `value` (a `data-cursor-pos` or `data-selection-start`),
/// held to the value and moved back onto a char boundary.
fn byte_in(value: &str, at: usize) -> usize {
    let mut at = at.min(value.len());
    while !value.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// What text control `node` shows for `value` (`control_value`).
///
/// A composition (`data-preedit`, written by the runtime while the IME
/// composes; never in the `value`) is spliced in at the caret of a focused,
/// non-password field, its run underlined and the caret at its end; it
/// wins over the placeholder. Else an empty value shows its placeholder,
/// and a password field one bullet per character, the caret and anchor
/// moved onto them.
pub(crate) fn displayed<'a>(node: &'a Node, value: &'a str) -> Displayed<'a> {
    let attr = |k: &str| node.attributes().get(k);
    let focused = attr("data-focused") == Some("true");
    let raw_cursor = attr("data-cursor-pos")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let cursor = byte_in(value, raw_cursor);
    let anchor = attr("data-selection-start")
        .and_then(|s| s.parse::<usize>().ok())
        .map_or(cursor, |a| byte_in(value, a));
    let is_password = attr("type") == Some("password");
    let placeholder = attr("placeholder").unwrap_or("");
    let preedit = attr("data-preedit").unwrap_or("");
    let composing = focused && !preedit.is_empty() && !is_password;
    if composing {
        let end = cursor + preedit.len();
        return Displayed {
            text: format!("{}{}{}", &value[..cursor], preedit, &value[cursor..]).into(),
            is_placeholder: false,
            cursor: end,
            anchor: end,
            preedit: Some((cursor, end)),
            composing,
        };
    }
    if value.is_empty() && !placeholder.is_empty() {
        return Displayed {
            text: placeholder.into(),
            is_placeholder: true,
            cursor,
            anchor,
            preedit: None,
            composing,
        };
    }
    if is_password && !value.is_empty() {
        const BULLET: &str = "\u{2022}";
        let bullets = |b: usize| value[..b].chars().count() * BULLET.len();
        return Displayed {
            text: BULLET.repeat(value.chars().count()).into(),
            is_placeholder: false,
            cursor: bullets(cursor),
            anchor: bullets(anchor),
            preedit: None,
            composing,
        };
    }
    Displayed {
        text: value.into(),
        is_placeholder: false,
        cursor,
        anchor,
        preedit: None,
        composing,
    }
}

#[cfg(test)]
#[path = "displayed_tests.rs"]
mod tests;
