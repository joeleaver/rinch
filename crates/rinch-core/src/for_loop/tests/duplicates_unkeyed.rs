//! Duplicate fabricated keys, and the release path for a displaced row (issue #185).

use super::*;

/// The `key:`-less case: two `Debug`-equal items are **not** a user error
/// (issue #185).
///
/// With no `key:` prop the rsx macro keys items by `format!("{:?}", item)`
/// (`rinch-macros/src/dom_codegen/control_flow.rs`) and passes
/// [`KeySource::Fallback`], which this mirrors directly — the macro expands
/// to `rinch::core::…` paths and cannot be invoked from inside `rinch-core`.
///
/// `for tag in ["rust", "rust", "gui"]` is an ordinary list, so all three
/// rows render. This test replaces an earlier one asserting the opposite:
/// deduplicating a *fabricated* key deleted rows from lists that rendered
/// correctly before issue #185's fix, which is a worse regression than the
/// dead-scope bug it was fixing.
#[test]
fn an_unkeyed_for_renders_every_row_even_when_two_items_are_equal() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::{Owner, current_owner};
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let items = vec![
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
    ];
    let seen: Rc<RefCell<Vec<Option<Owner>>>> = Rc::new(RefCell::new(Vec::new()));

    let log = seen.clone();
    let marker = super::for_each_dom_typed_with_key_source(
        &mut scope,
        &parent,
        move || items.clone(),
        // Exactly the macro's fallback key.
        |item: &TestItem| format!("{item:?}"),
        move |item: TestItem, s: &mut RenderScope| {
            log.borrow_mut().push(current_owner());
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.name);
            node
        },
        super::KeySource::Fallback,
    );
    let _ = marker;

    assert_eq!(
        mounted_row_names(&parent),
        ["A", "A", "B"],
        "a repeated value is not a duplicate key error — every row renders"
    );

    let seen = seen.borrow();
    assert_eq!(seen.len(), 3, "every row is rendered exactly once");
    for (i, owner) in seen.iter().enumerate() {
        let owner = owner
            .clone()
            .unwrap_or_else(|| panic!("row {i} had no owner"));
        assert!(owner.is_alive(), "row {i}'s scope must still be live");
    }
}

/// An explicit `key:` keeps the React rule even when the *values* repeat
/// (issue #185).
///
/// The companion to the test above: same three items, same `Debug`-equal
/// pair, but the caller supplies the key. Choosing a key that collides is a
/// user error, so the repeat is dropped and warned about. This is the pair
/// of assertions the [`KeySource`] split exists to keep apart.
#[test]
fn an_explicitly_keyed_for_still_drops_a_repeat_of_the_same_values() {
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

    assert_eq!(mounted_row_names(&parent), ["A", "B"]);
}

/// The fabricated ordinal key is **stable pass to pass** (issue #185).
///
/// This is what makes the ordinal safe: re-evaluating the same list must
/// produce byte-identical keys, or `diff_keyed` sees a wholesale key change
/// and the reconcile churns every row on every update. Asserted the way the
/// user would notice it — no row re-rendered, no node replaced.
#[test]
fn unkeyed_duplicate_rows_keep_their_identity_across_an_unrelated_update() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::Cell;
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
    let renders = Rc::new(Cell::new(0usize));

    let count = renders.clone();
    let marker = super::for_each_dom_typed_with_key_source(
        &mut scope,
        &parent,
        move || items.get(),
        |item: &TestItem| format!("{item:?}"),
        move |item: TestItem, s: &mut RenderScope| {
            count.set(count.get() + 1);
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.name);
            node
        },
        super::KeySource::Fallback,
    );
    let _ = marker;

    assert_eq!(renders.get(), 3);
    let ids_before = mounted_row_ids(&parent);

    // Re-run the reconcile with a list that is `PartialEq`-identical.
    items.update(|v| {
        let restated = v.clone();
        *v = restated;
    });

    assert_eq!(
        renders.get(),
        3,
        "an unchanged list must not re-render a row: the ordinal keys \
         matched, so `diff_keyed` had nothing to do"
    );
    assert_eq!(
        mounted_row_ids(&parent),
        ids_before,
        "and every row kept the DOM node it already had"
    );
    assert_eq!(mounted_row_names(&parent), ["A", "A", "B"]);
}

