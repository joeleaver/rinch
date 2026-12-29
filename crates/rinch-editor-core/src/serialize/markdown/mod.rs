//! Markdown I/O via `pulldown-cmark` — feature `markdown`.
//!
//! Salvaged from the old `rinch-editor` `document/fragment.rs`, but rebound to the
//! real [`Node`] model and producing **properly nested** structure (a markdown
//! bullet list becomes one `bullet_list` node containing `list_item`s, each with a
//! `paragraph` — not the old flat "one block per item").
//!
//! The dialect is CommonMark plus GFM strikethrough and pipe tables, with a small,
//! exact set of inline HTML for the marks Markdown has no syntax for:
//!
//! | mark | written and read as |
//! | --- | --- |
//! | `underline` | `<u>…</u>` |
//! | `highlight` | `<mark>…</mark>`, or `<mark style="background-color:C">…</mark>` |
//! | `text_color` | `<span style="color:C">…</span>` |
//! | `subscript` | `<sub>…</sub>` |
//! | `superscript` | `<sup>…</sup>` |
//!
//! `C` is a colour the HTML paste path accepts (`#rgb`, `#rrggbb`, `rgb()`, a
//! named colour, …); a mark whose colour is not one is written without it
//! (`highlight`) or not at all (`text_color`), so no attribute value reaches the
//! output unchecked. A mark of an app's own that is shown as a `<span>`
//! ([`MarkSpan`](crate::schema::MarkSpan)) is written as that `<span>`; reading does
//! not make it again.
//!
//! Bold, italic and strike are `**`, `*` and `~~`, except where CommonMark would
//! not read the delimiter as one (it does not flank: `x**[a](u)**s`,
//! `*~~a~~*b`, `**a.**b`); there the writer uses `<strong>`, `<em>` and `<s>`
//! for that run. The reader takes those tags, and `<b>`, `<i>` and `<del>`, as
//! the same marks. Whitespace at the edge of a bold, italic or strike run is
//! written outside it, so the text round-trips and that whitespace leaves the
//! mark.
//!
//! A hard break is `\` and a newline, except where that does not read back —
//! at the end of a textblock and anywhere in a heading — where it is `<br>`;
//! the reader takes `<br>` and `<br/>` anywhere.
//!
//! A table with a header row, no merged cells and one inline
//! paragraph per cell is a GFM pipe table (column alignment is the cells'
//! `text_align`); any other table is an HTML `<table>` block (`colspan`/`rowspan`,
//! block content in cells), and both read back.
//!
//! A `task_list` is GFM's `- [ ] …` / `- [x] …` (`[X]` is read too); an item
//! that starts with a block other than a paragraph has the marker alone on its
//! line and the block on the next. In a table written as HTML it is
//! `<ul data-type="taskList">` > `<li data-type="taskItem" data-checked="…">`.
//! A bullet or task list right after another is written with the other bullet
//! (`*` / `-`), so CommonMark does not join them. A marker on an item of an
//! ordered list, or of a list where some items have none, has no place in the
//! model.
//!
//! An ordered list's numbers stay within the nine digits CommonMark reads as a
//! marker: a `start` outside `0..=999_999_999` is clamped into it, and an item
//! numbered past it repeats `999999999`.
//!
//! Lists, quotes and tables nest at most `html_tree::MAX_DEPTH` (192) deep,
//! the HTML reader's limit, because everything that walks a document recurses
//! once or more per level (#3467). A container opened deeper is flattened into
//! the innermost one kept: its blocks are that container's, so no text is lost
//! and each block is still its own line; what is lost is the nesting. An HTML
//! table block that would reach past the limit where it stands is flattened
//! into its textblocks the same way.
//!
//! [`doc_from_markdown`] is lenient: what it cannot represent (other raw HTML,
//! unsafe URLs, nesting past the limit) it drops. [`doc_from_markdown_strict`] parses the same way but
//! fails with a [`MarkdownError`] naming the first construct it would drop and its
//! line. The durable, total format is still [`super::doc_json`].

//! The reader is in `read/`, the writer in `write/`; the writer's output
//! stream, which writes each line once at its full depth, in `write/out`.

mod read;
#[cfg(test)]
mod tests;
mod write;

pub use write::doc_to_markdown;

use crate::EditorError;
use crate::model::Node;
use crate::schema::Schema;
use read::parse;
use std::fmt;

// ─── errors ──────────────────────────────────────────────────────────────────

