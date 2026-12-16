//! Moved rows land where the new list puts them.

use super::*;
use crate::dom::mock::MockDomDocument;
use std::cell::RefCell;

/// A rotation lands the moved row where `keys_order` says it went.
///
/// `[a, b, c] -> [b, c, a]` is the shortest list that produces a single
/// `ListOp::Move` whose target index sits *after* the moved key's own old
/// slot. Reading the anchor as `keys[new_index - 1]` while `a` still
/// occupied index 0 picked `b` — one entry short — so the DOM ended up
/// `[b, a, c]` while `keys_order` recorded `[b, c, a]`, and nothing ever
/// repaired the split: the next diff sees the key order it wanted.
#[test]
fn a_rotation_moves_the_row_to_the_slot_keys_order_records() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let mk = |id: &str| TestItem {
        id: id.into(),
        name: id.to_uppercase(),
    };
    let items = Signal::new(vec![mk("a"), mk("b"), mk("c")]);

    let marker = super::for_each_dom_typed(
        &mut scope,
        &parent,
        move || items.get(),
        |item: &TestItem| item.id.clone(),
        |item: TestItem, s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.name);
            node
        },
    );
    let _ = marker;
    assert_eq!(mounted_row_names(&parent), ["A", "B", "C"]);

    items.set(vec![mk("b"), mk("c"), mk("a")]);
    assert_eq!(
        mounted_row_names(&parent),
        ["B", "C", "A"],
        "the moved row lands after its new predecessor"
    );

    // And back the other way, which moves two rows in one pass.
    items.set(vec![mk("c"), mk("a"), mk("b")]);
    assert_eq!(mounted_row_names(&parent), ["C", "A", "B"]);
}

/// A moved node is *relocated*, never duplicated: the parent lists it once.
///
/// Pins `MockDomDocument`'s re-parenting against `RinchDocument` and the web
/// backend, both of which detach before inserting. Without that, every
/// sibling-order assertion in this module reads a reordered row as a second
/// mount.
#[test]
fn moving_a_row_does_not_leave_it_listed_twice() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let mk = |id: &str| TestItem {
        id: id.into(),
        name: id.to_uppercase(),
    };
    let items = Signal::new(vec![mk("a"), mk("b"), mk("c")]);

    let marker = super::for_each_dom_typed(
        &mut scope,
        &parent,
        move || items.get(),
        |item: &TestItem| item.id.clone(),
        |item: TestItem, s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.name);
            node
        },
    );
    let _ = marker;

    items.set(vec![mk("b"), mk("c"), mk("a")]);

    let mut ids = mounted_row_ids(&parent);
    let total = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(total, 3, "three rows, not a duplicated sibling");
    assert_eq!(ids.len(), total, "every mounted node appears exactly once");
}

/// A fresh mock document (kept alive by the caller: a scope holds it weakly),
/// the scope to build in it and the list's parent.
fn mock_list() -> (Rc<RefCell<MockDomDocument>>, RenderScope, NodeHandle) {
    use crate::dom::traits::DomTree;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();
    (doc, scope, parent)
}

/// Mount `old`, update to `new`, and return what the DOM shows.
fn dom_after(old: &[&str], new: &[&str]) -> Vec<String> {
    use crate::for_loop::order_check::{KEY_ATTRIBUTE, keys_of_children};
    use crate::reactive::Signal;

    let (_doc, mut scope, parent) = mock_list();
    let to_vec = |l: &[&str]| l.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    let items = Signal::new(to_vec(old));
    super::for_each_dom_typed(
        &mut scope,
        &parent,
        move || items.get(),
        |key: &String| key.clone(),
        |key: String, s: &mut RenderScope| {
            let row = s.create_element("div");
            row.set_attribute(KEY_ATTRIBUTE, &key);
            row
        },
    );
    items.set(to_vec(new));
    keys_of_children(&parent)
}

/// Several moves in one update land every row in the new list's order (issue
/// #2129). The reconcile used to anchor each move after `keys[new_index - 1]`
/// in its half-updated key list, which while earlier moves were still to come
/// was not the row before it in the new list: 4 and 8 came out swapped.
#[test]
fn several_moves_in_one_update_keep_the_new_order() {
    let old = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let new = ["0", "1", "2", "3", "5", "7", "8", "4", "9", "6"];
    assert_eq!(dom_after(&old, &new), new);
}

/// A move and an insert in one update (issue #2129): every move used to be
/// placed before any insert, so the move anchored on a slot the insert had not
/// filled yet, and 1 landed before 3.
#[test]
fn a_move_beside_an_insert_keeps_the_new_order() {
    let old = ["0", "1", "2", "3", "4"];
    let new = ["0", "125", "3", "1", "4"];
    assert_eq!(dom_after(&old, &new), new);
}

/// Postrinch's day headings (issue #2129, its comment): a heading that moves
/// past a message while a row is inserted after it.
#[test]
fn a_heading_moving_past_a_row_with_an_insert_keeps_the_new_order() {
    let old = ["Yesterday", "m04", "Today", "seth"];
    let new = ["Thu", "m04", "Fri", "seth", "Today", "mine"];
    assert_eq!(dom_after(&old, &new), new);
}

/// The property (issue #2129): through thousands of random updates — whole
/// permutations, inserts, removes and several moves at once — the DOM order
/// equals the new list after every one, and no surviving row is rebuilt.
///
/// The same check runs on `RinchDocument` (rinch-dom's
/// `keyed_for_order_2129_tests`) and in the browser (rinch-web's
/// `document::keyed_for_order_2129`).
#[test]
fn random_updates_keep_the_dom_in_list_order() {
    use crate::for_loop::order_check::{check_random_updates, keys_of_children};

    for seed in 0..400 {
        let (_doc, mut scope, parent) = mock_list();
        let read = parent.clone();
        check_random_updates(&mut scope, &parent, seed, 50, move || {
            keys_of_children(&read)
        })
        .unwrap_or_else(|failure| panic!("{failure}"));
    }
}
