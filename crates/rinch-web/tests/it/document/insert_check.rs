//! `insert_before`, `insert_child` and `insert_after` at their edges, in the
//! browser's own DOM (#4000): the table of `rinch_core::dom::insert_check`,
//! with a `MutationObserver` saying whether the page was written to.
//!
//! Run as `reinsertion.rs` is (a chromedriver or geckodriver matching the
//! installed browser).

use crate::page_frame::page_test;
use rinch_core::dom::{DomDocument, insert_check::check_insertions};
use rinch_web::web_document::WebDocument;
use std::cell::RefCell;
use std::rc::Rc;

#[page_test]
fn insertions_at_their_edges() {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let doc: Rc<RefCell<dyn DomDocument>> = Rc::new(RefCell::new(WebDocument::new_into(
        document.clone(),
        host.clone(),
    )));

    let observer = web_sys::MutationObserver::new(&js_sys::Function::new_no_args("")).unwrap();
    let options = web_sys::MutationObserverInit::new();
    options.set_child_list(true);
    options.set_subtree(true);
    observer.observe_with_options(&host, &options).unwrap();

    check_insertions(&doc, &mut || observer.take_records().length() > 0);
    observer.disconnect();
    host.remove();
}
