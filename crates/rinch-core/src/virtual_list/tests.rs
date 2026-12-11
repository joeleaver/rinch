use crate::dom::traits::DomTree;
use crate::dom::{NodeHandle, RenderScope, mock::MockDomDocument};
use crate::reactive::{Owner, Signal, current_owner};
use std::cell::RefCell;
use std::rc::Rc;

/// Each virtualized row is attributed to its own child scope, so scrolling a
/// row out of the window takes its resources with it (issue #141).
#[test]
fn a_virtualized_row_is_attributed_to_its_own_child_scope() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let items = Signal::new(vec![1u32, 2, 3]);
    let seen: Rc<RefCell<Vec<Option<Owner>>>> = Rc::new(RefCell::new(Vec::new()));

    let log = seen.clone();
    let list = super::virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |item: &u32| *item,
        1,
        move |item: u32, s: &mut RenderScope| {
            log.borrow_mut().push(current_owner());
            Signal::new(item);
            s.create_element("div")
        },
    );
    let _ = list;

    let seen = seen.borrow();
    assert!(!seen.is_empty(), "at least one row rendered");

    for (i, owner) in seen.iter().enumerate() {
        let owner = owner
            .clone()
            .unwrap_or_else(|| panic!("row {i} had no owner"));
        assert_ne!(
            owner,
            scope.owner(),
            "row {i} must not be attributed to the list's own scope"
        );
        assert_eq!(
            owner.owned_counts().map(|c| c.signals),
            Some(1),
            "row {i} owns the signal its view created"
        );
    }
    assert_eq!(
        scope.owned_counts().signals,
        0,
        "no row signal leaked into the parent scope"
    );
}

/// One key, one row — the virtual list must not render a repeated key twice
/// (issue #185).
///
/// `new_keys` kept duplicates while `new_items_by_key` collapsed them, so the
/// "render the keys that are new" loop rendered the same key once per
/// occurrence. The second render's `state.insert` displaced the first
/// `RenderedItem` and dropped it **inline, under the `rendered` `RefMut`** —
/// disposing a live scope, and so running user cleanups, exactly where this
/// module parks scopes to avoid doing so. The re-append loop then appended
/// the one surviving node once per occurrence.
#[test]
fn a_virtual_list_renders_one_row_per_key() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let items = Signal::new(vec![
        (1u32, "A1".to_string()),
        (1u32, "A2".to_string()),
        (2u32, "B".to_string()),
    ]);
    #[allow(clippy::type_complexity)]
    let seen: Rc<RefCell<Vec<(String, Option<Owner>)>>> = Rc::new(RefCell::new(Vec::new()));

    let log = seen.clone();
    let list = super::virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |item: &(u32, String)| item.0,
        1,
        move |item: (u32, String), s: &mut RenderScope| {
            log.borrow_mut().push((item.1.clone(), current_owner()));
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.1);
            node
        },
    );

    // container -> [spacer, window]; the rows live in the window.
    let window = list.children().remove(1);
    assert_eq!(
        row_names(&window),
        ["A1", "B"],
        "one row per key, first occurrence wins"
    );

    let seen = seen.borrow();
    let rendered: Vec<&str> = seen.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(rendered, ["A1", "B"], "the repeated key is never rendered");
    for (name, owner) in seen.iter() {
        let owner = owner
            .clone()
            .unwrap_or_else(|| panic!("{name} ran with no owner"));
        assert!(
            owner.is_alive(),
            "{name}'s scope must still be live while its row is mounted"
        );
    }
}

/// The `data-name` of every real row in the window, in order — gap fillers
/// (`rinch-vlist__gap`) excluded.
fn row_names(window: &crate::dom::NodeHandle) -> Vec<String> {
    window
        .children()
        .into_iter()
        .filter(|n| n.get_attribute("class").as_deref() != Some("rinch-vlist__gap"))
        .map(|row| row.get_attribute("data-name").unwrap_or_default())
        .collect()
}

