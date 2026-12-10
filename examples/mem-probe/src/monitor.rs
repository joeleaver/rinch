//! The `monitor` scene: a system monitor's window, the shape of an app that
//! stays open all day (rinchmon, the memory study of 2026-12-10).
//!
//! Twenty inline-SVG graphs in a 4x5 grid, each `preserveAspectRatio="none"`
//! with gridlines and lines drawn `vector-effect: non-scaling-stroke`. Half
//! of them draw a `<path>` line over a filled band (the way rinchmon draws
//! its series), half a `<polyline>`. Each step is one second of the monitor:
//! every graph takes a new point into a ring of [`HISTORY`] points, which
//! fills over the first [`HISTORY`] steps and then scrolls, and the labels
//! (each graph's reading, the header's clock and totals) change. Only the
//! `d` / `points` attributes and the labels' text are reactive.
//!
//! A step is one tick of the probe's `--period`, 1000 ms by default for this
//! scene: `--period 20` fills the history in seconds.

use rinch::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write as _;

/// Points a graph keeps: the history fills in this many steps.
pub const HISTORY: usize = 300;
/// The graphs' last x coordinate, `HISTORY - 1`, for the grid lines.
const X_END: &str = "299";
const _: () = assert!(HISTORY == 300, "X_END is HISTORY - 1");
/// Graphs in the window.
pub const GRAPHS: usize = 20;
/// Steps a run takes: the history fills, then scrolls twice its length.
pub const STEPS: usize = 3 * HISTORY;
/// The viewBox's height: values are percentages.
const TOP: f32 = 100.0;

thread_local! {
    /// What changed: read by every reactive attribute and label.
    static TICK: Cell<Option<Signal<u64>>> = const { Cell::new(None) };
    /// Each graph's history, oldest first.
    static RINGS: RefCell<Vec<VecDeque<f32>>> = const { RefCell::new(Vec::new()) };
}

/// Builds the window's document.
pub fn build(__scope: &mut RenderScope) -> NodeHandle {
    let tick = Signal::new(0u64);
    TICK.with(|t| t.set(Some(tick)));
    RINGS.with(|r| *r.borrow_mut() = vec![VecDeque::with_capacity(HISTORY); GRAPHS]);
    let cards: Vec<NodeHandle> = (0..GRAPHS).map(|g| graph(__scope, g, tick)).collect();
    let grid = __scope.create_element("div");
    grid.set_attribute(
        "style",
        "flex: 1; display: grid; grid-template-columns: repeat(4, 1fr); \
         grid-template-rows: repeat(5, 1fr); gap: 8px; min-height: 0;",
    );
    for card in &cards {
        grid.append_child(card);
    }
    let root = rsx! {
        div {
            style: "height: 100vh; display: flex; flex-direction: column; gap: 8px; \
                    padding: 8px; box-sizing: border-box; background: #f4f5f7; color: #1d2025; \
                    font-family: sans-serif; font-size: 12px;",
            div {
                style: "display: flex; gap: 24px; font-size: 13px;",
                span { style: "font-weight: bold;", "mem-probe monitor" }
                span { {move || clock(tick.get())} }
                span { {move || format!("load {:.2}", total(tick.get()) / 400.0)} }
                span { {move || format!("{} processes", 300 + (tick.get() * 7) % 41)} }
                span { {move || format!("{:.1} GiB in use", 8.0 + total(tick.get()) / 250.0)} }
            }
        }
    };
    root.append_child(&grid);
    root
}

/// Takes step `i`: one second of the monitor.
pub fn step(i: usize) {
    RINGS.with(|r| {
        for (g, ring) in r.borrow_mut().iter_mut().enumerate() {
            if ring.len() == HISTORY {
                ring.pop_front();
            }
            ring.push_back(value(g, i));
        }
    });
    if let Some(tick) = TICK.with(Cell::get) {
        tick.set(i as u64 + 1);
    }
}

