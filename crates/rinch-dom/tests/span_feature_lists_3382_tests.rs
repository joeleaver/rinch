//! **A program of its own**: its `#[global_allocator]` counts every thread
//! of the process, so a test of another module running beside it would be in
//! its numbers.
//!
//! #3382: an inline element's OpenType feature and variation lists reach
//! parley borrowed from its computed style. `FontSettings::span_props` used
//! to copy each non-empty list (`Cow::Owned(list.to_vec())`) for every span
//! that had one, on every inline build, an allocation no perf counter sees.
//! Here a paragraph's text is changed, which builds its inline layout again,
//! once with `n` spans that turn features and an axis on and once with `n`
//! spans at `normal`: what the featured spans cost on top must not grow with
//! their number. Before the fix 100 more featured spans cost 400 more
//! allocations a relayout (each span's two lists, copied on each of the
//! relayout's two inline builds); now they cost none.

use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;
use std::alloc::{GlobalAlloc, Layout, System};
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

const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");

/// Allocations of the relayout after a text change in a paragraph of `n`
/// spans styled `span_style`.
fn rebuild_allocations(n: usize, span_style: &str) -> usize {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(INTER)),
        Some(FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    doc.load_css(&format!(
        // One line whatever the digits' widths, so the featured and plain
        // paragraphs differ in their spans' styles and in nothing else.
        "body {{ margin: 0; font: 16px/20px ProbeFace; white-space: nowrap; }} \
         span {{ {span_style} }}"
    ));
    let body = doc.body();
    let spans: String = (0..n).map(|i| format!("<span>{i} </span>")).collect();
    doc.set_inner_html(body, &format!("<p><b id=t>0</b> {spans}</p>"));
    doc.resolve_layout(800.0, 600.0);
    let b = doc.tree.get(body.0).unwrap().children[0];
    let b = doc.tree.get(b).unwrap().children[0];
    let text = doc.tree.get(b).unwrap().children[0];
    // Warm every cache a first change fills, then count a second one.
    doc.set_text_content(rinch_core::dom::NodeId(text), "1");
    doc.resolve_layout(800.0, 600.0);
    doc.set_text_content(rinch_core::dom::NodeId(text), "2");
    let before = ALLOCATIONS.load(Relaxed);
    doc.resolve_layout(800.0, 600.0);
    ALLOCATIONS.load(Relaxed) - before
}

/// What `n` featured spans cost on top of `n` plain ones, per rebuild.
fn featured_extra(n: usize) -> isize {
    let featured = rebuild_allocations(
        n,
        "font-variant-numeric: tabular-nums slashed-zero; font-variation-settings: \"wght\" 500",
    );
    let plain = rebuild_allocations(n, "font-variant-numeric: normal");
    featured as isize - plain as isize
}

#[test]
fn featured_spans_cost_no_allocation_each_per_inline_build() {
    let few = featured_extra(100);
    let many = featured_extra(200);
    assert_eq!(
        many - few,
        0,
        "100 more featured spans cost {} more allocations a build ({few} at 100 spans, {many} at 200)",
        many - few
    );
}