/// A duplicate key costs a row, but it must not cost the row's **slot**
/// (issue #185).
///
/// Rows flow contiguously inside a window positioned at
/// `start * item_height`, so slot N of the visible range has to be the Nth
/// `item_height` of the window. Simply skipping the duplicate compacted the
/// list: every row after the drop painted one `item_height` too high and the
/// range ended one row short of the viewport, leaving a blank strip at the
/// bottom. A filler of exactly the missing height holds the slot open.
#[test]
fn a_dropped_duplicate_key_holds_its_slot_open() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let items = Signal::new(vec![
        (1u32, "A1".to_string()),
        (1u32, "A2".to_string()),
        (2u32, "B".to_string()),
    ]);

    let list = super::virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |item: &(u32, String)| item.0,
        1,
        |item: (u32, String), s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.1);
            node
        },
    );

    let window = list.children().remove(1);
    let children = window.children();
    assert_eq!(children.len(), 3, "two rows plus one filler for the hole");
    assert_eq!(
        children[0].get_attribute("data-name").as_deref(),
        Some("A1")
    );
    assert_eq!(
        children[1].get_attribute("class").as_deref(),
        Some("rinch-vlist__gap"),
        "slot 1 belongs to the dropped duplicate and is held open"
    );
    assert_eq!(
        children[1].get_attribute("style").as_deref(),
        Some("height:20px"),
        "exactly one item_height, so B stays at its own y"
    );
    assert_eq!(children[2].get_attribute("data-name").as_deref(), Some("B"));

    // And the filler is not permanent furniture: once the keys are unique
    // again it is unmounted, not left sitting in the window.
    items.set(vec![
        (1u32, "A1".to_string()),
        (3u32, "C".to_string()),
        (2u32, "B".to_string()),
    ]);
    let children = window.children();
    assert_eq!(
        children.len(),
        3,
        "three unique keys, three rows, no filler left behind"
    );
    assert_eq!(row_names(&window), ["A1", "C", "B"]);
}

/// A hole that comes back gets a *live* filler, not the discarded one the
/// last hole used (issues #184, #719).
///
/// Fillers are pooled across passes, and an unused one is `drain`ed out of
/// the pool and **discarded** at the end of a pass — which is what lets the
/// browser backend release the DOM node it was pinning, and which retires
/// the id. So a pool that kept the handle would hand back something that can
/// no longer be appended or styled, and the hole would silently collapse.
#[test]
fn a_filler_is_not_reused_after_it_has_been_unmounted() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let dup = vec![
        (1u32, "A1".to_string()),
        (1u32, "A2".to_string()),
        (2u32, "B".to_string()),
    ];
    let items = Signal::new(dup.clone());

    let list = super::virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |item: &(u32, String)| item.0,
        1,
        |item: (u32, String), s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.1);
            node
        },
    );
    let window = list.children().remove(1);

    // Pass 2: unique keys, so the filler from pass 1 is drained and discarded.
    items.set(vec![
        (1u32, "A1".to_string()),
        (3u32, "C".to_string()),
        (2u32, "B".to_string()),
    ]);

    // Pass 3: the duplicate is back, so the hole needs a filler again.
    items.set(dup);

    let children = window.children();
    assert_eq!(
        children.len(),
        3,
        "the hole must be filled again, by a live node"
    );
    assert_eq!(
        children[1].get_attribute("class").as_deref(),
        Some("rinch-vlist__gap"),
        "#184: slot 1 is held open by a fresh filler, not a discarded handle"
    );
    assert_eq!(
        children[1].get_attribute("style").as_deref(),
        Some("height:20px"),
        "#184: a discarded handle would swallow the style write too"
    );
    assert_eq!(row_names(&window), ["A1", "B"]);
}

/// A spacer drained out of the pool is **discarded**, not merely removed
/// (issue #719) — the browser backend can only release it if the helper says
/// so, and a virtual list is an unbounded churn source by construction.
///
/// The mock retires a discarded subtree and keeps a removed one, so the two
/// verbs are distinguishable on the host: `tag_name` answers `None` only for
/// the discard. `a_filler_is_not_reused_after_it_has_been_unmounted` above
/// cannot tell them apart — it passes either way, because `drain` is what
/// keeps the stale handle out of the pool.
#[test]
fn a_drained_spacer_is_discarded() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let items = Signal::new(vec![
        (1u32, "A1".to_string()),
        (1u32, "A2".to_string()),
        (2u32, "B".to_string()),
    ]);
    let list = super::virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |item: &(u32, String)| item.0,
        1,
        |item: (u32, String), s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.1);
            node
        },
    );
    let window = list.children().remove(1);
    let spacer = window.children().remove(1);
    assert_eq!(
        spacer.get_attribute("class").as_deref(),
        Some("rinch-vlist__gap"),
        "precondition: the duplicate left a hole filled by a spacer"
    );

    // Unique keys: no hole, so the spacer is drained out of the pool.
    items.set(vec![
        (1u32, "A1".to_string()),
        (3u32, "C".to_string()),
        (2u32, "B".to_string()),
    ]);

    assert_eq!(
        doc.borrow().tag_name(spacer.node_id()),
        None,
        "#719: a drained spacer must be discarded, so the backend can release it"
    );
}

