//! Rendering, the reconcile's basic operations and scope ownership.

use super::*;

/// Each item body is attributed to that item's own child scope, across all
/// three of the `for` loop's render sites: the initial build, an `Insert`
/// during reconcile, and a data-change re-render (issue #141).
///
/// Also proves the item guards nest correctly *inside* `run_effect`'s push —
/// the reconcile effect is itself running with its own owner ambient when
/// sites 7 and 8 fire.
#[test]
fn an_item_body_is_attributed_to_its_own_item_scope() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::{Owner, Signal, current_owner};
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let items = Signal::new(vec![TestItem {
        id: "a".into(),
        name: "A".into(),
    }]);
    #[allow(clippy::type_complexity)]
    let seen: Rc<RefCell<Vec<(String, Option<Owner>)>>> = Rc::new(RefCell::new(Vec::new()));

    let log = seen.clone();
    let marker = super::for_each_dom_typed(
        &mut scope,
        &parent,
        move || items.get(),
        |item: &TestItem| item.id.clone(),
        move |item: TestItem, s: &mut RenderScope| {
            log.borrow_mut().push((item.name.clone(), current_owner()));
            Signal::new(0);
            s.create_element("div")
        },
    );
    let _ = marker;

    // Site 7: reconcile inserts a new key.
    items.update(|v| {
        v.push(TestItem {
            id: "b".into(),
            name: "B".into(),
        })
    });
    // Site 8: an existing key's data changes, forcing a re-render.
    items.update(|v| v[0].name = "A2".into());

    let seen = seen.borrow();
    let names: Vec<&str> = seen.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["A", "B", "A2"], "all three render sites fired");

    let owners: Vec<Owner> = seen
        .iter()
        .map(|(n, o)| o.clone().unwrap_or_else(|| panic!("{n} ran with no owner")))
        .collect();

    for (i, owner) in owners.iter().enumerate() {
        assert_ne!(
            *owner,
            scope.owner(),
            "render {i} must not be attributed to the parent scope"
        );
        for (j, other) in owners.iter().enumerate().skip(i + 1) {
            assert_ne!(*owner, *other, "renders {i} and {j} must have own scopes");
        }
    }

    assert!(
        !owners[0].is_alive(),
        "the re-rendered item's original scope was disposed"
    );
    assert_eq!(
        owners[1].owned_counts().map(|c| c.signals),
        Some(1),
        "the inserted item owns its own signal"
    );
    assert_eq!(
        owners[2].owned_counts().map(|c| c.signals),
        Some(1),
        "the re-rendered item owns its own signal"
    );
}

#[test]
fn test_for_append_item() {
    // Appending items should only create new nodes
    let old_keys: Vec<&str> = vec!["a", "b", "c"];
    let new_keys: Vec<&str> = vec!["a", "b", "c", "d", "e"];

    let ops = diff_keyed(&old_keys, &new_keys);

    // Should have 2 insertions, no removals or moves
    let inserts: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, ListOp::Insert { .. }))
        .collect();
    let removes: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, ListOp::Remove { .. }))
        .collect();

    assert_eq!(inserts.len(), 2);
    assert!(removes.is_empty());
}

#[test]
fn test_for_remove_item() {
    // Removing items should only remove those nodes
    let old_keys: Vec<&str> = vec!["a", "b", "c", "d"];
    let new_keys: Vec<&str> = vec!["a", "c"];

    let ops = diff_keyed(&old_keys, &new_keys);

    // Should have 2 removals (b and d), no insertions
    let removes: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, ListOp::Remove { .. }))
        .collect();
    let inserts: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, ListOp::Insert { .. }))
        .collect();

    assert_eq!(removes.len(), 2);
    assert!(inserts.is_empty());
}

#[test]
fn test_for_reorder_items() {
    // Reordering should move nodes, not recreate
    let old_keys: Vec<&str> = vec!["a", "b", "c"];
    let new_keys: Vec<&str> = vec!["c", "a", "b"];

    let ops = diff_keyed(&old_keys, &new_keys);

    // Should have moves, no insertions or removals
    let inserts: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, ListOp::Insert { .. }))
        .collect();
    let removes: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, ListOp::Remove { .. }))
        .collect();
    let moves: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, ListOp::Move { .. }))
        .collect();

    assert!(inserts.is_empty());
    assert!(removes.is_empty());
    assert!(!moves.is_empty());
}

