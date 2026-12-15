//! **A program of its own**: its `#[global_allocator]` counts every thread
//! of the process, so a test of another module running beside it would be in
//! its numbers.
//!
//! #3389: what a **changed** attribute value costs the document to store.
//! A reactive attribute whose text changes every run (`points` of a live
//! chart, a `title` with a count in it, a `data-*` carrying a position) writes
//! a new value each time. This measures `set_attribute` alone, on a node with
//! no stylesheet rule and nothing laid out, so the number is the attribute
//! store's and the write path's, not the restyle's.

use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;
use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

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

/// Allocations of `writes` writes of `name`, each a value no node held
/// before (so nothing can be shared), formatted outside the count.
fn changed_writes(name: &str, writes: usize, long: bool) -> usize {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let node = doc.create_element("div");
    doc.append_child(body, node);
    let mut value = String::with_capacity(64);
    let mut write = |doc: &mut RinchDocument, i: usize| {
        value.clear();
        if long {
            write!(value, "M0 0 L{i} {i} L{i} 0 Z").unwrap();
        } else {
            write!(value, "{}", i % 1000).unwrap();
        }
        let before = ALLOCATIONS.load(Relaxed);
        doc.set_attribute(node, name, &value);
        ALLOCATIONS.load(Relaxed) - before
    };
    // The first writes create the attribute and warm the write path.
    for i in 0..3 {
        write(&mut doc, 1_000_000 + i);
    }
    (0..writes).map(|i| write(&mut doc, i)).sum()
}

/// A changed value of more than seven bytes is written in place, like a
/// short one: it costs the write no more than a value that fits in the atom.
///
/// Before #3389 each long write interned a new atom: 304 allocations over the
/// 100 writes, against 104 for short values. The 104 left in both are the
/// write path's, not the store's: 100 of them are `note_attribute_change`'s
/// copy of the element's tag, one a write (#3461). Lower both numbers
/// together when that lands.
#[test]
fn a_changed_attribute_value_is_stored_without_allocating() {
    let writes = 100;
    let long = changed_writes("data-path", writes, true);
    let short = changed_writes("data-n", writes, false);
    // The positive control is the count itself: a write path that no longer
    // ran would show 0, not 104.
    assert_eq!(
        (long, short),
        (104, 104),
        "allocations over {writes} changed writes (long value, short value)"
    );
}
