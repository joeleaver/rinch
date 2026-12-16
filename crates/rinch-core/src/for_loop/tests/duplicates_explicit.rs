//! Duplicate explicit keys: first occurrence wins (issue #185).

use super::*;

/// One key, one row: a repeated key is not rendered at all, and the *first*
/// occurrence is the one that survives (issue #185).
///
/// Keeping the first matches React ("only the first child will be used") and
/// is the opposite of what displacing the earlier `ItemState` used to do —
/// that kept the last.
#[test]
fn duplicate_key_renders_one_row_per_key() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let items = vec![
        TestItem {
            id: "a".into(),
            name: "A1".into(),
        },
        TestItem {
            id: "a".into(),
            name: "A2".into(),
        },
        TestItem {
            id: "b".into(),
            name: "B".into(),
        },
    ];

    let marker = super::for_each_dom_typed(
        &mut scope,
        &parent,
        move || items.clone(),
        |item: &TestItem| item.id.clone(),
        |item: TestItem, s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.name);
            node
        },
    );
    let _ = marker;

    assert_eq!(
        mounted_row_names(&parent),
        ["A1", "B"],
        "one row per key, first occurrence wins"
    );
}

/// The title of issue #185: a duplicate key must never leave a mounted DOM
/// node whose scope has been disposed.
///
/// Rendering the repeat used to displace the first item's `ItemState` out of
/// `items_state`; dropping the displaced state disposed its `RenderScope`
/// (handlers deregistered, signals freed) while its node stayed a sibling of
/// the marker — a row that renders, swallows clicks and never updates again.
/// `NodeHandle` has no `Drop`, so nothing unmounted it, and no later
/// `ListOp::Remove` could ever reach it.
///
/// The fix skips the repeat before a scope is ever created, so this asserts
/// **two** view invocations. Under the rejected "render it, then unmount the
/// displaced node" variant it would be three, with the first owner dead and
/// its node gone; if that variant is ever adopted this test has to change.
#[test]
fn a_duplicate_key_never_leaves_a_dead_scope_mounted() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::{Owner, Signal, current_owner};
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let items = vec![
        TestItem {
            id: "a".into(),
            name: "A1".into(),
        },
        TestItem {
            id: "a".into(),
            name: "A2".into(),
        },
        TestItem {
            id: "b".into(),
            name: "B".into(),
        },
    ];
    #[allow(clippy::type_complexity)]
    let seen: Rc<RefCell<Vec<(String, Option<Owner>, u64)>>> = Rc::new(RefCell::new(Vec::new()));

    let log = seen.clone();
    let marker = super::for_each_dom_typed(
        &mut scope,
        &parent,
        move || items.clone(),
        |item: &TestItem| item.id.clone(),
        move |item: TestItem, s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.name);
            // A resource owned by the item's scope: freed if it is disposed.
            Signal::new(0);
            log.borrow_mut()
                .push((item.name.clone(), current_owner(), node.node_id().0));
            node
        },
    );
    let _ = marker;

    let seen = seen.borrow();
    let names: Vec<&str> = seen.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names, ["A1", "B"], "the repeated key is never rendered");

    for (name, owner, _) in seen.iter() {
        let owner = owner
            .clone()
            .unwrap_or_else(|| panic!("{name} ran with no owner"));
        assert!(
            owner.is_alive(),
            "{name}'s scope must still be live while its node is mounted"
        );
    }

    let mut mounted = mounted_row_ids(&parent);
    let mut rendered: Vec<u64> = seen.iter().map(|(_, _, id)| *id).collect();
    mounted.sort_unstable();
    rendered.sort_unstable();
    assert_eq!(
        mounted, rendered,
        "every mounted node belongs to a live view invocation"
    );
}

/// A duplicate must not desynchronise `keys_order` from `items_state` and the
/// DOM (issue #185): the next pass diffs from `keys_order`.
///
/// This is the test that distinguished a real fix from "unmount the displaced
/// node but leave `keys_order` alone": with `keys == ["a", "a", "b"]` the
/// later `Insert { "c", new_index: 2 }` read its anchor positionally,
/// `keys[1] == "a"`, and put `C` after `A` instead of after `B`. Nothing ever
/// repairs that — a later diff only emits a `Move` when the *key* order
/// changes, and the key order is already correct. (Anchors now come from the
/// new list, issue #2129, but a duplicate in `keys_order` would still feed the
/// next diff a list `diff_keyed` does not accept.)
#[test]
fn duplicate_keys_do_not_desynchronise_keys_order() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let items = Signal::new(vec![
        TestItem {
            id: "a".into(),
            name: "A".into(),
        },
        TestItem {
            id: "a".into(),
            name: "A".into(),
        },
        TestItem {
            id: "b".into(),
            name: "B".into(),
        },
    ]);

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

    // The duplicate goes away and a fresh key arrives at the end.
    items.set(vec![
        TestItem {
            id: "a".into(),
            name: "A".into(),
        },
        TestItem {
            id: "b".into(),
            name: "B".into(),
        },
        TestItem {
            id: "c".into(),
            name: "C".into(),
        },
    ]);

    assert_eq!(
        mounted_row_names(&parent),
        ["A", "B", "C"],
        "an insert after a duplicate pass still lands in the right slot"
    );
}

/// A duplicate introduced by an update must not make every later reconcile
/// re-render the shared slot (issue #185).
///
/// The data-comparison pass walks the raw item list, duplicates included, and
/// looks each one up by key. Two same-key items with different data therefore
/// disagree with the stored item in turn, so the slot is re-rendered — and its
/// scope disposed — twice per pass, forever. No `state.insert` collision
/// happens on that path, so neither of the old `tracing::warn!`s ever fired
/// for it.
#[test]
fn a_duplicate_key_introduced_by_an_update_does_not_thrash() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let items = Signal::new(vec![
        TestItem {
            id: "a".into(),
            name: "A".into(),
        },
        TestItem {
            id: "b".into(),
            name: "B".into(),
        },
    ]);
    // Read by the list, so bumping it forces another reconcile pass.
    let churn = Signal::new(0);
    let renders = Rc::new(Cell::new(0usize));

    let count = renders.clone();
    let marker = super::for_each_dom_typed(
        &mut scope,
        &parent,
        move || {
            churn.get();
            items.get()
        },
        |item: &TestItem| item.id.clone(),
        move |item: TestItem, s: &mut RenderScope| {
            count.set(count.get() + 1);
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.name);
            node
        },
    );
    let _ = marker;

    assert_eq!(renders.get(), 2, "one render per item on the initial build");

    // Introduce a second item keyed "b" with different data.
    items.update(|v| {
        v.push(TestItem {
            id: "b".into(),
            name: "B2".into(),
        })
    });
    assert_eq!(
        renders.get(),
        2,
        "the repeat is dropped, so nothing is re-rendered"
    );

    // Any later pass must not re-render either.
    churn.update(|n| *n += 1);
    assert_eq!(renders.get(), 2, "and it stays dropped on every later pass");

    assert_eq!(mounted_row_names(&parent), ["A", "B"]);
}
