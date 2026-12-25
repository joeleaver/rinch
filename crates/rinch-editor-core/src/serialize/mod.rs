//! Total, attr-aware serialization of the document model.
//!
//! Everything here is **schema-derived** and **total**: a node or mark either
//! round-trips faithfully, or the boundary returns an error — content is never
//! silently dropped or rendered to a garbage tag. This structurally closes #59
//! and its whole class (the old serializer dropped marks, had no hr/image, and
//! modelled `hard_break` as a string).
//!
//! - `doc_json` (feature `serde`): the durable `DocNode` save/load wire shape.
//! - [`html`]: schema-driven HTML serialize (copy) / parse (paste), whitelist-driven.
//! - `markdown` (feature `markdown`): markdown I/O via pulldown-cmark.
//! - [`text`]: plain-text clipboard interchange (the lossy `text/plain` fall-back).

#[cfg(feature = "serde")]
pub mod doc_json;
pub mod html;
mod html_entities;
mod html_integer;
mod html_line_end_space;
mod html_lines;
mod html_slice;
mod html_sources;
mod html_tree;
mod html_white_space;
#[cfg(feature = "markdown")]
pub mod markdown;
mod style_scan;
pub mod text;

#[cfg(feature = "serde")]
pub use doc_json::{DocMark, DocNode, JsonAttr};
pub use html::{
    CLIPBOARD_MARK, HtmlFallbackGuard, PasteEnd, clipboard_slice, mark_dom_tag, mark_span_attrs,
    node_dom_tag, node_to_html, set_html_fallback, slice_from_html, slice_from_pasted_html,
    slice_from_pasted_html_ending, slice_to_html,
};
#[doc(hidden)]
pub use html_tree::{html_reader_max_depth, html_reader_steps};

/// How many containers deep a document nests at most: the lists, list items,
/// quotes, tables, rows and cells (any node that is not a textblock or a leaf)
/// on the way from the document down to a textblock. Everything that walks a
/// document recurses once or more per level (the writers, `Node::rebind`, the
/// view's build and diff, a step's `replace_outer`), and at this depth they
/// all fit in a 1 MiB stack, a browser's wasm stack and a Windows main thread.
///
/// The HTML and Markdown readers keep this many and flatten what is nested
/// deeper; `Schema::node_from_doc` (with the `serde` feature) refuses a
/// deeper `DocNode`, and the collaboration projection a deeper shared
/// document (#3475). Edits keep to it as well (#3484): `Transform::step`
/// refuses a step that would nest what it changes deeper, and
/// `Transaction::replace_selection` flattens a paste to fit.
pub const MAX_DEPTH: usize = html_tree::MAX_DEPTH;
#[cfg(feature = "markdown")]
pub use markdown::{
    Construct, MarkdownError, doc_from_markdown, doc_from_markdown_strict, doc_to_markdown,
};
pub use text::{slice_from_text, slice_to_text};
