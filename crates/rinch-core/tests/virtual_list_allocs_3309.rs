//! **A program of its own**: its `#[global_allocator]` counts every thread
//! of the process, so a test of another module running beside it would be in
//! its numbers; its two tests take turns ([`ONE_AT_A_TIME`]).
//!
//! #3309: a `virtual_list` update whose visible keys are unchanged allocates
//! nothing of the list's own. The windowing pass keeps its buffers between
//! passes and, with the same keys, slots, start and total, touches no node.
//! With the items in a `Signal<Vec<T>>` (read through a borrow) and integer
//! keys, the pass makes no allocation at all; the closure form costs the one
//! `Vec` its closure returns.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use rinch_core::dom::traits::DomTree;
use rinch_core::dom::{NodeHandle, RenderScope, mock::MockDomDocument};
use rinch_core::{Signal, virtual_list};

struct Counting;
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every method forwards to `System` unchanged; counting touches only
// an atomic.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, s: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Relaxed);
        unsafe { System.realloc(p, l, s) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// The two tests take turns: the counter is the process's.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Allocations `f` makes.
fn allocations(f: impl FnOnce()) -> usize {
    let before = ALLOCATIONS.load(Relaxed);
    f();
    ALLOCATIONS.load(Relaxed) - before
}

fn mounted() -> (Rc<RefCell<MockDomDocument>>, RenderScope) {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let scope = RenderScope::new(doc.clone(), body);
    (doc, scope)
}

fn row(n: u64, s: &mut RenderScope, renders: &Rc<Cell<usize>>) -> NodeHandle {
    renders.set(renders.get() + 1);
    let node = s.create_element("div");
    node.set_attribute("data-n", &n.to_string());
    node
}

/// The rows' `data-n`, in the window's order.
fn shown(list: &NodeHandle) -> Vec<String> {
    let window = list.children().remove(1);
    window
        .children()
        .into_iter()
        .map(|r| r.get_attribute("data-n").unwrap_or_default())
        .collect()
}

#[test]
fn an_update_with_the_same_visible_keys_allocates_nothing() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (_doc, mut scope) = mounted();
    let items = Signal::new((0..200_u64).collect::<Vec<_>>());
    let renders = Rc::new(Cell::new(0));
    let r = renders.clone();
    let list = virtual_list(
        &mut scope,
        20.0,
        items,
        |n: &u64| *n,
        3,
        move |n, s| row(n, s, &r),
    );
    let rows = shown(&list);
    assert_eq!(rows.len(), 20, "the unlaid-out default range");
    let first = renders.get();

    // The same items, built before the count: the app's own allocation.
    let same = (0..200_u64).collect::<Vec<_>>();
    // A first update warms anything lazily made on the first re-run.
    items.set(same.clone());
    let n = allocations(|| items.set(same));
    assert_eq!(n, 0, "a pass over unchanged keys allocated {n} times");
    assert_eq!(renders.get(), first, "no row was rendered again");
    assert_eq!(shown(&list), rows, "the window still shows the same rows");

    // A changed range still reconciles: row 0 leaves, row 20 comes in.
    items.set((1..200_u64).collect());
    let rows: Vec<String> = (1..21).map(|n: u64| n.to_string()).collect();
    assert_eq!(shown(&list), rows);
    assert_eq!(renders.get(), first + 1, "only the new row was rendered");
}

#[test]
fn the_closure_form_costs_only_its_own_vec() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (_doc, mut scope) = mounted();
    let items = Signal::new((0..200_u64).collect::<Vec<_>>());
    let renders = Rc::new(Cell::new(0));
    let r = renders.clone();
    let _list = virtual_list(
        &mut scope,
        20.0,
        move || items.get(),
        |n: &u64| *n,
        3,
        move |n, s| row(n, s, &r),
    );
    let same = (0..200_u64).collect::<Vec<_>>();
    items.set(same.clone());
    let n = allocations(|| items.set(same));
    assert_eq!(n, 1, "the closure's clone of the items, and nothing else");
}