/// Reordering an unkeyed list with repeated values **moves** rows rather
/// than rebuilding them (issue #185).
///
/// This is the property an index-primary fallback key would destroy. Keying
/// the repeat as `<debug>\u{1}2` keeps identity attached to the *value*, so
/// `[A, A, B] -> [B, A, A]` is the same key set in a new order: `diff_keyed`
/// emits moves, every node survives, nothing re-renders. Keying by index
/// would instead make every row's data differ from the row now at its
/// position, re-rendering the whole list and losing per-row state — the
/// exact failure `key:` exists to prevent.
#[test]
fn unkeyed_duplicates_survive_a_reorder_as_moves_not_re_renders() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::Cell;
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let a = TestItem {
        id: "a".into(),
        name: "A".into(),
    };
    let b = TestItem {
        id: "b".into(),
        name: "B".into(),
    };
    let items = Signal::new(vec![a.clone(), a.clone(), b.clone()]);
    let renders = Rc::new(Cell::new(0usize));

    let count = renders.clone();
    let marker = super::for_each_dom_typed_with_key_source(
        &mut scope,
        &parent,
        move || items.get(),
        |item: &TestItem| format!("{item:?}"),
        move |item: TestItem, s: &mut RenderScope| {
            count.set(count.get() + 1);
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.name);
            node
        },
        super::KeySource::Fallback,
    );
    let _ = marker;

    assert_eq!(renders.get(), 3);
    let mut ids_before = mounted_row_ids(&parent);
    assert_eq!(ids_before.len(), 3);

    items.set(vec![b, a.clone(), a]);

    assert_eq!(
        mounted_row_names(&parent),
        ["B", "A", "A"],
        "the rotation lands in the DOM"
    );
    assert_eq!(
        renders.get(),
        3,
        "a reorder is a move, not a rebuild — no row re-rendered"
    );

    let mut ids_after = mounted_row_ids(&parent);
    assert_eq!(ids_after.len(), 3, "still three rows, none dropped");
    ids_before.sort_unstable();
    ids_after.sort_unstable();
    assert_eq!(
        ids_after, ids_before,
        "the same three DOM nodes were moved, not rebuilt"
    );
}

/// A `Debug` impl that emits the ordinal separator falls back to first-wins
/// (issue #185).
///
/// [`FALLBACK_KEY_ORDINAL_SEP`] is U+0001, which no derived `Debug` can
/// produce — `escape_debug` renders it as the text `\u{1}`. A hand-written
/// impl can, though, and then a synthesized key can equal another item's
/// key. The documented consequence is not corruption: uniqueness is
/// re-checked and the leftover duplicate is dropped by the explicit-key
/// rule, so the reconcile's one-key-one-row invariant still holds.
#[test]
fn a_debug_impl_that_emits_the_separator_falls_back_to_first_wins() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use std::cell::RefCell;

    #[derive(Clone, PartialEq)]
    struct Sneaky(String);
    impl std::fmt::Debug for Sneaky {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    // `x`, `x`, and a third item whose own Debug output is already exactly
    // what the second one will be renamed to.
    let items = vec![
        Sneaky("x".into()),
        Sneaky("x".into()),
        Sneaky(format!(
            "x{}2",
            crate::for_loop::keys::FALLBACK_KEY_ORDINAL_SEP
        )),
    ];

    let marker = super::for_each_dom_typed_with_key_source(
        &mut scope,
        &parent,
        move || items.clone(),
        |item: &Sneaky| format!("{item:?}"),
        |item: Sneaky, s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.0);
            node
        },
        super::KeySource::Fallback,
    );
    let _ = marker;

    // Two rows, not three: the collision is unrepairable by ordinal, so the
    // explicit-key rule takes over. What matters is that the invariant holds
    // — one key, one mounted row — not which row lost.
    let names = mounted_row_names(&parent);
    assert_eq!(names.len(), 2, "the unrepairable collision drops one row");
    assert_eq!(names[0], "x");
}

