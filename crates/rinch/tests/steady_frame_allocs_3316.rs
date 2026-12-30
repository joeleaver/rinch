//! How many times a steady frame allocates (issue #3316), pinned exactly.
//!
//! The scene is the shape of a system monitor's overview, the app the issue
//! was measured in: a dozen cards of text values, a line graph (an SVG path)
//! and a meter each, every one of them changed every frame. Its frames
//! alternate between two states, so every other frame draws exactly what the
//! frame two before it drew and does exactly the same work.
//!
//! **What it pins.** Ten such frames allocate exactly
//! [`STEADY_FRAME_ALLOCATIONS`] times each, counted on this thread (about
//! 10,419); and the live heap they leave does not grow. Before #3316 it allocated 16,494 times
//! (debug build, 2026-12-11); a glyph drawn at a whole-pixel offset built a
//! path of its own in tiny-skia, a signal write boxed its value and copied its
//! subscriber list, and text paint and layout read-back copied vectors per
//! text and per node.
//!
//! **Moves so far.** Pinned at 10,983 (first frame) on #3350's own head.
//! #3345's text-write check (#3313) landed beside it and added 131 a frame:
//! every value here changes width, so every write is checked and then laid
//! out anyway, and the check copied each text's child list, built a list of
//! answers per text, and grew three lists from empty each frame. Those now
//! read in place or keep their room, and `RINCH_PERF`'s frame line is built
//! only when it is printed: 11,114 → 10,972 (re-land of #3350, #3354).
//! A changed attribute value longer than seven bytes stopped being interned
//! on every write (#3389): each card's path data and its meter's `style`
//! change every frame, two allocations each, so 10,972 → 10,924. Each of
//! those writes also copied the element's tag to decide its restyle (#3461),
//! one allocation each: 10,924 → 10,900. A changed write on a styled node
//! (#3527) stopped copying text into a new `String` and taking an
//! invalidation snapshot no selector reads, the path data's hints stopped
//! going through CSS text and back, the meter's `style:` stopped copying and
//! splitting its value, and the frame stopped dropping its dirty-node set and
//! restyle-root list: 10,900 → 10,423. Finding the boxes over what changed
//! (#3955) grew its list push by push, and so did the list of boxes to
//! measure after the paint, which raw text joined: 8 more. Both now take
//! their room at once: 10,423 → 10,420. Raw text left the second list, as its
//! ink holds its lines (#3979): 10,420 → 10,419.
//!
//! **Most of what is left is shaping.** Every value's text is shaped again
//! each frame, several times (Taffy measures a flex item's text more than
//! once, #3313), and each parley build allocates about fourteen times. The
//! rest is the cascade and paint of what changed. `docs/internals/memory.md`
//! ("Allocations on a steady frame") has the breakdown.
//!
//! **When the number moves.** A change that allocates less lowers it: update
//! the constant and say so in the PR (old → new), as for the perf baselines.
//! One that raises it says why the frame needs the allocation. Never loosen
//! the assertion into a bound. The count is of this test's own build: the
//! fonts are bundled (Inter, set as `sans-serif`), so the host's fonts do not
//! change it.
//!
//! **One test, its own program.** The count is per thread, but the layout
//! sweep `RINCH_TREE_CHECK` turns on (CI sets it) allocates inside the frame;
//! this program turns it off before the first layout, so it measures the
//! app's frame and nothing else. Every other test still sweeps.
#![cfg(all(feature = "windowing", feature = "testing"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write as _;

use rinch::prelude::*;
use rinch::testing::TestApp;

/// Ten steady frames' allocations, after a warm-up of twenty; see the module
/// docs before changing them. They are exact and the same on every run, but
/// not the same for every frame: the two states differ by about fifteen, and
/// hash tables and buffers growing and being reused follow a longer cycle.
const STEADY_FRAME_ALLOCATIONS: [usize; 10] = [
    10419, 10422, 10415, 10417, 10419, 10422, 10419, 10418, 10414, 10422,
];

/// The system allocator, counting this thread's allocations and live bytes.
struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static LIVE: Cell<isize> = const { Cell::new(0) };
}

/// `try_with`: a thread being torn down still allocates and frees.
fn note(allocations: usize, bytes: isize) {
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + allocations));
    let _ = LIVE.try_with(|n| n.set(n.get() + bytes));
}

// SAFETY: every call goes to `System` unchanged; counting touches only
// thread-locals of `Copy` types, which allocate nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(1, layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note(0, -(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(1, new_size as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");

const CARDS: usize = 12;
const VALUES: usize = 5;
const POINTS: u64 = 60;

