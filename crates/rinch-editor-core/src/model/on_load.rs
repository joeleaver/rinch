//! What a stored document loses on its way into an editor (#3973).
//!
//! An older document can hold inline content its schema forbids: a bold word or
//! a `hard_break` in a code block, which commands used to leave there, or a mark
//! an app has since stopped allowing in a block. The replace engine refuses to
//! rebuild a node with such content (`transform/replace.rs`, `close`; ProseMirror
//! does too), so nothing could be typed beside it, and an undo could not put it
//! back. It is therefore cleared where a document becomes a model.

use super::{Fragment, Node};
use crate::schema::Schema;

/// `doc` without the marks its nodes' parents do not allow, and with each
/// `hard_break` in a [`code`](crate::NodeSpec::code) block that takes none as the
/// line break `"\n"`: what `Transform::clear_incompatible` does on a retype and
/// the collaboration read does with a shared document (#1227), so a loaded
/// document and a joined one read alike.
///
/// No text is lost and no position moves (a hard break and `"\n"` are both one
/// position). Any other content the schema forbids, such as an image in a code
/// block, stays: taking it out would lose it. A document with nothing to clear is
/// returned as it is ([`Node::same_ref`]).
pub(crate) fn clear_forbidden(schema: &Schema, doc: &Node) -> Node {
    cleared(schema, doc).unwrap_or_else(|| doc.clone())
}

/// `parent` with its content cleared, or `None` when nothing in it needed it.
fn cleared(schema: &Schema, parent: &Node) -> Option<Node> {
    let children = parent.content().children();
    let mut out: Option<Vec<Node>> = None;
    for (i, child) in children.iter().enumerate() {
        if let Some(new) = cleared_child(schema, parent, child) {
            out.get_or_insert_with(|| children[..i].to_vec()).push(new);
        } else if let Some(out) = out.as_mut() {
            out.push(child.clone());
        }
    }
    // Runs that differed only in a cleared mark are one text node.
    out.map(|children| parent.copy_with_content(Fragment::from_array(children)))
}

fn cleared_child(schema: &Schema, parent: &Node, child: &Node) -> Option<Node> {
    let typ = parent.node_type();
    let content = typ.content_match();
    let line_break = (typ.spec().code
        && child.type_name() == "hard_break"
        && !content.accepts("hard_break")
        && content.accepts("text"))
    .then(|| schema.text("\n").ok())
    .flatten();
    let marks = &typ.spec().marks;
    let forbidden = child.marks().iter().any(|m| !marks.allows(m.type_name()));
    let new = line_break.or_else(|| cleared(schema, child));
    if new.is_none() && !forbidden {
        return None;
    }
    let allowed = child
        .marks()
        .iter()
        .filter(|m| marks.allows(m.type_name()))
        .cloned()
        .collect();
    Some(new.as_ref().unwrap_or(child).with_marks(allowed))
}
