//! A panic as the page meets one: in an event's listener.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::prelude::*;

/// Run `f`, which must panic, in a listener of an event of its own. The browser takes
/// the listener's frames away and goes on after the dispatch, so this returns.
pub fn cut(f: impl FnOnce() + 'static) {
    let returned = Rc::new(Cell::new(false));
    let end = returned.clone();
    let listener = Closure::once_into_js(move || {
        f();
        end.set(true);
    });
    let target = web_sys::EventTarget::new().unwrap();
    target
        .add_event_listener_with_callback("cut", listener.unchecked_ref())
        .unwrap();
    target
        .dispatch_event(&web_sys::Event::new("cut").unwrap())
        .unwrap();
    assert!(!returned.get(), "the closure was to panic");
}

/// Items that count how often each was dropped, and are out of order for [`Items::sort`].
/// They own no memory, so one that is dropped twice corrupts nothing.
pub struct Items(Vec<Item>);

pub struct Item(usize, Rc<RefCell<Vec<u32>>>);

impl Drop for Item {
    fn drop(&mut self) {
        self.1.borrow_mut()[self.0] += 1;
    }
}

impl Items {
    /// How many comparisons the tests cut: enough that elements are on the move.
    pub const CUTS: std::ops::Range<usize> = 1..13;

    /// The items, and how often each was dropped.
    pub fn new() -> (Self, Rc<RefCell<Vec<u32>>>) {
        let drops = Rc::new(RefCell::new(vec![0; 8]));
        let items = (0..8).map(|i| Item(i, drops.clone())).collect();
        (Self(items), drops)
    }

    /// Sort them, panicking in comparison `at`. The vector then holds an item twice for
    /// some `at`, as `sort_by` puts it right in a destructor.
    pub fn sort(&mut self, at: usize) {
        let mut calls = 0;
        self.0.sort_by(|a, b| {
            calls += 1;
            assert!(calls != at, "comparison {at} fails");
            (a.0 * 5 % 8).cmp(&(b.0 * 5 % 8))
        });
    }
}
