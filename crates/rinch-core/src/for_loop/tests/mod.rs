//! Tests of `for_each_dom` and its typed wrappers.

use super::*;
use crate::reactive::Scope;
use crate::reconcile::{ListOp, diff_keyed};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
struct TestItem {
    id: String,
    name: String,
}

/// The `data-name` of every mounted row, in sibling order.
///
/// Reads an attribute rather than the text because
/// `MockDomDocument::text_content` ignores an element's own `text` field and
/// concatenates its descendants, so `set_text` on a `<div>` reads back as
/// `""`. The `for` marker is a comment node (`node_type() == Some(8)`) and is
/// filtered out.
fn mounted_row_names(parent: &NodeHandle) -> Vec<String> {
    parent
        .children()
        .into_iter()
        .filter(|child| child.node_type() != Some(8))
        .map(|child| child.get_attribute("data-name").unwrap_or_default())
        .collect()
}

/// The node id of every mounted row, in sibling order.
fn mounted_row_ids(parent: &NodeHandle) -> Vec<u64> {
    parent
        .children()
        .into_iter()
        .filter(|child| child.node_type() != Some(8))
        .map(|child| child.node_id().0)
        .collect()
}

mod basics;
mod cleanup;
mod duplicates_explicit;
mod duplicates_unkeyed;
mod moves;
