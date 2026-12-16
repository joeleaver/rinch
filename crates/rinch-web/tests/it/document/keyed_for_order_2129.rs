//! A keyed `for` shows its rows in the new list's order after every update, in
//! the browser's own DOM (issue #2129).
//!
//! The same random-update check as rinch-core's mock test
//! (`for_loop::tests::moves::random_updates_keep_the_dom_in_list_order`) and
//! rinch-dom's `keyed_for_order_2129_tests`, with the order read from the
//! page's elements rather than from rinch's handles, so it is what the browser
//! shows.
//!
//! Run as `reinsertion.rs` is (a chromedriver or geckodriver matching the
//! installed browser).

use crate::page_frame::page_test;
use rinch_core::dom::{DomDocument, DomTree, RenderScope};
use rinch_core::for_loop::order_check::{KEY_ATTRIBUTE, check_random_updates};
use rinch_web::web_document::WebDocument;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;

fn browser_document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// The keys of `list`'s rows, in the page's (document) order.
fn page_order(list: &web_sys::Element) -> Vec<String> {
    let rows = list
        .query_selector_all(&format!(":scope > [{KEY_ATTRIBUTE}]"))
        .unwrap();
    (0..rows.length())
        .filter_map(|i| {
            let row: web_sys::Element = rows.item(i)?.dyn_into().ok()?;
            row.get_attribute(KEY_ATTRIBUTE)
        })
        .collect()
}

#[page_test]
fn random_updates_keep_the_page_in_list_order() {
    for seed in 0..120 {
        let host = browser_document().create_element("div").unwrap();
        browser_document()
            .body()
            .unwrap()
            .append_child(&host)
            .unwrap();
        let doc = Rc::new(RefCell::new(WebDocument::new_into(
            browser_document(),
            host.clone(),
        )));
        let body = doc.borrow().body();
        let dyn_doc: Rc<RefCell<dyn DomDocument>> = doc.clone();
        let mut scope = RenderScope::new(dyn_doc, body);
        let list = scope.create_element("section");
        list.set_attribute("data-list-2129", "");
        scope.parent().append_child(&list);
        let page_list = host
            .query_selector("[data-list-2129]")
            .unwrap()
            .expect("the list is in the page");

        check_random_updates(&mut scope, &list, seed, 30, move || page_order(&page_list))
            .unwrap_or_else(|failure| panic!("{failure}"));
        host.remove();
    }
}