/// A row scrolled out of the range is discarded too: its whole `ItemState`
/// leaves `rendered`, so scrolling back renders it afresh (issue #719).
#[test]
fn a_row_that_leaves_the_range_is_discarded() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let items = Signal::new(vec![(1u32, "A".to_string()), (2u32, "B".to_string())]);
    let built: Rc<RefCell<Vec<NodeHandle>>> = Rc::new(RefCell::new(Vec::new()));
    let seen = built.clone();
    super::virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |item: &(u32, String)| item.0,
        1,
        move |item: (u32, String), s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.1);
            seen.borrow_mut().push(node.clone());
            node
        },
    );
    assert_eq!(built.borrow().len(), 2, "precondition: both rows rendered");
    let doomed = built.borrow()[1].clone();

    // Drop the second key entirely, so its row leaves the rendered set.
    items.set(vec![(1u32, "A".to_string())]);

    assert_eq!(
        doc.borrow().tag_name(doomed.node_id()),
        None,
        "#719: a row that leaves the range must be discarded"
    );
}

/// A duplicate-free list allocates no filler at all — the common case pays
/// nothing for the repair above (issue #185).
#[test]
fn a_list_with_unique_keys_mounts_no_filler() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let items = Signal::new(vec![(1u32, "A".to_string()), (2u32, "B".to_string())]);
    let list = super::virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |item: &(u32, String)| item.0,
        1,
        |item: (u32, String), s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.1);
            node
        },
    );

    let window = list.children().remove(1);
    assert_eq!(window.children().len(), 2);
    assert_eq!(row_names(&window), ["A", "B"]);
}

/// A signal a row's view reads while rendering must not subscribe the
/// windowing effect (issue #345).
///
/// The row render runs inside the windowing effect, so without `untracked`
/// every such read joins the effect's dependency set and a write to it
/// re-runs the whole windowing pass — recomputing the range, re-diffing the
/// keys, re-appending the window — where the fixed cost should be the one
/// row's own reactive bindings. The DOM ends up identical either way, so
/// the assertion counts passes (via the items closure, called once at the
/// top of every pass), not final state.
#[test]
fn a_signal_a_row_reads_while_rendering_does_not_subscribe_the_windowing_effect() {
    use std::cell::Cell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    // Read by every row during render — the "selected id" shape from the
    // issue. Deliberately read bare (not via a `{|| expr}` effect): the
    // bare read is what would leak into the windowing effect.
    let selected = Signal::new(0u32);

    // Counts windowing passes: the items closure runs once per pass.
    let passes = Rc::new(Cell::new(0usize));
    // Counts row renders, to prove rows actually rendered (and so actually
    // read `selected`) before the write under test.
    let row_renders = Rc::new(Cell::new(0usize));

    let items = Signal::new(vec![1u32, 2, 3]);
    let count = passes.clone();
    let rows = row_renders.clone();
    let list = super::virtual_list(
        &mut scope,
        20.0,
        move || {
            count.set(count.get() + 1);
            items.get()
        },
        |item: &u32| *item,
        1,
        move |item: u32, s: &mut RenderScope| {
            rows.set(rows.get() + 1);
            let node = s.create_element("div");
            let styled = if selected.get() == item { "sel" } else { "row" };
            node.set_attribute("data-name", styled);
            node
        },
    );
    let _ = list;

    assert!(
        row_renders.get() > 0,
        "rows rendered, so `selected` was read"
    );
    let passes_before = passes.get();
    assert!(passes_before > 0);

    selected.set(2);

    assert_eq!(
        passes.get(),
        passes_before,
        "writing a signal only row views read must not re-run the windowing pass"
    );
    assert_eq!(
        row_renders.get(),
        3,
        "and must not re-render the rows either"
    );

    // Positive control: the counter can tell a re-run apart from silence —
    // a write the windowing effect legitimately tracks does re-run it.
    items.update(|v| v.push(4));
    assert_eq!(
        passes.get(),
        passes_before + 1,
        "a write to the item list still re-runs the windowing pass"
    );
}

/// Dropping the pass's item collection runs user `Drop` code, and a `Drop`
/// impl that reads a signal must not subscribe the windowing effect
/// (issue #345, matching `for_each_dom`'s reconcile tail).
///
/// Every pass clones the whole collection out of the items closure and
/// drops it at the end of the pass, so a tracked drop would subscribe the
/// effect on the very first pass.
#[test]
fn an_items_drop_that_reads_a_signal_does_not_subscribe_the_windowing_effect() {
    use std::cell::Cell;

    /// Reads `probe` on drop. `PartialEq` on the key alone, so the value
    /// can ride the windowing diff.
    #[derive(Clone)]
    struct DropReadsSignal {
        id: u32,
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

    let probe = Signal::new(0u32);
    let items = vec![
        DropReadsSignal { id: 1, probe },
        DropReadsSignal { id: 2, probe },
    ];

    let passes = Rc::new(Cell::new(0usize));
    let count = passes.clone();
    let list = super::virtual_list(
        &mut scope,
        20.0,
        move || {
            count.set(count.get() + 1);
            items.clone()
        },
        |item: &DropReadsSignal| item.id,
        1,
        |item: DropReadsSignal, s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.id.to_string());
            node
        },
    );

    let window = list.children().remove(1);
    assert_eq!(row_names(&window), ["1", "2"]);
    let passes_before = passes.get();
    assert!(passes_before > 0);

    probe.set(1);

    assert_eq!(
        passes.get(),
        passes_before,
        "writing a signal only the items' `Drop` read must not re-run the windowing pass"
    );
}

