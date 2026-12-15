//! What the reader knows of a tag or an attribute, whatever schema it reads
//! into.

use super::*;

/// The attrs a `tag` element says of a textblock of type `nt`: a heading's
/// level, and the alignment of a heading or a paragraph (the two types whose
/// schema declares `text_align`).
pub(in crate::serialize::html) fn element_attrs(
    nt: &NodeType,
    tag: &str,
    attributes: &[(String, String)],
) -> Attrs {
    match nt.name() {
        "heading" => align_attrs(attributes).with("level", AttrValue::Int(heading_level(tag))),
        "paragraph" => align_attrs(attributes),
        _ => Attrs::new(),
    }
}

/// HTML elements that are a line, or more, of their own, whatever the schema
/// makes of them: where one starts or ends, a line ends.
pub(in crate::serialize) fn is_block_level(tag: &str) -> bool {
    is_table_part(tag)
        || matches!(
            tag,
            "address"
                | "article"
                | "aside"
                | "blockquote"
                | "center"
                | "dd"
                | "details"
                | "dialog"
                | "dir"
                | "div"
                | "dl"
                | "dt"
                | "fieldset"
                | "figcaption"
                | "figure"
                | "footer"
                | "form"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "header"
                | "hgroup"
                | "hr"
                | "legend"
                | "li"
                | "listing"
                | "main"
                | "menu"
                | "nav"
                | "ol"
                | "p"
                | "pre"
                | "search"
                | "section"
                | "summary"
                | "table"
                | "ul"
                | "xmp"
        )
}

/// A `<div>` (or other container) whose own style says `white-space: pre`:
/// preformatted text.
pub(in crate::serialize::html) fn is_preformatted(
    tag: &str,
    attributes: &[(String, String)],
) -> bool {
    tag == "div"
        && attr(attributes, "style")
            .and_then(|style| parse_style(style, "white-space"))
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("pre"))
}

/// An `<li>` whose `data-type` is `taskItem`.
pub(in crate::serialize::html) fn is_task_item(attributes: &[(String, String)]) -> bool {
    attr(attributes, TASK_TYPE).is_some_and(|v| v.trim() == TASK_ITEM)
}

/// Elements dropped with everything in them: what a browser shows no text
/// for (scripts, styles, embedded content and its fallback, the options of
/// a `<select>`), and what the reader will not read (`<svg>` and `<math>`,
/// which on a clipboard are icons and the hidden copy of a rendered
/// formula). The tree builder never hands over the first few
/// ([`crate::serialize::html_tree`]); they are listed for a tree from anywhere else.
pub(in crate::serialize) fn is_dropped(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "style"
            | "meta"
            | "link"
            | "head"
            | "title"
            | "template"
            | "iframe"
            | "noscript"
            | "noembed"
            | "noframes"
            | "base"
            | "object"
            | "embed"
            | "applet"
            | "audio"
            | "video"
            | "canvas"
            | "input"
            | "select"
            | "datalist"
            | "svg"
            | "math"
            | "frame"
            | "frameset"
    )
}

/// The heading level encoded in an `h1`..`h6` tag (defaults to 1).
fn heading_level(tag: &str) -> i64 {
    tag.strip_prefix('h')
        .and_then(|d| d.parse::<i64>().ok())
        .filter(|l| (1..=6).contains(l))
        .unwrap_or(1)
}

/// The `text_align` attrs implied by an element's inline `style="text-align:…"`,
/// or empty attrs when there is no recognized alignment.
///
/// The inverse of [`align_style_attr`]: it lets a textblock survive an HTML
/// round-trip (copy/paste, `load_html` of previously exported markup) with its
/// alignment intact. Whitelisted to the same four values, so a hostile `style`
/// cannot smuggle an arbitrary value into the attribute; an explicit `left` is
/// kept as `left`, distinct from unset (#2210).
fn align_attrs(attributes: &[(String, String)]) -> Attrs {
    let align = attr(attributes, "style")
        .and_then(|s| parse_style(s, "text-align"))
        .map(|a| a.trim().to_ascii_lowercase())
        .filter(|a| matches!(a.as_str(), "left" | "center" | "right" | "justify"));
    match align {
        Some(a) => Attrs::from_iter([("text_align", AttrValue::Str(a.into()))]),
        None => Attrs::new(),
    }
}

/// A `<ul>` whose `data-type` is `taskList`.
pub(in crate::serialize::html) fn is_task_list(attributes: &[(String, String)]) -> bool {
    attr(attributes, TASK_TYPE).is_some_and(|v| v.trim() == TASK_LIST)
}

/// Find an attribute value (case-insensitive name) in a parsed attribute list.
pub(in crate::serialize::html) fn attr<'b>(
    attributes: &'b [(String, String)],
    name: &str,
) -> Option<&'b str> {
    attributes
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Extract a single CSS property value from an inline `style` attribute.
///
/// Quote- and bracket-aware (issue #705): a `;` or `:` inside `url(...)` or a
/// quoted string is part of the value, not a declaration boundary — see
/// [`crate::serialize::style_scan`].
pub(in crate::serialize::html) fn parse_style(style: &str, property: &str) -> Option<String> {
    for (name, value) in crate::serialize::style_scan::style_declarations(style) {
        if name.eq_ignore_ascii_case(property) && !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}