#[test]
fn test_for_mixed_operations() {
    // Mix of add, remove, and reorder
    let old_keys: Vec<&str> = vec!["a", "b", "c", "d"];
    let new_keys: Vec<&str> = vec!["b", "e", "c", "a"];

    let ops = diff_keyed(&old_keys, &new_keys);

    // Should have: remove "d", insert "e", move "a"
    let inserts: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, ListOp::Insert { .. }))
        .collect();
    let removes: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, ListOp::Remove { .. }))
        .collect();

    assert_eq!(inserts.len(), 1); // "e"
    assert_eq!(removes.len(), 1); // "d"
}

#[test]
fn test_for_item_downcast() {
    let item = ForItem::new(
        "test",
        TestItem {
            id: "test".to_string(),
            name: "Test Item".to_string(),
        },
    );

    // Successful downcast
    let data = item.downcast::<TestItem>();
    assert!(data.is_some());
    assert_eq!(data.unwrap().id, "test");

    // Failed downcast (wrong type)
    let wrong: Option<&String> = item.downcast::<String>();
    assert!(wrong.is_none());
}

#[test]
fn test_for_scope_cleanup() {
    // Test that item scopes are cleaned up when removed
    let cleanup_count = Rc::new(Cell::new(0));

    // Create scopes for 3 items
    let scopes: Vec<Scope> = (0..3).map(|_| Scope::new()).collect();

    // Add cleanup to each scope
    for scope in &scopes {
        let cleanup_count_clone = cleanup_count.clone();
        scope.on_cleanup(move || {
            cleanup_count_clone.set(cleanup_count_clone.get() + 1);
        });
    }

    // Dispose 2 scopes (simulating item removal)
    scopes[0].dispose();
    scopes[1].dispose();

    assert_eq!(cleanup_count.get(), 2);
}

#[test]
fn test_to_for_items() {
    let data = vec![
        TestItem {
            id: "1".to_string(),
            name: "One".to_string(),
        },
        TestItem {
            id: "2".to_string(),
            name: "Two".to_string(),
        },
    ];

    let items = to_for_items(data.into_iter(), |item| item.id.clone());

    assert_eq!(items.len(), 2);
    assert_eq!(items[0].key, "1");
    assert_eq!(items[1].key, "2");

    // Verify data is preserved
    let item_data = items[0].downcast::<TestItem>().unwrap();
    assert_eq!(item_data.name, "One");
}

/// Removing an item whose teardown writes a signal must not deadlock the
/// reconcile on its own `RefCell`s (issue #141).
///
/// Disposal now runs user code — cleanups, handler-closure drops, signal
/// value drops — and a write from any of it flushes effects synchronously,
/// re-entering this very reconcile closure. Disposing under the
/// `items_state`/`keys_order` borrows makes that a `BorrowMutError`; parking
/// the doomed scopes until both are released makes it a no-op re-entry.
///
/// Counterfactual: replace the `doomed` vec at the `ListOp::Remove` arm with
/// an inline `old_scope.dispose()` and this panics with
/// "already mutably borrowed".
#[test]
fn removing_an_item_whose_cleanup_writes_a_signal_does_not_panic() {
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
    // Written from each item's cleanup, and read by the list itself — so the
    // write re-enters the reconcile effect rather than merely waking a
    // bystander.
    let churn = Signal::new(0);
    let reconciles = Rc::new(std::cell::Cell::new(0));
    let counted = reconciles.clone();

    let marker = super::for_each_dom_typed(
        &mut scope,
        &parent,
        move || {
            counted.set(counted.get() + 1);
            churn.get();
            items.get()
        },
        |item: &TestItem| item.id.clone(),
        move |_item: TestItem, s: &mut RenderScope| {
            s.on_cleanup(move || churn.update(|n| *n += 1));
            s.create_element("div")
        },
    );
    let _ = marker;

    let mounted = reconciles.get();

    // Drops item "a": its cleanup writes `churn`, whose flush re-enters this
    // reconcile.
    items.update(|v| v.retain(|i| i.id == "b"));

    assert_eq!(churn.get(), 1, "exactly the removed item's cleanup ran");
    // The cleanup's write is a wake the reconcile gives itself while it is
    // running, and that wake is dropped (issue #343): the list reconciled
    // once for the removal and not again for `churn`. Were it re-run
    // instead, a row whose cleanup writes list state would make every
    // reconcile schedule another.
    assert_eq!(
        reconciles.get() - mounted,
        1,
        "one pass for the removal; the cleanup's own wake was dropped"
    );
}
