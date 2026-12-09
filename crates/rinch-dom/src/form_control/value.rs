//! The text a control holds: its value (sanitized for an `<input>`'s type,
//! a `<textarea>`'s default value from its children), its caret affinity,
//! and the UTF-16 offsets scripts see.

use super::*;
/// The text a field holds: its `value` attribute, else a `<textarea>`'s
/// **child text content** (HTML: the concatenation of its direct `Text`
/// children — its default value), else `None`. Any element with a `value`
/// attribute answers it, so the desktop shell reads every field through this,
/// custom `data-oninput` controls included.
///
/// rinch keeps a control's live value in its `value` attribute, and for a
/// `<textarea>` the attribute's **presence is the dirty value flag**: the
/// shell writes it at the user's first edit, an app writes it with
/// `value_fn`, and focusing or blurring the field writes nothing (#1186). So
/// an attribute that is present wins even when it is empty — once a field has
/// been edited or written, its children no longer show — and while it is
/// absent the field follows its children, as a browser's `.value` does.
/// Removing the attribute is a write of `""` and leaves the field dirty
/// ([`Node::value_dirty`], #1222): it answers `""`, not its children. An
/// `<input>` has no default value in its children, so it answers only its
/// attribute, **sanitized** for its type ([`input_value`], #1554). `None` for
/// any other element.
pub fn control_value(
    nodes: &crate::node_slab::NodeSlab,
    node_id: RawNodeId,
) -> Option<std::borrow::Cow<'_, str>> {
    let node = nodes.get(node_id)?;
    if node.tag() == Some("input") {
        return input_value(node);
    }
    if let Some(v) = node.attributes().get("value") {
        return Some(std::borrow::Cow::Borrowed(v));
    }
    if node.tag() != Some("textarea") {
        return None;
    }
    if node.value_dirty {
        // Its `value` was removed: an empty dirty field (#1222).
        return Some(std::borrow::Cow::Borrowed(""));
    }
    Some(textarea_child_text(nodes, node))
}

/// An `<input>`'s value: its `value` attribute run through HTML's **value
/// sanitization algorithm** for its type, as a browser's `.value` is (#1554).
/// The attribute keeps what was written; this is what the field paints,
/// edits, adopts and reports. Measured in Chrome 155:
///
/// - the Text state (no `type`, `text`, an unknown type), `search`, `tel`
///   and `password` **strip** every `\r` and `\n` (`"p\nq\r\nr"` is `"pqr"`)
///   and keep all other whitespace;
/// - `url` and `email` strip them and then trim leading and trailing ASCII
///   whitespace (tab, LF, FF, CR, space — not U+00A0); an `email` with
///   `multiple` trims each comma-separated address and joins them with `,`.
///
/// `type` is matched ASCII case-insensitively and untrimmed, as a browser
/// matches it (`" email"` is an unknown type). The other types' rules —
/// `number`, the date/time family and `color` turn an invalid value into
/// `""` or a default, `range` clamps — are not applied: those values are
/// answered as written. `hidden`, `checkbox`, `radio`, `file` and the
/// buttons have none. Not the rule for text the **user** inserts, which
/// folds an inner line break into a space (`rinch_editable::single_line_insert`,
/// #824).
pub fn input_value(node: &Node) -> Option<std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;
    let raw = node.attributes().get("value")?;
    let ty = node
        .attributes()
        .get("type")
        .map(|t| t.to_ascii_lowercase());
    let trims = match ty.as_deref() {
        Some("url" | "email") => true,
        None | Some("text" | "search" | "tel" | "password") => false,
        Some(
            "hidden" | "checkbox" | "radio" | "file" | "submit" | "image" | "reset" | "button"
            | "number" | "range" | "color" | "date" | "month" | "week" | "time" | "datetime-local",
        ) => return Some(Cow::Borrowed(raw)),
        // An unknown type is the Text state.
        Some(_) => false,
    };
    let is_ascii_ws = |c: char| matches!(c, '\t' | '\n' | '\u{c}' | '\r' | ' ');
    let stripped: Cow<'_, str> = if raw.contains(['\r', '\n']) {
        Cow::Owned(raw.chars().filter(|c| !matches!(c, '\r' | '\n')).collect())
    } else {
        Cow::Borrowed(raw)
    };
    if !trims {
        return Some(stripped);
    }
    if ty.as_deref() == Some("email") && node.attributes().contains_key("multiple") {
        let joined = stripped
            .split(',')
            .map(|a| a.trim_matches(is_ascii_ws))
            .collect::<Vec<_>>()
            .join(",");
        return Some(if joined == stripped {
            stripped
        } else {
            Cow::Owned(joined)
        });
    }
    Some(match stripped {
        Cow::Borrowed(s) => Cow::Borrowed(s.trim_matches(is_ascii_ws)),
        Cow::Owned(s) => Cow::Owned(s.trim_matches(is_ascii_ws).to_owned()),
    })
}