/// A Markdown construct [`doc_from_markdown`] would drop or degrade, and which
/// [`doc_from_markdown_strict`] refuses.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Construct {
    /// Inline HTML other than the mark tags in the module docs.
    InlineHtml,
    /// A block of raw HTML other than a `<table>`, or a `<table>` holding
    /// something a table cell cannot: another tag, stray text, or an attribute
    /// the document does not keep (`style` other than a safe colour or
    /// `text-align`, `colspan` above 1000, `class`, an event handler, …).
    HtmlBlock,
    /// A mark tag (`<u>`, `<span style>`, …) opened and not closed in its block,
    /// or closed without being opened.
    UnmatchedTag,
    /// A footnote reference or definition.
    Footnote,
    /// A task-list item marker (`- [ ]`, `- [x]`) the document cannot keep:
    /// on an item of an ordered list, or of a list where some items have none.
    TaskList,
    /// A link whose URL is not allowed (`javascript:`, `data:`, …), in Markdown
    /// or in an HTML table.
    UnsafeLink,
    /// An image whose URL is not allowed, in Markdown or in an HTML table.
    UnsafeImage,
    /// Markdown syntax for a mark the schema does not have.
    UnsupportedMark,
    /// Lists, quotes or tables nested deeper than the reader keeps (192
    /// levels), whose nesting past that is flattened.
    Nesting,
    /// Anything else the parser produced that has no place in the document,
    /// such as a link with nothing in it (`[](https://x)`), whose mark has no
    /// text to stay on, or a link over code (`[a `c`](https://x)`), whose
    /// code the link mark cannot be on.
    Other,
}

impl Construct {
    /// A short human name ("task list", "inline HTML").
    pub fn name(self) -> &'static str {
        match self {
            Construct::InlineHtml => "inline HTML",
            Construct::HtmlBlock => "HTML block",
            Construct::UnmatchedTag => "unmatched HTML tag",
            Construct::Footnote => "footnote",
            Construct::TaskList => "task list",
            Construct::UnsafeLink => "unsafe link",
            Construct::UnsafeImage => "unsafe image",
            Construct::UnsupportedMark => "unsupported formatting",
            Construct::Nesting => "nesting too deep",
            Construct::Other => "unsupported Markdown",
        }
    }
}

impl fmt::Display for Construct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Why [`doc_from_markdown_strict`] refused its input.
#[derive(Debug)]
pub enum MarkdownError {
    /// The input holds a construct the document would drop or degrade.
    Unsupported {
        /// What it is.
        construct: Construct,
        /// Its 1-based line in the input.
        line: usize,
        /// The source text of the construct (at most 80 characters).
        source: String,
    },
    /// The document could not be built (schema validation).
    Invalid(EditorError),
}

impl fmt::Display for MarkdownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MarkdownError::Unsupported {
                construct,
                line,
                source,
            } => write!(f, "line {line}: {construct} is not supported: {source}"),
            MarkdownError::Invalid(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for MarkdownError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            MarkdownError::Invalid(e) => Some(e),
            MarkdownError::Unsupported { .. } => None,
        }
    }
}

impl From<EditorError> for MarkdownError {
    fn from(e: EditorError) -> Self {
        MarkdownError::Invalid(e)
    }
}

// ─── markdown → doc ──────────────────────────────────────────────────────────

/// Parse a markdown string into a `doc` node, validated against `schema`.
///
/// Lenient: raw HTML other than the mark tags and tables, unsafe link and image
/// URLs, and anything else without a place in the document are dropped. Use
/// [`doc_from_markdown_strict`] to be told instead.
pub fn doc_from_markdown(schema: &Schema, md: &str) -> Result<Node, EditorError> {
    match parse(schema, md, false) {
        Ok(doc) => Ok(doc),
        Err(MarkdownError::Invalid(e)) => Err(e),
        // Lenient mode never refuses.
        Err(e @ MarkdownError::Unsupported { .. }) => {
            Err(EditorError::SchemaValidation(e.to_string()))
        }
    }
}

/// Parse a markdown string into a `doc` node, failing on the first construct
/// [`doc_from_markdown`] would drop or degrade (raw HTML other than the mark tags
/// and tables, footnotes, a task-list marker in an ordered or mixed list, unsafe
/// URLs, unmatched mark tags), with its 1-based line. What it accepts it parses exactly as [`doc_from_markdown`] does.
pub fn doc_from_markdown_strict(schema: &Schema, md: &str) -> Result<Node, MarkdownError> {
    parse(schema, md, true)
}

/// Concatenate all descendant text.
fn collect_text(node: &Node, out: &mut String) {
    if let Some(t) = node.text() {
        out.push_str(t);
    } else {
        for child in node.content().children() {
            collect_text(child, out);
        }
    }
}
