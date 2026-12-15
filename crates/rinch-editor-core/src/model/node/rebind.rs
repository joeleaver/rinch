//! [`Node::rebind`]: re-home a subtree onto another `Schema`'s types.
//!
//! The walk recurses once per level of the document, which the HTML reader
//! lets be [`MAX_DEPTH`](crate::serialize) deep, so its recursive function
//! keeps a small frame (#3439): an unoptimized build gives every local and
//! temporary its own stack slot for the whole call, so `rebind_node` holds
//! only what is live across the call into the level below, its error is boxed
//! (one pointer in each `Result`), and the rest of a level's work is in
//! `rebind_head` and `rebind_finish`, which return before or start after
//! that call. It was 1.9 KB a level on x86-64 with debug info, so loading a
//! document of nested lists at the limit into an editor took 720 KB of stack
//! here alone.

use crate::EditorError;
use crate::model::{Fragment, Mark, Node, NodeType};
use crate::schema::Schema;

/// [`Node::rebind`].
pub(super) fn rebind(schema: &Schema, node: &Node) -> Result<Node, EditorError> {
    rebind_node(schema, node).map_err(|e| *e)
}

/// What [`rebind_head`] found of a node before its children.
enum Head {
    /// The rebound node: a text node, which has no children.
    Done(Node),
    /// A branch's type and marks on `schema`, and whether both are its own.
    Branch {
        nt: NodeType,
        marks: Vec<Mark>,
        same: bool,
    },
}

/// The recursive worker for [`Node::rebind`].
fn rebind_node(schema: &Schema, node: &Node) -> Result<Node, Box<EditorError>> {
    let (nt, marks, same) = match rebind_head(schema, node)? {
        Head::Done(rebound) => return Ok(rebound),
        Head::Branch { nt, marks, same } => (nt, marks, same),
    };
    let mut children = Vec::with_capacity(node.child_count());
    let mut children_changed = false;
    for child in node.content().children() {
        let rebound = rebind_node(schema, child)?;
        children_changed |= !rebound.same_ref(child);
        children.push(rebound);
    }
    if same && !children_changed {
        return Ok(node.clone());
    }
    rebind_finish(node, nt, marks, children)
}

/// `node`'s type and marks on `schema`; for a text node, the rebound node.
fn rebind_head(schema: &Schema, node: &Node) -> Result<Head, Box<EditorError>> {
    let nt = schema
        .node_type(node.type_name())
        .ok_or_else(|| {
            EditorError::SchemaValidation(format!("unknown node type '{}'", node.type_name()))
        })?
        .clone();
    let marks = rebind_marks(schema, node.marks())?;
    let same = nt == *node.node_type() && marks.as_slice() == node.marks();
    let Some(text) = node.text() else {
        return Ok(Head::Branch { nt, marks, same });
    };
    Ok(Head::Done(if same {
        node.clone()
    } else {
        Node::new_text(nt, text.into(), marks)
    }))
}

/// A branch rebuilt on `nt` around its rebound `children`.
fn rebind_finish(
    node: &Node,
    nt: NodeType,
    marks: Vec<Mark>,
    children: Vec<Node>,
) -> Result<Node, Box<EditorError>> {
    let attrs = nt.compute_attrs(node.attrs())?;
    let built = Node::new_branch(nt, attrs, Fragment::from_children(children));
    Ok(if marks.is_empty() {
        built
    } else {
        built.with_marks(marks)
    })
}

/// Re-home a mark list onto `schema`, matching each mark type by name. See
/// [`Node::rebind`].
fn rebind_marks(schema: &Schema, marks: &[Mark]) -> Result<Vec<Mark>, EditorError> {
    marks.iter().map(|m| rebind_mark(schema, m)).collect()
}

fn rebind_mark(schema: &Schema, mark: &Mark) -> Result<Mark, EditorError> {
    let mt = schema
        .mark_type(mark.type_name())
        .ok_or_else(|| {
            EditorError::SchemaValidation(format!("unknown mark type '{}'", mark.type_name()))
        })?
        .clone();
    if mt == mark.typ {
        return Ok(mark.clone());
    }
    let attrs = mt.compute_attrs(&mark.attrs)?;
    Ok(Mark::new(mt, attrs))
}