const CSS: &str = "
html, body { margin: 0; font-family: sans-serif; font-size: 13px; }
.grid { display: flex; flex-wrap: wrap; gap: 8px; padding: 8px; }
.card { width: 280px; border: 1px solid #ccc; border-radius: 6px; padding: 6px; }
.title { font-weight: bold; }
.row { display: flex; justify-content: space-between; }
.meter { height: 6px; background: #eee; }
.fill { height: 6px; background: #3a7; }
svg { width: 260px; height: 60px; display: block; }
";

/// One card: a title, [`VALUES`] rows of a label and a value, a graph and a
/// meter, each value written by an effect on `tick` into a buffer it keeps,
/// as an app that cares about its own allocations writes them.
fn card(scope: &mut RenderScope, i: u64, tick: Signal<u64>) -> NodeHandle {
    let card = scope.create_element("div");
    card.set_attribute("class", "card");
    let title = scope.create_element("div");
    title.set_attribute("class", "title");
    title.append_child(&scope.create_text(&format!("Card {i}")));
    card.append_child(&title);
    for v in 0..VALUES as u64 {
        let row = scope.create_element("div");
        row.set_attribute("class", "row");
        let label = scope.create_element("span");
        label.append_child(&scope.create_text(&format!("value {v}")));
        let value = scope.create_element("span");
        let text = scope.create_text("");
        value.append_child(&text);
        row.append_child(&label);
        row.append_child(&value);
        card.append_child(&row);
        let mut buffer = String::with_capacity(32);
        scope.create_effect(move || {
            let n = tick.get();
            buffer.clear();
            let _ = write!(buffer, "{}.{} MB", (n * 7 + i * 13 + v) % 1000, n % 10);
            text.set_text(&buffer);
        });
    }
    let svg = scope.create_element("svg");
    svg.set_attribute("viewBox", "0 0 260 60");
    let path = scope.create_element("path");
    path.set_attribute("fill", "none");
    path.set_attribute("stroke", "#36c");
    svg.append_child(&path);
    card.append_child(&svg);
    let mut d = String::with_capacity(POINTS as usize * 16);
    scope.create_effect(move || {
        let n = tick.get();
        d.clear();
        for p in 0..POINTS {
            let y = ((n + p) * 37 + i * 11) % 50 + 5;
            let _ = write!(d, "{}{} {}", if p == 0 { 'M' } else { 'L' }, p * 4, y);
        }
        path.set_attribute("d", &d);
    });
    let meter = scope.create_element("div");
    meter.set_attribute("class", "meter");
    let fill = scope.create_element("div");
    fill.set_attribute("class", "fill");
    meter.append_child(&fill);
    card.append_child(&meter);
    let mut width = String::with_capacity(16);
    scope.create_effect(move || {
        let n = tick.get();
        width.clear();
        let _ = write!(width, "{}%", (n * 3 + i) % 100);
        fill.set_style("width", &width);
    });
    card
}

#[test]
fn a_steady_frame_allocates_as_pinned_and_keeps_no_more_heap() {
    // SAFETY: the only test of this program, and nothing has started a
    // thread that reads the environment yet (no app is mounted).
    unsafe { std::env::remove_var("RINCH_TREE_CHECK") };

    let tick = std::rc::Rc::new(Cell::new(None));
    let mounted = tick.clone();
    let mut app = TestApp::builder(move |scope: &mut RenderScope| {
        let tick = Signal::new(0_u64);
        mounted.set(Some(tick));
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        style.append_child(&scope.create_text(CSS));
        root.append_child(&style);
        let grid = scope.create_element("div");
        grid.set_attribute("class", "grid");
        for i in 0..CARDS as u64 {
            grid.append_child(&card(scope, i, tick));
        }
        root.append_child(&grid);
        root
    })
    .size(1180, 1060)
    .fonts(&[AppFont::sans_serif(INTER)])
    .mount();
    app.settle();
    let tick = tick.get().expect("the app mounted");

    // A frame in state `n % 2`: every value, graph and meter changes.
    let mut frame = |n: u64| {
        let before = ALLOCATIONS.with(Cell::get);
        tick.set(n % 2 + 1);
        app.settle();
        (ALLOCATIONS.with(Cell::get) - before, LIVE.with(Cell::get))
    };
    // Warm up: caches fill, buffers reach their sizes.
    for n in 0..20 {
        frame(n);
    }
    let counts: Vec<(usize, isize)> = (20..20 + STEADY_FRAME_ALLOCATIONS.len() as u64)
        .map(&mut frame)
        .collect();
    let allocations: Vec<usize> = counts.iter().map(|&(a, _)| a).collect();
    let live: Vec<isize> = counts.iter().map(|&(_, l)| l).collect();

    // The heap the frames keep does not grow: the second half of the frames
    // spans exactly the live bytes the first half did. (It is not the same
    // from one frame to the next, nor every other frame: hash tables' and
    // buffers' sizes follow a longer cycle, a hundred bytes or so.)
    let (first, second) = live.split_at(live.len() / 2);
    let span = |half: &[isize]| (*half.iter().min().unwrap(), *half.iter().max().unwrap());
    assert_eq!(
        span(second),
        span(first),
        "the live heap moved between the first and second half of the steady          frames (live bytes after each frame: {live:?})"
    );
    assert_eq!(
        allocations, STEADY_FRAME_ALLOCATIONS,
        "the steady frames' allocations moved; see the module docs"
    );
}