/// The attribute the desktop runtime writes beside `data-cursor-pos` when the
/// focused field's caret is **upstream** (#941): at a soft-wrap point, drawn
/// at the end of the upper line rather than the start of the lower one —
/// where ArrowUp/ArrowDown onto a line's end and End put it, as a browser
/// does. Absent means downstream. Every caret change the runtime syncs
/// rewrites it, so it holds only for the caret that move left.
pub const CARET_AFFINITY_ATTR: &str = "data-cursor-affinity";

/// The affinity of a focused field's caret, read from
/// [`CARET_AFFINITY_ATTR`]: paint draws the caret with it and the runtime
/// measures the next vertical move or Home/End from it.
pub fn caret_affinity(node: &Node) -> rinch_core::dom::CaretAffinity {
    match node.attributes().get(CARET_AFFINITY_ATTR) {
        Some("upstream") => rinch_core::dom::CaretAffinity::Upstream,
        _ => rinch_core::dom::CaretAffinity::Downstream,
    }
}

/// Whether `node` is a `<textarea>` whose value is still its default value —
/// no `value` attribute and never had one removed, so its dirty value flag is
/// clear (#1186, #1222).
pub fn is_pristine_textarea(node: &Node) -> bool {
    node.tag() == Some("textarea") && !node.value_dirty && !node.attributes().contains_key("value")
}

/// A `<textarea>`'s child text content: its direct `Text` children,
/// concatenated.
pub(super) fn textarea_child_text<'a>(
    nodes: &'a crate::node_slab::NodeSlab,
    node: &Node,
) -> std::borrow::Cow<'a, str> {
    use std::borrow::Cow;
    let mut texts = node
        .children
        .iter()
        .filter_map(|&c| nodes.get_live(c))
        .filter_map(|c| c.text_content());
    let Some(first) = texts.next() else {
        return Cow::Borrowed("");
    };
    match texts.next() {
        None => Cow::Borrowed(first),
        Some(second) => {
            let mut all = String::from(first);
            all.push_str(second);
            texts.for_each(|t| all.push_str(t));
            Cow::Owned(all)
        }
    }
}

/// Whether `node` has a text selection a script can read — an `<input>` of a
/// type whose `selectionStart` is not `null` in a browser (the Text state,
/// `search`, `url`, `tel`, `password`) or a `<textarea>` (issue #1678).
/// Chrome answers `null` for `email` and `number`, though both take text.
pub fn has_text_selection(node: &Node) -> bool {
    match node.tag() {
        Some("textarea") => true,
        Some("input") => {
            let ty = node
                .attributes()
                .get("type")
                .map(|t| t.to_ascii_lowercase());
            !matches!(
                ty.as_deref(),
                Some(
                    "email"
                        | "number"
                        | "hidden"
                        | "checkbox"
                        | "radio"
                        | "file"
                        | "submit"
                        | "image"
                        | "reset"
                        | "button"
                        | "range"
                        | "color"
                        | "date"
                        | "month"
                        | "week"
                        | "time"
                        | "datetime-local"
                )
            )
        }
        _ => false,
    }
}

/// The UTF-16 offset of byte `byte` of `text`, `byte` clamped to the text and
/// moved back to a character boundary.
pub fn utf16_of_byte(text: &str, byte: usize) -> usize {
    let mut b = byte.min(text.len());
    while !text.is_char_boundary(b) {
        b -= 1;
    }
    text[..b].encode_utf16().count()
}

/// The byte offset of UTF-16 offset `units` of `text`, clamped to the text;
/// an offset inside a surrogate pair is the start of its character.
pub fn byte_of_utf16(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (i, c) in text.char_indices() {
        let next = seen + c.len_utf16();
        if next > units {
            return i;
        }
        seen = next;
    }
    text.len()
}