/// One graph's card: its title and reading, then the plot.
fn graph(__scope: &mut RenderScope, g: usize, tick: Signal<u64>) -> NodeHandle {
    let colour = COLOURS[g % COLOURS.len()];
    let title = format!("{} {}", NAMES[g % NAMES.len()], g / NAMES.len());
    let view_box = format!("0 0 {} {TOP}", HISTORY - 1);
    let plot = if g.is_multiple_of(2) {
        rsx! {
            svg {
                viewBox: {view_box.clone()},
                preserveAspectRatio: "none",
                style: "flex: 1; width: 100%; min-height: 0;",
                line { x1: "0", x2: {X_END}, y1: "25", y2: "25", stroke: "#d6d9de", stroke-width: "1", vector-effect: "non-scaling-stroke" }
                line { x1: "0", x2: {X_END}, y1: "50", y2: "50", stroke: "#d6d9de", stroke-width: "1", vector-effect: "non-scaling-stroke" }
                line { x1: "0", x2: {X_END}, y1: "75", y2: "75", stroke: "#d6d9de", stroke-width: "1", vector-effect: "non-scaling-stroke" }
                path {
                    fill: colour,
                    fill-opacity: "0.25",
                    stroke: "none",
                    d: {move || { tick.get(); path(g, true) }},
                }
                path {
                    fill: "none",
                    stroke: colour,
                    stroke-width: "1.5",
                    stroke-linejoin: "round",
                    stroke-linecap: "round",
                    vector-effect: "non-scaling-stroke",
                    d: {move || { tick.get(); path(g, false) }},
                }
            }
        }
    } else {
        rsx! {
            svg {
                viewBox: {view_box.clone()},
                preserveAspectRatio: "none",
                style: "flex: 1; width: 100%; min-height: 0;",
                line { x1: "0", x2: {X_END}, y1: "25", y2: "25", stroke: "#d6d9de", stroke-width: "1", vector-effect: "non-scaling-stroke" }
                line { x1: "0", x2: {X_END}, y1: "50", y2: "50", stroke: "#d6d9de", stroke-width: "1", vector-effect: "non-scaling-stroke" }
                line { x1: "0", x2: {X_END}, y1: "75", y2: "75", stroke: "#d6d9de", stroke-width: "1", vector-effect: "non-scaling-stroke" }
                polyline {
                    fill: "none",
                    stroke: colour,
                    stroke-width: "1.5",
                    stroke-linejoin: "round",
                    vector-effect: "non-scaling-stroke",
                    points: {move || { tick.get(); points(g) }},
                }
            }
        }
    };
    let card = rsx! {
        div {
            style: "display: flex; flex-direction: column; gap: 4px; padding: 6px 8px; \
                    background: #ffffff; border: 1px solid #dde0e4; border-radius: 6px; min-height: 0;",
            div {
                style: "display: flex; justify-content: space-between;",
                span { style: "font-weight: 600;", {title.clone()} }
                span { style: "font-variant-numeric: tabular-nums;", {move || { tick.get(); reading(g) }} }
            }
        }
    };
    card.append_child(&plot);
    card
}

/// The x of history slot `k` of `len`: the newest point is at the right
/// edge, so a history that is not full yet starts part way across.
fn x(k: usize, len: usize) -> usize {
    HISTORY - len + k
}

/// Graph `g`'s line as a path, or the band under it (closed at the bottom).
fn path(g: usize, band: bool) -> String {
    RINGS.with(|r| {
        let rings = r.borrow();
        let ring = &rings[g];
        let mut d = String::with_capacity(ring.len() * 12);
        for (k, v) in ring.iter().enumerate() {
            let op = if k == 0 { 'M' } else { 'L' };
            let _ = write!(d, "{op}{} {:.1}", x(k, ring.len()), TOP - v);
        }
        if band && !ring.is_empty() {
            let _ = write!(d, "L{} {TOP}L{} {TOP}Z", HISTORY - 1, x(0, ring.len()));
        }
        d
    })
}

/// Graph `g`'s line as a polyline's `points`.
fn points(g: usize) -> String {
    RINGS.with(|r| {
        let rings = r.borrow();
        let ring = &rings[g];
        let mut p = String::with_capacity(ring.len() * 10);
        for (k, v) in ring.iter().enumerate() {
            let _ = write!(p, "{},{:.1} ", x(k, ring.len()), TOP - v);
        }
        p
    })
}

/// Graph `g`'s newest value as its label shows it.
fn reading(g: usize) -> String {
    RINGS.with(|r| match r.borrow()[g].back() {
        Some(v) => format!("{v:.1} %"),
        None => "–".to_string(),
    })
}

/// The sum of every graph's newest value (the header's totals).
fn total(_tick: u64) -> f32 {
    RINGS.with(|r| r.borrow().iter().filter_map(|ring| ring.back()).sum())
}

/// The header's clock: the steps as an uptime.
fn clock(tick: u64) -> String {
    format!(
        "up {:02}:{:02}:{:02}",
        tick / 3600,
        (tick / 60) % 60,
        tick % 60
    )
}

/// Graph `g`'s value at step `i`: a deterministic walk between 0 and 100,
/// with a slow wave and per-step noise, so every point differs.
fn value(g: usize, i: usize) -> f32 {
    let mut h = (g as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (i as u64);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    let noise = (h % 1000) as f32 / 1000.0;
    let wave = ((i as f32 / (20.0 + g as f32 * 3.0)) + g as f32).sin();
    (50.0 + 30.0 * wave + 18.0 * (noise - 0.5)).clamp(0.0, TOP)
}

const COLOURS: [&str; 5] = ["#2f6fdf", "#d9480f", "#2b8a3e", "#ae3ec9", "#e8590c"];
const NAMES: [&str; 5] = ["CPU", "Memory", "Network", "Disk", "GPU"];
