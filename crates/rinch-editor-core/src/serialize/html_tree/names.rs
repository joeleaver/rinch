//! What the tree builder knows of an element name: the special, scoping and
//! void elements, and which tags close a `<p>`.

/// Every name [`is_special`] or [`is_foreign`] accepts: the only elements
/// that an implied end tag closes, that stop one, or that an end tag does
/// not reach across. What the index is asked about.
pub(in crate::serialize::html_tree) const SCOPE_NAMES: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "header",
    "hgroup",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "search",
    "section",
    "summary",
    "ul",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "pre",
    "listing",
    "form",
    "table",
    "hr",
    "li",
    "dd",
    "dt",
    "xmp",
    "tr",
    "td",
    "th",
    "tbody",
    "thead",
    "tfoot",
    "caption",
    "colgroup",
    "col",
    "applet",
    "area",
    "br",
    "button",
    "embed",
    "frame",
    "frameset",
    "img",
    "input",
    "keygen",
    "marquee",
    "object",
    "param",
    "select",
    "source",
    "textarea",
    "track",
    "wbr",
    "svg",
    "math",
    "foreignobject",
    "desc",
    "annotation-xml",
];

/// Elements a `<head>` holds; anything else ends it.
pub(in crate::serialize::html_tree) fn is_head_content(tag: &str) -> bool {
    matches!(
        tag,
        "head"
            | "meta"
            | "link"
            | "style"
            | "script"
            | "title"
            | "base"
            | "basefont"
            | "bgsound"
            | "noscript"
            | "template"
    )
}

/// Past [`MAX_DEPTH`](super::MAX_DEPTH): an element kept as an element, beside the blocks
/// inside it, because it is a line of its own.
pub(in crate::serialize::html_tree) fn is_flat_block(tag: &str) -> bool {
    closes_p(tag) || crate::serialize::html::is_block_level(tag)
}

/// The HTML start tags that end an open `<svg>` or `<math>` (the HTML
/// parser's list for foreign content).
pub(in crate::serialize::html_tree) fn ends_foreign_content(tag: &str) -> bool {
    matches!(
        tag,
        "b" | "big"
            | "blockquote"
            | "br"
            | "center"
            | "code"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "em"
            | "embed"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "hr"
            | "i"
            | "img"
            | "li"
            | "listing"
            | "menu"
            | "nobr"
            | "ol"
            | "p"
            | "pre"
            | "ruby"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "strike"
            | "sub"
            | "sup"
            | "table"
            | "tt"
            | "u"
            | "ul"
            | "var"
    )
}

/// `<svg>`, `<math>` and the elements inside them that hold HTML: an HTML
/// start tag inside one implies no end tag outside it.
pub(in crate::serialize::html_tree) fn is_foreign(tag: &str) -> bool {
    matches!(
        tag,
        "svg" | "math" | "foreignobject" | "desc" | "annotation-xml"
    )
}

pub(in crate::serialize::html_tree) fn is_heading(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// The parts of a table: elements with a place only inside one.
pub(in crate::serialize) fn is_table_part(tag: &str) -> bool {
    matches!(
        tag,
        "tr" | "td" | "th" | "tbody" | "thead" | "tfoot" | "caption" | "colgroup" | "col"
    )
}

/// Start tags that end an open `<p>`.
pub(in crate::serialize::html_tree) fn closes_p(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "center"
            | "details"
            | "dialog"
            | "dir"
            | "div"
            | "dl"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "header"
            | "hgroup"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "search"
            | "section"
            | "summary"
            | "ul"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "pre"
            | "listing"
            | "form"
            | "table"
            | "hr"
            | "li"
            | "dd"
            | "dt"
            | "xmp"
    )
}

/// HTML's "special" elements: the ones an inline element's end tag does not
/// reach across.
pub(in crate::serialize::html_tree) fn is_special(tag: &str) -> bool {
    closes_p(tag)
        || is_table_part(tag)
        || matches!(
            tag,
            "applet"
                | "area"
                | "br"
                | "button"
                | "embed"
                | "frame"
                | "frameset"
                | "img"
                | "input"
                | "keygen"
                | "marquee"
                | "object"
                | "param"
                | "select"
                | "source"
                | "textarea"
                | "track"
                | "wbr"
        )
}

pub(in crate::serialize) fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "br" | "hr"
            | "img"
            | "input"
            | "wbr"
            | "area"
            | "col"
            | "embed"
            | "source"
            | "track"
            | "param"
            | "keygen"
            | "frame"
    )
}
