//! [`Schema::node_from_doc`]'s build: a [`DocNode`] into a model [`Node`].
//!
//! The build is a loop over an explicit stack, not a recursion, and it refuses
//! a node nested more than [`MAX_DEPTH`] containers deep (#3475). A `DocNode`
//! comes from storage or the network, so its depth is whatever its writer
//! made it: a recursive build overflowed the stack on its own, and a deep
//! document that loaded overflowed the first thing that walked it after (the
//! writers, `Node::rebind`, the view).
//!
//! A container is a node that is neither a textblock nor a leaf, as in the
//! readers' limit; the root is not counted, so a document's top-level blocks
//! are at depth 0 and a paragraph in 192 quotes loads, in 193 does not. The
//! load checks no node's content against the schema, so the count must also
//! bound shapes no valid document has. Below the root a node is free only if
//! it is
//!
//! - a leaf with no children, or
//! - a textblock with no textblock above it, the root included (a textblock
//!   root makes every textblock inside it pay).
//!
//! Every other node pays a level: a container, a leaf that holds children, and
//! anything at all inside a textblock but a text node or a childless leaf. A
//! free node either has no children or is the first textblock on its path, so
//! a loaded node is never more than [`MAX_DEPTH`] counted levels plus three
//! (the root, that textblock and a childless node in it) deep, whatever the
//! shape: what the walkers after the load are known to handle. A valid
//! document holds only text and childless leaves in a textblock, so it counts
//! as the readers do.

use super::{DocMark, DocNode, JsonAttr};
use crate::EditorError;
use crate::model::{AttrValue, Attrs, Fragment, Mark, Node, NodeType};
use crate::schema::Schema;
use crate::serialize::MAX_DEPTH;
use std::collections::BTreeMap;

/// A branch node whose children are being built.
struct Open<'a> {
    doc: &'a DocNode,
    nt: NodeType,
    attrs: Attrs,
    children: Vec<Node>,
    /// Where it is: how deep its children start.
    at: Place,
}

/// How deep a node's children are.
#[derive(Clone, Copy)]
struct Place {
    /// The levels counted down to the node, itself included (the root is 0).
    depth: usize,
    /// Whether the node is a textblock or inside one, where only a text node
    /// and a childless leaf are free.
    in_textblock: bool,
}

/// What [`start`] made of a `DocNode`.
enum Started<'a> {
    /// A text node, which has no children.
    Done(Node),
    /// A branch, whose children come next.
    Open(Open<'a>),
}

/// Build `doc` (the root, at depth 0) and everything inside it.
pub(super) fn node_from_doc_node(schema: &Schema, doc: &DocNode) -> Result<Node, EditorError> {
    let mut stack = match start(schema, doc, None)? {
        Started::Done(node) => return Ok(node),
        Started::Open(open) => vec![open],
    };
    loop {
        let top = stack
            .last_mut()
            .expect("the root is open until it is returned");
        if let Some(child) = top.doc.content.get(top.children.len()) {
            let at = top.at;
            match start(schema, child, Some(at))? {
                Started::Done(node) => top.children.push(node),
                Started::Open(open) => stack.push(open),
            }
            continue;
        }
        let done = stack.pop().expect("checked above");
        let node = Node::new_branch(done.nt, done.attrs, Fragment::from_children(done.children));
        let marks = marks_from_doc(schema, &done.doc.marks)?;
        let node = if marks.is_empty() {
            node
        } else {
            node.with_marks(marks)
        };
        match stack.last_mut() {
            Some(parent) => parent.children.push(node),
            None => return Ok(node),
        }
    }
}

/// Validate `doc` and build it if it is text. `parent` is where its parent
/// is, or `None` for the root, which is not counted. A branch's marks are
/// built after its children, as the recursive build did, so an input with
/// more than one error reports the same one.
fn start<'a>(
    schema: &Schema,
    doc: &'a DocNode,
    parent: Option<Place>,
) -> Result<Started<'a>, EditorError> {
    let nt = schema
        .node_type(&doc.node_type)
        .ok_or_else(|| {
            EditorError::SchemaValidation(format!("unknown node type '{}'", doc.node_type))
        })?
        .clone();
    if let Some(text) = &doc.text {
        return text_node(schema, doc, nt, text).map(Started::Done);
    }
    let depth = match parent {
        None => 0,
        Some(parent) => {
            let free = (nt.is_leaf() && doc.content.is_empty())
                || (nt.is_textblock() && !parent.in_textblock);
            parent.depth + usize::from(!free)
        }
    };
    if depth > MAX_DEPTH {
        return Err(EditorError::SchemaValidation(format!(
            "node '{}' is nested more than {MAX_DEPTH} containers deep",
            doc.node_type
        )));
    }
    let attrs = nt.compute_attrs(&wire_to_attrs(&doc.attrs))?;
    let in_textblock = nt.is_textblock() || parent.is_some_and(|p| p.in_textblock);
    Ok(Started::Open(Open {
        doc,
        nt,
        attrs,
        children: Vec::with_capacity(doc.content.len()),
        at: Place {
            depth,
            in_textblock,
        },
    }))
}

/// Build a text node, which carries text and marks and nothing else.
fn text_node(
    schema: &Schema,
    doc: &DocNode,
    nt: NodeType,
    text: &str,
) -> Result<Node, EditorError> {
    if !nt.is_text() {
        return Err(EditorError::SchemaValidation(format!(
            "node '{}' carries text but is not a text node type",
            doc.node_type
        )));
    }
    // A text node may not also carry content or attrs — reject rather than
    // silently discard them (totality; the #59 contract for the durable path).
    if !doc.content.is_empty() {
        return Err(EditorError::SchemaValidation(format!(
            "text node '{}' must not carry content",
            doc.node_type
        )));
    }
    if !doc.attrs.is_empty() {
        return Err(EditorError::SchemaValidation(format!(
            "text node '{}' must not carry attributes",
            doc.node_type
        )));
    }
    let marks = marks_from_doc(schema, &doc.marks)?;
    Ok(Node::new_text(nt, text.into(), marks))
}

fn marks_from_doc(schema: &Schema, marks: &[DocMark]) -> Result<Vec<Mark>, EditorError> {
    marks
        .iter()
        .map(|m| mark_from_doc_mark(schema, m))
        .collect()
}

fn mark_from_doc_mark(schema: &Schema, doc: &DocMark) -> Result<Mark, EditorError> {
    let mt = schema
        .mark_type(&doc.mark_type)
        .ok_or_else(|| {
            EditorError::SchemaValidation(format!("unknown mark type '{}'", doc.mark_type))
        })?
        .clone();
    let attrs = mt.compute_attrs(&wire_to_attrs(&doc.attrs))?;
    Ok(Mark::new(mt, attrs))
}

fn wire_to_attrs(wire: &BTreeMap<String, JsonAttr>) -> Attrs {
    wire.iter()
        .map(|(k, v)| (k.clone(), AttrValue::from(v)))
        .collect()
}
