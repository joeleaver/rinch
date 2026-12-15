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

/// Allocations of `writes` writes of `name` on a `<div>`, each a value no
/// node held before (so nothing can be shared), formatted outside the count.
fn changed_writes(name: &str, writes: usize, long: bool) -> usize {
    changed_writes_on("div", name, writes, long)
}

/// [`changed_writes`] on a `tag` element.
fn changed_writes_on(tag: &str, name: &str, writes: usize, long: bool) -> usize {
    changed_writes_with(tag, &[], name, writes, long)
}

/// [`changed_writes_on`] on an element that carries `attrs`, written before
/// the count.
fn changed_writes_with(
    tag: &str,
    attrs: &[(&str, &str)],
    name: &str,
    writes: usize,
    long: bool,
) -> usize {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let node = doc.create_element(tag);
    for (attr, value) in attrs {
        doc.set_attribute(node, attr, value);
    }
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
/// 100 writes, against 104 for short values. Until #3461, 100 of the 104 left
/// in both were `note_attribute_change`'s copy of the element's tag, one per
/// write. The 4 left are amortized growth, not a cost per write: 1000 writes
/// make 7.
#[test]
fn a_changed_attribute_value_is_stored_without_allocating() {
    let writes = 100;
    let long = changed_writes("data-path", writes, true);
    let short = changed_writes("data-n", writes, false);
    // The positive control is the count itself: a write path that no longer
    // ran would show 0, not 4.
    assert_eq!(
        (long, short),
        (4, 4),
        "allocations over {writes} changed writes (long value, short value)"
    );

    // Deciding which restyle an element-specific attribute needs copies
    // nothing either (#3461): a canvas's `width` goes through the
    // element-specific match (its natural size), which matched on the copied
    // tag. In this test, not one of its own: the counter sees every thread,
    // and tests run in parallel.
    let canvas = changed_writes_on("canvas", "width", writes, false);
    assert_eq!(
        canvas, 4,
        "allocations over {writes} changed `width` writes on a canvas"
    );

    // An `<input>`'s `value` is no dearer (#3492). Each write matches the
    // `type` (which decides the sanitizing and whether the field has a
    // selection) in place, and a text field's caret-to-end check compares
    // the old value with the new one without copying either. What is left is
    // amortized growth, as above (some grow one step less). Before #3492:
    // [104, 404, 404, 103, 104, 103] — the lowercased `type` on every write,
    // and for a text field two of them and a copy of the old value.
    let inputs = [
        (&[("type", "checkbox")][..], false),
        (&[("type", "text")][..], false),
        (&[("type", "TEXT")][..], true),
        (&[("type", "submit")][..], false),
        (&[("type", "email")][..], true),
        (&[("type", "email"), ("multiple", "")][..], false),
    ]
    .map(|(attrs, long)| changed_writes_with("input", attrs, "value", writes, long));
    assert_eq!(
        inputs,
        [4, 4, 4, 3, 4, 3],
        "allocations over {writes} changed `value` writes on an <input> (checkbox, text, \
         TEXT long, submit, email long, email multiple)"
    );
    // An `<input>` with no `type` (the Text state) and a `<textarea>` take the
    // same caret-to-end check: before #3492 each copied the old value, 104.
    let untyped = [
        changed_writes_with("input", &[], "value", writes, false),
        changed_writes_with("textarea", &[], "value", writes, false),
    ];
    assert_eq!(
        untyped,
        [4, 4],
        "allocations over {writes} changed `value` writes (untyped <input>, <textarea>)"
    );
}
