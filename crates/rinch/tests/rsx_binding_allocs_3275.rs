//! What a run of an `rsx!` reactive binding allocates (issue #3275), pinned
//! exactly.
//!
//! `rsx!` turns `attr: {|| expr}`, a reactive text child, `style:`, `class:`
//! and a style shorthand into effects that render the closure's value as text
//! and write it to one node. Each run used to build that text with
//! `ToString::to_string`, a fresh heap `String` dropped at the end of the run
//! (and grown several times on the way for a long value), whatever the closure
//! returned. The value is now formatted into a scratch buffer per thread
//! (`rinch_core::dom::with_formatted`).
//!
//! Each binding here reads its own signal and renders the same text on every
//! run, so the run is all a write costs: the document makes an identical
//! attribute or text write a no-op. [`PINNED`] is each binding's count;
//! before #3275 they were 8, 1, 8, 12, 13, 1 and 16 (debug build,
//! 2026-12-14). What is left is below the macro, in `StyleProp::apply`,
//! `set_styles` and `add_class`/`remove_class` (#3389).
//!
//! **When a number moves**, say so in the PR (old → new), as for the perf
//! baselines; never loosen the assertion into a bound.
//!
//! **One program of its own**: its `#[global_allocator]` counts per thread,
//! and every binding is measured inside one test.
#![cfg(all(feature = "windowing", feature = "testing"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt;

use rinch::prelude::*;
use rinch::testing::TestApp;

/// Allocations of one unchanged run of each binding in [`scene`].
const PINNED: [(&str, usize); 7] = [
    ("attribute, Display value", 0),
    ("attribute, &'static str", 0),
    ("text child", 0),
    // `StyleProp::apply` reads the attribute back and re-splits it (#3389).
    ("style:", 11),
    // `set_styles` re-serializes the inline style before its no-op check.
    ("style shorthand", 11),
    ("class:", 0),
    // Every added class is removed and added again, each a write (#3389).
    ("component class:", 14),
];

struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

/// `try_with`: a thread being torn down still allocates.
fn note() {
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: every call goes to `System` unchanged; counting touches only a
// thread-local `Cell<usize>`, which allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// A polyline's points, formatted straight from a number: the issue's own
/// example of a value with no `String` of its own.
struct Wave(u32);

impl fmt::Display for Wave {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for x in 0..100u32 {
            write!(f, "{x},{} ", 50 + ((x + self.0) % 20))?;
        }
        Ok(())
    }
}

/// One signal per binding, so a write runs exactly one effect.
#[derive(Clone, Copy)]
struct Signals {
    points: Signal<u32>,
    label: Signal<u32>,
    text: Signal<u32>,
    style: Signal<u32>,
    width: Signal<u32>,
    class: Signal<u32>,
    component_class: Signal<u32>,
}

/// A component whose root takes a caller's `class:` through the component
/// path (`add_class`/`remove_class`), not as a plain attribute.
#[component]
fn Plain(children: &[NodeHandle]) -> NodeHandle {
    rsx! { div {} }
}

fn scene(__scope: &mut RenderScope, s: Signals) -> NodeHandle {
    rsx! {
        div {
            svg { viewBox: "0 0 100 100",
                // Each closure reads its signal and renders the same text.
                polyline { fill: "none", points: {move || { s.points.get(); Wave(0) }} }
            }
            span { "aria-label": {move || { s.label.get(); "a label long enough to intern" }} }
            p { {move || { s.text.get(); Wave(1) }} }
            div { style: {move || { s.style.get(); "color: red; padding: 4px" }} }
            div { w: {move || { s.width.get(); "md" }} }
            div { class: {move || { s.class.get(); "row selected" }} }
            Plain { class: {move || { s.component_class.get(); "card raised" }} }
        }
    }
}

#[test]
fn an_unchanged_binding_run_allocates_as_pinned() {
    let signals = std::rc::Rc::new(Cell::new(None));
    let mounted = signals.clone();
    let mut app = TestApp::builder(move |scope: &mut RenderScope| {
        let s = Signals {
            points: Signal::new(0),
            label: Signal::new(0),
            text: Signal::new(0),
            style: Signal::new(0),
            width: Signal::new(0),
            class: Signal::new(0),
            component_class: Signal::new(0),
        };
        mounted.set(Some(s));
        scene(scope, s)
    })
    .size(400, 300)
    .mount();
    app.settle();
    let s = signals.get().expect("the app mounted");

    // Allocations of one write to `signal` (its effect runs inside `set`),
    // after two warm-up writes.
    let mut run = |signal: Signal<u32>| {
        signal.set(1);
        signal.set(2);
        let before = ALLOCATIONS.with(Cell::get);
        signal.set(3);
        let n = ALLOCATIONS.with(Cell::get) - before;
        app.settle();
        n
    };
    let counts = [
        ("attribute, Display value", run(s.points)),
        ("attribute, &'static str", run(s.label)),
        ("text child", run(s.text)),
        ("style:", run(s.style)),
        ("style shorthand", run(s.width)),
        ("class:", run(s.class)),
        ("component class:", run(s.component_class)),
    ];
    assert_eq!(
        counts, PINNED,
        "an unchanged binding run's allocations moved; see the module docs"
    );
}
