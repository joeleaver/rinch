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
//! before #3275 the first seven were 8, 1, 8, 12, 13, 1 and 16 (debug build,
//! 2026-12-14), and after it 0, 0, 0, 11, 11, 0 and 14.
//!
//! #3389 took the rest to 0: `StyleProp::apply` returns before reading the
//! attribute out when it still holds what the last apply left for the same
//! declarations; `set_styles` sees that the attribute already holds every
//! value written before it merges; a component's `class:` works out the
//! whole list and writes it once, or not at all; and a re-rendering
//! component's root bindings lend their text to the write instead of
//! returning a `String` (`SiteCall::Binding`). Measured with this file on the
//! commit before #3389, rows four to twelve were 11, 11, 12, 35, 1, 31, 14
//! and 21 (12 for the component `class:` rather than 14: another binding here
//! interns the same class list first).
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
const PINNED: [(&str, usize); 12] = [
    ("attribute, Display value", 0),
    ("attribute, &'static str", 0),
    ("text child", 0),
    ("style:", 0),
    ("style shorthand", 0),
    ("class:", 0),
    ("component class:", 0),
    // Over the root's own declarations: `StyleProp`'s merge path.
    ("component style:, merged", 0),
    // A re-rendering component's root bindings (`RootBindings`).
    ("re-rendering root attribute", 0),
    ("re-rendering root style:", 0),
    ("re-rendering root class:", 0),
    ("re-rendering root shorthand", 0),
];

struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    /// Binding closure runs, so a count of 0 is known to be a run's.
    static RUNS: Cell<usize> = const { Cell::new(0) };
}

/// What each binding closure does first: subscribe to its signal, and count
/// the run.
fn read(signal: Signal<u32>) {
    RUNS.with(|n| n.set(n.get() + 1));
    signal.get();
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
    merged_style: Signal<u32>,
    root_attr: Signal<u32>,
    root_style: Signal<u32>,
    root_class: Signal<u32>,
    root_width: Signal<u32>,
}

/// A component whose root takes a caller's `class:` through the component
/// path (`add_class`/`remove_class`), not as a plain attribute.
#[component]
fn Plain(children: &[NodeHandle]) -> NodeHandle {
    rsx! { div {} }
}

/// A component root that carries declarations of its own, so a caller's
/// `style:` composes with them rather than being written verbatim.
#[component]
fn Styled(children: &[NodeHandle]) -> NodeHandle {
    rsx! { div { style: "--depth: 3; margin: 0" } }
}

/// A component with a struct prop, which a closure makes re-render: its root
/// bindings go through the site bundle (`RootBindings`).
#[component]
fn Titled(title: String, children: &[NodeHandle]) -> NodeHandle {
    rsx! { div { {title.clone()} } }
}

fn scene(__scope: &mut RenderScope, s: Signals) -> NodeHandle {
    rsx! {
        div {
            svg { viewBox: "0 0 100 100",
                // Each closure reads its signal and renders the same text.
                polyline { fill: "none", points: {move || { read(s.points); Wave(0) }} }
            }
            span { "aria-label": {move || { read(s.label); "a label long enough to intern" }} }
            p { {move || { read(s.text); Wave(1) }} }
            div { style: {move || { read(s.style); "color: red; padding: 4px" }} }
            div { w: {move || { read(s.width); "md" }} }
            div { class: {move || { read(s.class); "row selected" }} }
            Plain { class: {move || { read(s.component_class); "card raised" }} }
            Styled { style: {move || { read(s.merged_style); "color: red; padding: 4px" }} }
            Titled {
                title: {move || "a title".to_string()},
                "aria-label": {move || { read(s.root_attr); "a label long enough to intern" }},
                style: {move || { read(s.root_style); "color: red; padding: 4px" }},
                class: {move || { read(s.root_class); "card raised" }},
                w: {move || { read(s.root_width); "md" }},
            }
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
            merged_style: Signal::new(0),
            root_attr: Signal::new(0),
            root_style: Signal::new(0),
            root_class: Signal::new(0),
            root_width: Signal::new(0),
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
        let (before, runs) = (ALLOCATIONS.with(Cell::get), RUNS.with(Cell::get));
        signal.set(3);
        let n = ALLOCATIONS.with(Cell::get) - before;
        // The positive control: the binding really ran, once.
        assert_eq!(RUNS.with(Cell::get) - runs, 1, "one binding run per write");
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
        ("component style:, merged", run(s.merged_style)),
        ("re-rendering root attribute", run(s.root_attr)),
        ("re-rendering root style:", run(s.root_style)),
        ("re-rendering root class:", run(s.root_class)),
        ("re-rendering root shorthand", run(s.root_width)),
    ];
    assert_eq!(
        counts, PINNED,
        "an unchanged binding run's allocations moved; see the module docs"
    );
}
