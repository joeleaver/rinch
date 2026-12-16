//! Unit tests of the view over the mock host document. The harness and
//! the model and host helpers shared by every test file are here.

use super::*;

mod basics;
mod blocks;
mod decorations;
mod flat_bytes;
mod image_attrs;
mod marks;
mod scroll;
mod trailing_break;

use rinch_core::dom::NodeId;
use rinch_core::dom::mock::MockDomDocument;
use rinch_editor_core::model::Fragment;
use rinch_editor_core::plugins::PlaceholderPlugin;
use rinch_editor_core::{EditorState, Schema, Selection, default_plugins};
use std::cell::RefCell;
use std::rc::Rc;

/// A host document plus a container node to mount the editor into.
struct Harness {
    doc: Rc<RefCell<dyn DomDocument>>,
    /// The *same* allocation as `doc`, typed — the mock's test-only helpers
    /// (`__set_node_layout`, `__node_count`) are inherent methods, not trait
    /// ones, and are unreachable through the `dyn DomDocument` the view holds.
    mock: Rc<RefCell<MockDomDocument>>,
    container: NodeHandle,
    container_id: NodeId,
}

fn harness() -> Harness {
    let mock = Rc::new(RefCell::new(MockDomDocument::new()));
    let doc: Rc<RefCell<dyn DomDocument>> = mock.clone();
    let container_id = doc.borrow_mut().create_element("div");
    let container = NodeHandle::new(container_id, Rc::downgrade(&doc));
    Harness {
        doc,
        mock,
        container,
        container_id,
    }
}

fn doc_ref(h: &Harness) -> DocRef {
    Rc::downgrade(&h.doc)
}

fn schema() -> Rc<Schema> {
    Rc::new(Schema::starter_kit())
}

fn para(s: &Schema, t: &str) -> Node {
    s.branch("paragraph", Fragment::from_node(s.text(t).unwrap()))
        .unwrap()
}

fn mk(s: &Schema, name: &str, attrs: rinch_editor_core::Attrs) -> Mark {
    Mark::new(s.mark_type(name).unwrap().clone(), attrs)
}

fn marked_para(s: &Schema, t: &str, marks: Vec<Mark>) -> Node {
    s.branch(
        "paragraph",
        Fragment::from_node(s.text_with_marks(t, marks).unwrap()),
    )
    .unwrap()
}

fn doc_node(s: &Schema, blocks: Vec<Node>) -> Node {
    s.branch("doc", Fragment::from_children(blocks)).unwrap()
}

fn state(s: Rc<Schema>, doc: Node) -> EditorState {
    EditorState::create(s, doc, default_plugins())
}

// Read helpers over the host document.
fn children(h: &Harness, id: NodeId) -> Vec<NodeId> {
    h.doc.borrow().get_children(id)
}
fn tag(h: &Harness, id: NodeId) -> Option<String> {
    h.doc.borrow().tag_name(id)
}
fn pm_type(h: &Harness, id: NodeId) -> Option<String> {
    h.doc.borrow().get_attribute(id, "data-pm-type")
}
fn text(h: &Harness, id: NodeId) -> Option<String> {
    h.doc.borrow().text_content(id)
}

fn attr_of(h: &Harness, id: NodeId, name: &str) -> Option<String> {
    h.doc.borrow().get_attribute(id, name)
}
