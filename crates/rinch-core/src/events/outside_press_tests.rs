//! The outside-press registry (#2168).

use super::*;
use crate::dom::mock::MockDomDocument;
use crate::dom::{DomDocument, DomTree};
use crate::reactive::Scope;
use std::cell::RefCell;

/// Every test shares one thread-local list, and `cargo test` reuses threads.
fn clear() {
    let reaped = ENTRIES.with_mut(|l| std::mem::take(&mut **l));
    drop(reaped);
}

/// `body > root > (trigger, panel > item)` and `body > outside`.
struct Doc {
    _doc: Rc<RefCell<MockDomDocument>>,
    root: NodeHandle,
    item: NodeHandle,
    trigger: NodeHandle,
    outside: NodeHandle,
}

fn doc() -> Doc {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let dyn_doc: Rc<RefCell<dyn DomDocument>> = doc.clone();
    let weak = Rc::downgrade(&dyn_doc);
    let (root, trigger, item, outside) = {
        let mut d = doc.borrow_mut();
        let body = d.body();
        let root = d.create_element("div");
        let trigger = d.create_element("button");
        let panel = d.create_element("div");
        let item = d.create_element("button");
        let outside = d.create_element("button");
        d.append_child(body, root);
        d.append_child(root, trigger);
        d.append_child(root, panel);
        d.append_child(panel, item);
        d.append_child(body, outside);
        (root, trigger, item, outside)
    };
    let h = |id| NodeHandle::new(id, weak.clone());
    Doc {
        root: h(root),
        item: h(item),
        trigger: h(trigger),
        outside: h(outside),
        _doc: doc,
    }
}

/// A callback that counts its calls and answers that it acted.
fn counter() -> (Rc<Cell<u32>>, impl Fn() -> bool + 'static) {
    let n = Rc::new(Cell::new(0));
    let c = n.clone();
    (n, move || {
        c.set(c.get() + 1);
        true
    })
}

#[test]
fn a_press_outside_the_root_is_reported_and_one_inside_is_not() {
    clear();
    let d = doc();
    let (n, f) = counter();
    let _h = push_outside_press_handler(&d.root, f);
    assert_eq!(dispatch_outside_press(0, Some(d.item.node_id())), 0);
    assert_eq!(dispatch_outside_press(0, Some(d.trigger.node_id())), 0);
    assert_eq!(dispatch_outside_press(0, Some(d.root.node_id())), 0);
    assert_eq!(n.get(), 0, "inside the root, deep or not, is not outside");
    assert_eq!(dispatch_outside_press(0, Some(d.outside.node_id())), 1);
    assert_eq!(n.get(), 1, "a press on a sibling is outside");
    assert_eq!(dispatch_outside_press(0, None), 1);
    assert_eq!(n.get(), 2, "a press on nothing rinch knows is outside");
}

#[test]
fn every_overlay_the_press_is_outside_is_told_and_an_enclosing_one_is_not() {
    clear();
    let d = doc();
    let (outer, f_outer) = counter();
    let (inner, f_inner) = counter();
    let _o = push_outside_press_handler(&d.root, f_outer);
    let _i = push_outside_press_handler(&d.item, f_inner);
    // On the trigger: outside the inner overlay, inside the outer one.
    dispatch_outside_press(0, Some(d.trigger.node_id()));
    assert_eq!((outer.get(), inner.get()), (0, 1));
    // Outside both: both close, nothing is consumed.
    dispatch_outside_press(0, Some(d.outside.node_id()));
    assert_eq!((outer.get(), inner.get()), (1, 2));
}

#[test]
fn a_dropped_handle_or_a_disposed_owner_is_not_told() {
    clear();
    let d = doc();
    let (n, f) = counter();
    let h = push_outside_press_handler(&d.root, f);
    drop(h);
    assert_eq!(outside_press_handler_count(), 0);
    dispatch_outside_press(0, Some(d.outside.node_id()));
    assert_eq!(n.get(), 0);

    let (n, f) = counter();
    let scope = Scope::new();
    let handle = scope.run(|| push_outside_press_handler(&d.root, f));
    drop(scope);
    assert_eq!(dispatch_outside_press(0, Some(d.outside.node_id())), 0);
    assert_eq!(n.get(), 0, "a disposed component's callback is never run");
    assert_eq!(outside_press_handler_count(), 0, "and it is pruned");
    drop(handle);
}

#[test]
fn another_marked_document_is_not_told() {
    clear();
    let d = doc();
    let (n, f) = counter();
    let _h = push_outside_press_handler(&d.root, f);
    let key = d.root.doc_key();
    if key != 0 {
        dispatch_outside_press(key + 1, Some(d.outside.node_id()));
        assert_eq!(n.get(), 0);
    }
    dispatch_outside_press(key, Some(d.outside.node_id()));
    assert_eq!(n.get(), 1);
}

#[test]
fn a_callback_that_unregisters_itself_does_not_disturb_the_press() {
    clear();
    let d = doc();
    let slot: Rc<RefCell<Option<OutsidePressHandle>>> = Rc::new(RefCell::new(None));
    let (n, f) = counter();
    let s = slot.clone();
    let h = push_outside_press_handler(&d.root, move || {
        drop(s.borrow_mut().take());
        f()
    });
    *slot.borrow_mut() = Some(h);
    let (m, g) = counter();
    let _other = push_outside_press_handler(&d.item, g);
    dispatch_outside_press(0, Some(d.outside.node_id()));
    assert_eq!((n.get(), m.get()), (1, 1));
    assert_eq!(outside_press_handler_count(), 1);
}

/// The count is of the entries that acted, not of those told: a closed
/// overlay that ignores the press costs its backend nothing.
#[test]
fn the_count_is_of_the_entries_that_acted() {
    clear();
    let d = doc();
    let (n, f) = counter();
    let told = Rc::new(Cell::new(0));
    let t = told.clone();
    let _closed = push_outside_press_handler(&d.root, move || {
        t.set(t.get() + 1);
        false
    });
    assert_eq!(dispatch_outside_press(0, Some(d.outside.node_id())), 0);
    assert_eq!(told.get(), 1, "positive control: the closed one was told");
    let _open = push_outside_press_handler(&d.item, f);
    assert_eq!(dispatch_outside_press(0, Some(d.outside.node_id())), 1);
    assert_eq!((told.get(), n.get()), (2, 1));
}
