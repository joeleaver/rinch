//! Moved rows land where the new list puts them.

use super::*;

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
