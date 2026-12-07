//! Measures what styling N identical rows costs: the heap a document's first
//! style and layout pass leaves allocated, and how much of the Stylo style its
//! elements share (`RinchDocument::stylo_style_sharing`).
//!
//! Each row is the shape a tree or list view repeats:
//! `li.row > div.row-inner > (span.twisty, span.icon, span.label > text)`,
//! every row with the same
//! classes, the inner `div` with an inline `padding-left` from one of four
//! indent levels (as a tree's depth gives it), the label with an identical
//! inline style.
//!
//! ```text
//! cargo run --release -p rinch-dom --example style_rows_probe -- 1000
//! ```

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards every call to the system allocator unchanged and only
// counts the sizes it was asked for.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE.fetch_add(layout.size(), Relaxed);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            LIVE.fetch_add(layout.size(), Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Relaxed);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            LIVE.fetch_sub(layout.size(), Relaxed);
            LIVE.fetch_add(new_size, Relaxed);
        }
        p
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

const CSS: &str = "
.tree { list-style: none; margin: 0; padding: 0; font-family: sans-serif; }
.row { display: block; }
.row-inner { display: flex; align-items: center; gap: 4px; height: 24px;
    border-radius: 4px; color: rgb(30, 30, 30); font-size: 13px; }
.row-inner:hover { background: rgb(230, 230, 240); }
.twisty { width: 16px; height: 16px; color: rgb(120, 120, 120); }
.icon { width: 16px; height: 16px; border-radius: 3px; background: rgb(200, 180, 90); }
.label { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
";

fn main() {
    let rows: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1000);
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let style = doc.create_element("style");
    let sheet = doc.create_text(CSS);
    doc.append_child(style, sheet);
    doc.append_child(body, style);
    doc.resolve_layout(1280.0, 800.0);

    let before = LIVE.load(Relaxed);
    let list = doc.create_element("ul");
    doc.set_attribute(list, "class", "tree");
    for i in 0..rows {
        let li = doc.create_element("li");
        doc.set_attribute(li, "class", "row");
        let inner = doc.create_element("div");
        doc.set_attribute(inner, "class", "row-inner");
        doc.set_style(inner, "padding-left", &format!("{}px", 8 + 16 * (i % 4)));
        for class in ["twisty", "icon"] {
            let span = doc.create_element("span");
            doc.set_attribute(span, "class", class);
            doc.append_child(inner, span);
        }
        let label = doc.create_element("span");
        doc.set_attribute(label, "class", "label");
        doc.set_style(label, "min-width", "0");
        let text = doc.create_text(&format!("Note {i}"));
        doc.append_child(label, text);
        doc.append_child(inner, label);
        doc.append_child(li, inner);
        doc.append_child(list, li);
    }
    doc.append_child(body, list);
    let built = LIVE.load(Relaxed);
    doc.resolve_layout(1280.0, 800.0);
    let styled = LIVE.load(Relaxed);

    let s = doc.stylo_style_sharing();
    let c = doc.computed_style_sharing();
    println!("rows: {rows}");
    println!(
        "heap: built +{} KiB, styled and laid out +{} KiB (total +{} KiB)",
        (built - before) / 1024,
        (styled - built) / 1024,
        (styled - before) / 1024,
    );
    println!(
        "stylo: {} elements, {} ComputedValues, {} style structs, {} KiB shallow",
        s.elements,
        s.computed_values,
        s.style_structs,
        s.bytes / 1024
    );
    println!(
        "rinch ComputedStyle: {} nodes, {} styles",
        c.nodes, c.styles
    );
}
