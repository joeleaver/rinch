//! What a **changed** write of a reactive binding allocates on a styled,
//! laid-out node (issue #3527), pinned exactly.
//!
//! `rsx_binding_allocs_3275.rs` pins a run whose value is unchanged, which the
//! document makes a no-op. Here every write carries a new value, as an
//! animation or a live chart does each frame, so the document stores it,
//! invalidates, and restyles. Each row is the allocations of 100 changed
//! writes (`i` = 20..120, after 19 warm-up writes), counted inside
//! `Signal::set` only, where the binding's effect runs; `app.settle()` runs
//! between them, uncounted, and `steady_frame_allocs_3316.rs` covers a frame.
//!
//! Before #3527 (debug build, 2026-12-15) the rows were text 200,
//! `aria-label` 501, `points` 600, `width` 1503, `d` 2300 and `style:` 2300.
//! Where they went:
//!
//! - a text write copied the text into a new `String` (`TextData::set_content`
//!   now reuses the old one's room), and every write's dirty mark went into a
//!   set the frame then took and dropped (`clear_dirty_nodes` keeps it);
//! - an attribute write took an invalidation snapshot, a copy of all the
//!   element's attributes, though no selector named the attribute (it now
//!   asks the stylist first, as Gecko does);
//! - an SVG presentation attribute's hints were parsed to declarations,
//!   serialized to CSS text and parsed again (`svg_hints::hints_block` builds
//!   the block, found again by the attributes' own text); a path's data also
//!   took a `path("…")` string on the way;
//! - the targeted restyle's root list was taken each pass;
//! - `style:` copied the attribute out to compare it, split the new value into
//!   fresh strings and copied it once more (`StyleProp` now compares in place
//!   and reuses its buffers).
//!
//! What remains is needed:
//!
//! - `aria-label` and `points`: nothing. The element stores the new value in
//!   the room of the old one.
//! - `width` (3 per write) and `d` (5): the new declaration block — its
//!   declarations, the shared `Arc` the rule tree keys on, and its key in the
//!   document's table. A block is shared and immutable (the rule tree and
//!   style sharing compare it by pointer), so a new value is a new block. `d`
//!   adds Stylo's path parse: its command list and the shared slice it ends in.
//! - `style:` (6): the attribute's text, the block as for `width`, and Stylo's
//!   colour parse (it lowercases the keyword and builds the colour value).
//!   The rest of a row (1 to 3 per 100) is a table growing past its room.
//!
//! **When a number moves**, say so in the PR (old → new), as for the perf
//! baselines; never loosen the assertion into a bound.
//!
//! **One program of its own**: its `#[global_allocator]` counts per thread.
#![cfg(all(feature = "windowing", feature = "testing"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt;

use rinch::prelude::*;
use rinch::testing::TestApp;

/// Allocations of 100 changed writes of each binding in [`scene`].
const PINNED: [(&str, usize); 6] = [
    ("text child", 0),
    ("aria-label", 1),
    ("polyline points", 0),
    ("rect width", 303),
    ("path d", 500),
    ("style:", 602),
];

struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static RUNS: Cell<usize> = const { Cell::new(0) };
}

/// Read `signal` in a binding, counting the run: the positive control that
/// each write really ran its binding.
fn read(signal: Signal<u32>) -> u32 {
    RUNS.with(|n| n.set(n.get() + 1));
    signal.get()
}

fn note() {
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}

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

/// 100 points of a wave, shifted by `.0`: a long value of steady length.
struct Wave(u32);

impl fmt::Display for Wave {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for x in 0..100u32 {
            write!(f, "{x},{} ", 50 + ((x + self.0) % 20))?;
        }
        Ok(())
    }
}

struct Label(u32);

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "label {}", self.0)
    }
}

struct Path(u32);

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "M0 0 L{0} {0} L{0} 0 Z", self.0)
    }
}

struct Style(u32);

impl fmt::Display for Style {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "color: red; padding: {}px", self.0)
    }
}

#[derive(Clone, Copy)]
struct Signals {
    text: Signal<u32>,
    label: Signal<u32>,
    points: Signal<u32>,
    width: Signal<u32>,
    d: Signal<u32>,
    style: Signal<u32>,
}

fn scene(__scope: &mut RenderScope, s: Signals) -> NodeHandle {
    rsx! {
        div {
            p { class: "text", {move || Wave(read(s.text))} }
            span { class: "label", "aria-label": {move || Label(read(s.label))} }
            svg { viewBox: "0 0 100 100",
                polyline { fill: "none", points: {move || Wave(read(s.points))} }
                rect { height: "10", width: {move || read(s.width)} }
                path { d: {move || Path(read(s.d))} }
            }
            div { class: "styled", style: {move || Style(read(s.style))} }
        }
    }
}

#[test]
fn a_changed_binding_write_allocates_as_pinned() {
    let signals = std::rc::Rc::new(Cell::new(None));
    let mounted = signals.clone();
    let mut app = TestApp::builder(move |scope: &mut RenderScope| {
        let s = Signals {
            text: Signal::new(0),
            label: Signal::new(0),
            points: Signal::new(0),
            width: Signal::new(0),
            d: Signal::new(0),
            style: Signal::new(0),
        };
        mounted.set(Some(s));
        scene(scope, s)
    })
    .size(400, 300)
    .mount();
    app.settle();
    let s = signals.get().expect("the app mounted");

    let mut run = |signal: Signal<u32>| {
        for i in 1..20 {
            signal.set(i);
            app.settle();
        }
        let mut total = 0;
        for i in 20..120 {
            let (before, runs) = (ALLOCATIONS.with(Cell::get), RUNS.with(Cell::get));
            signal.set(i);
            total += ALLOCATIONS.with(Cell::get) - before;
            assert_eq!(RUNS.with(Cell::get) - runs, 1, "one binding run per write");
            app.settle();
        }
        total
    };
    let counts = [
        ("text child", run(s.text)),
        ("aria-label", run(s.label)),
        ("polyline points", run(s.points)),
        ("rect width", run(s.width)),
        ("path d", run(s.d)),
        ("style:", run(s.style)),
    ];

    // The writes landed: each node holds the last value written.
    let attr = |sel: &str, name: &str| app.attribute(app.query(sel).unwrap(), name);
    assert_eq!(app.text(app.query(".text").unwrap()), Wave(119).to_string());
    assert_eq!(attr(".label", "aria-label").as_deref(), Some("label 119"));
    assert_eq!(attr("polyline", "points"), Some(Wave(119).to_string()));
    assert_eq!(attr("rect", "width").as_deref(), Some("119"));
    assert_eq!(attr("path", "d"), Some(Path(119).to_string()));
    assert_eq!(attr(".styled", "style"), Some(Style(119).to_string()));

    assert_eq!(
        counts, PINNED,
        "a changed binding write's allocations moved; see the module docs"
    );
}
