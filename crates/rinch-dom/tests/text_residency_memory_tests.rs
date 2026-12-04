//! What the text layouts of a long scroller hold on the heap once the lines
//! paint does not draw are evicted (`rinch_dom::text_residency`), against the same
//! document with every paragraph shaped.
//!
//! **A program of its own**: its `#[global_allocator]` counts
//! every thread of the process, so a test of another module running beside it
//! would be in its numbers, and a program has one global allocator.
//!
//! One test in its own binary: the counting allocator counts every thread,
//! so nothing else may run beside it.
#![cfg(feature = "software-renderer")]

#[path = "it/support/text_residency.rs"]
mod support;

use rinch_dom::RinchDocument;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, s: usize) -> *mut u8 {
        LIVE.fetch_add(s as isize - l.size() as isize, Relaxed);
        unsafe { System.realloc(p, l, s) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// `n` paragraphs in a 200px scroller, in a 420x300 window.
fn page(n: usize) -> RinchDocument {
    let w = [
        "lorem",
        "ipsum",
        "dolor",
        "sit",
        "amet",
        "consectetur",
        "adipiscing",
    ];
    let html: String = (0..n)
        .map(|i| {
            let text: Vec<&str> = (0..40 + i % 23).map(|k| w[(i + k * 5) % w.len()]).collect();
            format!("<p>{}</p>", text.join(" "))
        })
        .collect();
    support::mount("", &format!("<div id=\"sc\">{html}</div>"))
}

fn roots(doc: &RinchDocument) -> Vec<u64> {
    doc.tree
        .nodes
        .iter()
        .filter(|(_, n)| n.text_layout.is_some())
        .map(|(id, _)| id)
        .collect()
}

/// The bytes the IFC roots' text layouts hold: what dropping them frees.
fn text_layout_bytes(doc: &mut RinchDocument) -> isize {
    let before = LIVE.load(Relaxed);
    for id in roots(doc) {
        drop(doc.tree.nodes.get_mut(id).unwrap().text_layout.take());
    }
    before - LIVE.load(Relaxed)
}

#[test]
fn a_long_scroller_holds_the_shaped_lines_of_what_paint_draws_only() {
    const N: usize = 1500;
    // Painted until what paint does not draw is evicted.
    let mut evicted = page(N);
    support::settle(&mut evicted);
    let mut shaped = page(N);
    for id in roots(&shaped) {
        rinch_dom::text_residency::ensure_shaped(&shaped.tree, id);
    }
    let resident = roots(&evicted)
        .into_iter()
        .filter(|&id| {
            let n = evicted.tree.get(id).unwrap();
            n.text_layout.as_ref().unwrap().layout.is_resident()
        })
        .count();
    let (kept, all) = (
        text_layout_bytes(&mut evicted),
        text_layout_bytes(&mut shaped),
    );
    let per_root = all / N as isize;
    // What stays is the drawn paragraphs' lines and, for each evicted one, its
    // summary, text and maps: under a fifth of the whole.
    assert!(
        kept * 5 < all,
        "{kept} bytes kept of {all} ({resident} of {N} roots shaped, {per_root} bytes a root)"
    );
    // And what each evicted root keeps is a small part of a shaped one.
    let evicted_roots = (N - resident) as isize;
    let near = resident as isize * per_root;
    assert!(
        (kept - near) / evicted_roots < per_root / 3,
        "{} bytes an evicted root, {per_root} a shaped one",
        (kept - near) / evicted_roots
    );
}
