//! Writing Markdown costs about the size of what it writes, however deep the
//! lists and quotes nest. The writer used to write each container's content
//! to a string of its own and prefix every line of it again, so a paragraph
//! 32 lists deep was copied 32 times: 1 GB allocated for 6.7 MB of Markdown
//! (100,000 lines in release), 3.5 GB 60 deep.
//!
//! This module installs the program's `#[global_allocator]`; it counts each
//! thread's allocated bytes apart, so a test sees only its own.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use rinch_editor_core::serialize::{doc_from_markdown, doc_to_markdown};
use rinch_editor_core::{Attrs, Fragment, Node, Schema};

/// The system allocator, counting the bytes each thread allocates.
struct Counting;

thread_local! {
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

fn count(bytes: usize) {
    // `try_with`: a thread being torn down still frees and allocates.
    let _ = BYTES.try_with(|n| n.set(n.get() + bytes));
}

// SAFETY: every call goes to `System` unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn node(schema: &Schema, name: &str, kids: Vec<Node>) -> Node {
    schema
        .create_node(name, Attrs::new(), Fragment::from_children(kids))
        .unwrap()
}

/// A paragraph of `lines` lines (hard breaks), inside `depth` bullet lists,
/// each an item `x` and then the next list.
fn nested_doc(schema: &Schema, lines: usize, depth: usize) -> Node {
    let mut kids = Vec::new();
    for i in 0..lines {
        if i > 0 {
            kids.push(node(schema, "hard_break", vec![]));
        }
        kids.push(schema.text("x").unwrap());
    }
    let mut block = node(schema, "paragraph", kids);
    for _ in 0..depth {
        let x = node(schema, "paragraph", vec![schema.text("x").unwrap()]);
        let item = node(schema, "list_item", vec![x, block]);
        block = node(schema, "bullet_list", vec![item]);
    }
    node(schema, "doc", vec![block])
}

/// The Markdown of `doc`, and the bytes writing it allocated.
fn write_counted(doc: &Node) -> (String, usize) {
    let before = BYTES.with(Cell::get);
    let md = doc_to_markdown(doc);
    (md, BYTES.with(Cell::get) - before)
}

#[test]
fn deep_lists_allocate_about_what_they_write() {
    let schema = Schema::starter_kit();
    let (flat_md, flat) = write_counted(&nested_doc(&schema, 2000, 0));
    let doc = nested_doc(&schema, 2000, 32);
    let (md, deep) = write_counted(&doc);
    // Every line of the paragraph is indented 64 spaces.
    assert!(
        md.contains(&format!("\n{}x\\\n", " ".repeat(64))),
        "{md:.300}"
    );
    assert_eq!(doc_from_markdown(&schema, &md).unwrap(), doc);
    // Beyond what the same paragraph costs at the top level, the output
    // string: growing by doubling, it allocates under twice its capacity,
    // which is under twice its length. The old writer allocated over 150
    // times the Markdown's length here.
    assert!(
        deep <= flat + 4 * md.len(),
        "32 lists deep: {deep} bytes allocated for {} bytes of Markdown \
         ({flat} for {} at the top level)",
        md.len(),
        flat_md.len()
    );
}
