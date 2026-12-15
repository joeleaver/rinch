//! Schema-driven HTML serialization (copy-out) and parsing (paste-in).
//!
//! Both directions are driven by the schema's `parse_html_tags` (on `NodeSpec` and
//! `MarkSpec`) — one table, used both ways — unifying the old engine's three
//! divergent hardcoded tag maps (`wrap_mark`, `block_type_to_tag`,
//! `mark_type_to_tag`). A few genuinely attr-dependent cases (heading level,
//! ordered-list `start`, `<span style>` → `text_color`/`highlight`, a task list's
//! `<ul data-type="taskList">` and its items' `data-checked`) are handled
//! explicitly, mirroring ProseMirror's per-type `toDOM`/`parseDOM`.
//!
//! HTML is a **lossy clipboard interchange** — the durable, total format is
//! `super::doc_json`. The parse direction is a **whitelist** of what a
//! document can hold: an element the schema has no node or mark for gives
//! none, unknown attributes are dropped, `<script>`/`<iframe>`/`<object>`/`<embed>`
//! never materialize, and `javascript:`/`vbscript:` URLs are stripped. This
//! kills the audit's raw-DOM-paste hole.
//!
//! It is **total about text** (#1397): no markup is refused, the text of
//! every element it reads is in what [`slice_from_html`] returns, and
//! comments, `<style>`, `<script>` and `<head>` give none. (It reads no CSS,
//! so text a stylesheet hides is read.)
//! An element the reader has no node or mark for is read through, for its
//! content. Not read: what is not text content (an `<input>`'s value, a
//! `<select>`'s options, an image's `alt` when the image is refused), the
//! fallback content of embedded content (`<object>`, `<video>`, `<canvas>`),
//! and `<svg>` and `<math>`.
//!
//! The tree builder is `super::html_tree`, zero-dependency.
//!
//! The writer is in `write` (and `fallback`, an app's markup for a node it has
//! none for), the reader in `read`; `tags` and `safety` are what the reader
//! knows of tags, attributes, URLs and colours whatever the schema, and
//! `dropped` what an import drops from a table, for strict Markdown reading.

use super::html_integer::{
    HtmlDimension, parse_html_clamped_non_negative_integer, parse_html_dimension,
    parse_html_integer,
};
use super::html_line_end_space::needs_line_end_placeholder;
pub use super::html_lines::PasteEnd;
use super::html_lines::{LineEnd, drop_line_end_break};
pub use super::html_slice::{
    slice_from_html, slice_from_pasted_html, slice_from_pasted_html_ending,
};
use super::html_tree::{ParsedNode, is_table_part, step};
use crate::EditorError;
use crate::model::{AttrValue, Attrs, Fragment, Mark, MarkType, Node, NodeType, Slice};
use crate::pos::Pos;
use crate::schema::data_attrs::{node_app_data, without_data_attrs};
use crate::schema::{IMAGE_MAX_WIDTH, Schema, app_data_attrs, kept_data_attrs};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;

#[cfg(feature = "markdown")]
mod dropped;
mod fallback;
mod read;
mod safety;
mod tags;
#[cfg(test)]
mod tests;
mod write;

// Each item keeps the visibility it is declared with: the public API, the
// crate's and `serialize`'s names, and what the files of this module share.
#[cfg(feature = "markdown")]
pub(crate) use dropped::*;
pub use fallback::*;
pub(in crate::serialize) use read::*;
pub(crate) use safety::*;
pub(in crate::serialize) use tags::*;
pub use write::*;