/// Dropping the items a duplicate key rejected must not subscribe the
/// reconcile effect to whatever their `Drop` reads (issue #185 review).
///
/// `prepare_keys` runs inside the effect's tracked region, and so does the
/// drop of the whole batch at the end of the pass. A user type whose `Drop`
/// reads a signal — a handle releasing a shared counter, a guard reading
/// config — would otherwise put that signal in the reconcile's dependency
/// set, so an unrelated write to it would re-run the entire list diff. The
/// `Insert` arm already wraps `view` in `untracked` for the same reason.
#[test]
fn a_rejected_items_drop_does_not_subscribe_the_reconcile() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::Cell;
    use std::cell::RefCell;

    /// Reads `probe` on drop. `Clone`, and `PartialEq` on the key alone, so
    /// it can ride `for_each_dom_typed`'s data-comparison pass.
    #[derive(Clone)]
    struct DropReadsSignal {
        id: String,
        probe: Signal<u32>,
    }
    impl PartialEq for DropReadsSignal {
        fn eq(&self, other: &Self) -> bool {
            self.id == other.id
        }
    }
    impl Drop for DropReadsSignal {
        fn drop(&mut self) {
            // The whole point: user code, reading a signal, at drop time.
            let _ = self.probe.get();
        }
    }

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let probe = Signal::new(0u32);
    let items = vec![
        DropReadsSignal {
            id: "a".into(),
            probe,
        },
        // Rejected by `prepare_keys`, and dropped there.
        DropReadsSignal {
            id: "a".into(),
            probe,
        },
        DropReadsSignal {
            id: "b".into(),
            probe,
        },
    ];

    // Counts reconcile passes: the collection closure is called once at the
    // top of every one.
    let passes = Rc::new(Cell::new(0usize));

    let count = passes.clone();
    let marker = super::for_each_dom_typed(
        &mut scope,
        &parent,
        move || {
            count.set(count.get() + 1);
            items.clone()
        },
        |item: &DropReadsSignal| item.id.clone(),
        |item: DropReadsSignal, s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.id);
            node
        },
    );
    let _ = marker;

    assert_eq!(mounted_row_names(&parent), ["a", "b"]);
    let passes_before = passes.get();
    assert!(passes_before > 0);

    probe.set(1);

    assert_eq!(
        passes.get(),
        passes_before,
        "writing a signal that only a dropped item's `Drop` read must not \
         re-run the reconcile"
    );
}

/// The unreachable-in-release insurance path actually works (issue #185).
///
/// `prepare_keys` guarantees one `ItemState` per key and both `state.insert`
/// sites `debug_assert!` it — but a `debug_assert!` is a hard panic in dev
/// and *nothing* in release, so the release path has to leave the DOM in a
/// state someone can reason about. Issue #185 was this exact situation
/// handled badly: scope disposed, node left mounted. So `reclaim_displaced`
/// parks the whole row for the caller to tear down once its borrows are
/// released — scope first, then node (issue #356).
#[test]
fn a_displaced_item_state_is_parked_then_disposed_then_unmounted() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let mut child_scope = RenderScope::new(doc.clone(), parent.node_id());
    let node = {
        let _owner = child_scope.push_owner();
        let n = child_scope.create_element("div");
        Signal::new(0);
        n
    };
    parent.append_child(&node);
    let owner = child_scope.owner();
    assert_eq!(parent.children().len(), 1, "the row starts out mounted");

    let displaced = super::ItemState {
        node,
        item: ForItem::new("a", "A".to_string()),
        scope: Some(child_scope),
    };

    let parked = super::reclaim_displaced(displaced);

    assert!(
        owner.is_alive(),
        "its scope is still live until the caller tears the row down, so \
         disposal never runs user code under a `RefMut`"
    );
    assert_eq!(
        parent.children().len(),
        1,
        "and so is its node: it leaves after its scope, not before (#356)"
    );

    super::release_parked(vec![parked], Default::default);
    assert!(!owner.is_alive(), "tearing the row down frees its scope");
    assert_eq!(
        parent.children().len(),
        0,
        "and unmounts the row — leaving it is issue #185 itself"
    );
}

/// The dedup lives in `for_each_dom`, not in `for_each_dom_typed`, so the
/// public direct callers (`FineForBuilder::build`, and hand-built
/// `Vec<ForItem>` call sites) are covered too (issue #185).
///
/// `eq_fn: None` is the `FineForBuilder` shape — no data-comparison pass at
/// all, so this pins the initial-render site on its own.
#[test]
fn for_each_dom_deduplicates_hand_built_for_items() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let marker = super::for_each_dom(
        &mut scope,
        &parent,
        || {
            vec![
                ForItem::new("a", "A1".to_string()),
                ForItem::new("a", "A2".to_string()),
                ForItem::new("b", "B".to_string()),
            ]
        },
        |item: &ForItem, s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", item.downcast::<String>().unwrap());
            node
        },
        None,
    );
    let _ = marker;

    assert_eq!(mounted_row_names(&parent), ["A1", "B"]);
}
