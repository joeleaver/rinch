//! `insert_before`, `insert_child` and `insert_after` at their edges, on
//! `RinchDocument` (#4000): the table of `rinch_core::dom::insert_check`.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_core::dom::{DomDocument, DomTree, insert_check::check_insertions};
use rinch_dom::RinchDocument;

#[test]
fn insertions_at_their_edges() {
    let doc = Rc::new(RefCell::new(RinchDocument::new()));
    let watched = doc.clone();
    let doc: Rc<RefCell<dyn DomDocument>> = doc;
    check_insertions(&doc, &mut move || {
        !watched.borrow_mut().take_dirty_nodes().is_empty()
    });
}