/// A doomed row's cleanup that reads a signal must not subscribe the
/// windowing effect (issue #494) — the disposal counterpart of the
/// untracked row render and item drop above (issue #345).
#[test]
fn a_doomed_rows_cleanup_that_reads_a_signal_does_not_subscribe_the_windowing_effect() {
    use std::cell::Cell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let items = Signal::new(vec![1u32, 2, 3]);
    let probe = Signal::new(0u32);
    let passes = Rc::new(Cell::new(0usize));

    let count = passes.clone();
    let list = super::virtual_list(
        &mut scope,
        20.0,
        move || {
            count.set(count.get() + 1);
            items.get()
        },
        |item: &u32| *item,
        1,
        move |item: u32, s: &mut RenderScope| {
            // Registered against the row's own scope, read by the disposal
            // fixpoint when the row leaves the window.
            crate::reactive::on_cleanup(move || {
                let _ = probe.get();
            });
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.to_string());
            node
        },
    );
    let _ = list;

    items.update(|v| v.retain(|&i| i != 2)); // dooms row 2, running its cleanup
    let passes_before = passes.get();

    probe.set(1);
    assert_eq!(
        passes.get(),
        passes_before,
        "a write to a signal only a doomed row's cleanup read must not re-run the windowing pass"
    );

    // Positive control: a write the windowing effect legitimately tracks.
    items.update(|v| v.push(4));
    assert_eq!(passes.get(), passes_before + 1);
}

/// A row that leaves the range has its cleanup run while its node is still
/// the live, mounted row (issue #356).
///
/// The windowing pass used to `discard` the row as it walked `to_remove`
/// and dispose its scope at the end of the pass, so the cleanup ran against
/// a retired node — `None` for every read on `rinch-web` and the mock alike.
/// The departing row is the middle one, with a sibling on each side.
#[test]
fn a_departing_rows_cleanup_sees_its_own_live_node() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let items = Signal::new(vec![
        (1u32, "A".to_string()),
        (2u32, "B".to_string()),
        (3u32, "C".to_string()),
    ]);
    type Sight = Rc<RefCell<Vec<(Option<String>, bool)>>>;
    let sight: Sight = Rc::new(RefCell::new(Vec::new()));
    let log = sight.clone();
    super::virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |item: &(u32, String)| item.0,
        1,
        move |item: (u32, String), s: &mut RenderScope| {
            let node = s.create_element("div");
            node.set_attribute("data-name", &item.1);
            let (me, log) = (node.clone(), log.clone());
            crate::reactive::on_cleanup(move || {
                log.borrow_mut()
                    .push((me.get_attribute("data-name"), me.parent_node().is_some()));
            });
            node
        },
    );

    items.set(vec![(1u32, "A".to_string()), (3u32, "C".to_string())]);

    assert_eq!(
        *sight.borrow(),
        vec![(Some("B".to_string()), true)],
        "#356: the cleanup must run before its row is discarded or detached"
    );
}

/// The parked release leaves a node the same pass put back (issue #356):
/// a memoising `view` handing the departing key's node to an arriving one.
/// The re-append has already placed it by the time the release runs.
#[test]
fn a_parked_release_leaves_a_node_the_same_pass_reused() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    // Built outside every row scope, so a row only hands it back (#719).
    let shared = scope.create_element("section");
    shared.set_attribute("data-name", "shared");

    let items = Signal::new(vec![1u32, 2]);
    let cached = shared.clone();
    super::virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |n: &u32| *n,
        1,
        move |n: u32, s: &mut RenderScope| {
            if n >= 2 {
                cached.clone()
            } else {
                let row = s.create_element("div");
                row.set_attribute("data-name", &n.to_string());
                row
            }
        },
    );
    let window = shared
        .parent_node()
        .expect("precondition: the shared row is mounted");

    items.set(vec![1u32, 3]);

    assert_eq!(
        row_names(&window),
        vec!["1".to_string(), "shared".to_string()],
        "#356: the release parked for key 2 must not detach the node key 3 now shows"
    );
}
