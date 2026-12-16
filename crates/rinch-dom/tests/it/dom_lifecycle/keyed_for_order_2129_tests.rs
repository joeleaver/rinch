//! A keyed `for` shows its rows in the new list's order after every update, on
//! `RinchDocument` (issue #2129).
//!
//! The same random-update check as rinch-core's mock test
//! (`for_loop::tests::moves::random_updates_keep_the_dom_in_list_order`) and
//! rinch-web's browser test (`document::keyed_for_order_2129`), read here from
//! the laid-out boxes: each row is a 10px block, so sorting the rows by their
//! laid-out `y` gives the order Taffy places them in. That covers the DOM's
//! child order and the Taffy child list built from it.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_core::dom::{DomDocument, DomTree, RenderScope};
use rinch_core::for_loop::order_check::{KEY_ATTRIBUTE, check_random_updates, keys_of_children};
use rinch_dom::RinchDocument;

const CSS: &str = "div { display: block; height: 10px; }";

#[test]
fn random_updates_lay_the_rows_out_in_list_order() {
    for seed in 0..120 {
        let doc = Rc::new(RefCell::new(RinchDocument::new()));
        doc.borrow_mut().load_css(CSS);
        let body = doc.borrow().body();
        let dyn_doc: Rc<RefCell<dyn DomDocument>> = doc.clone();
        let mut scope = RenderScope::new(dyn_doc, body);
        let list = scope.create_element("section");
        scope.parent().append_child(&list);

        let (read_doc, read_list) = (doc.clone(), list.clone());
        let laid_out = move || {
            read_doc.borrow_mut().resolve_layout(800.0, 600.0);
            let mut rows: Vec<(f32, String)> = read_list
                .children()
                .into_iter()
                .filter_map(|row| {
                    let key = row.get_attribute(KEY_ATTRIBUTE)?;
                    let y = row.bounding_rect().expect("a laid-out row").y;
                    Some((y, key))
                })
                .collect();
            rows.sort_by(|a, b| a.0.total_cmp(&b.0));
            let by_y: Vec<String> = rows.into_iter().map(|(_, key)| key).collect();
            assert_eq!(
                by_y,
                keys_of_children(&read_list),
                "seed {seed}: the layout order is not the DOM order"
            );
            by_y
        };
        check_random_updates(&mut scope, &list, seed, 30, laid_out)
            .unwrap_or_else(|failure| panic!("{failure}"));
    }
}
