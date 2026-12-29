//! The HTML writer and reader, tested from inside the module.

mod app_marks;
mod app_marks_nested;
mod integers;
mod read;
mod tables;
mod write;

use super::*;

pub(super) fn s() -> Schema {
    Schema::starter_kit()
}

/// Serialize HTML, parse it back to a slice, wrap in a doc, re-serialize.
pub(super) fn reserialize_via_slice(schema: &Schema, html: &str) -> String {
    let slice = slice_from_html(schema, html).unwrap();
    let doc = Node::new_branch(
        schema.node_type("doc").unwrap().clone(),
        Attrs::new(),
        slice.content.clone(),
    );
    node_to_html(&doc)
}
