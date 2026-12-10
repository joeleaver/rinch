//! Counter baselines for the update paths the 2026-09 performance audit
//! measured (`rinch_dom::perf`, `docs/src/guide/performance.md`).
//!
//! Each scenario builds the same list document the audit's probe used —
//! `body > div.list (flex column) > ROWS × div.row`, every row holding
//! `span > text`, optionally a `display: contents` wrapper around a second
//! text (what `rsx!` emits for every `{|| …}` and every `if`/`for`/`match`),
//! and an `inline-block` chip — lays it out twice, paints it once, zeroes the
//! counters, performs **one** operation, re-lays out, paints again in full,
//! and reads the frame.
//!
//! # Every counter is pinned exactly
//!
//! Counters, not timings, because counters are deterministic: the same
//! operation on the same document takes the same number of cascades, Parley
//! shapes, IFC passes and Taffy computes on every run and under any load.
//! So each scenario asserts **the whole frame** — every non-`time_*` counter,
//! with any counter the baseline does not list expected to be `0`. That
//! catches both directions:
//!
//! - a path that got **more expensive** (a counter rose), and
//! - an instrument that **stopped counting** (a counter fell to 0). A bare
//!   upper bound cannot see the second: a deleted increment reads as a win.
//!
//! **A performance fix is expected to change these numbers.** Editing the
//! baseline to the new values *is* the proof the fix worked; say in the PR
//! which counters moved and why. A counter that moved when nothing should
//! have moved it is a regression or a broken increment — find out which.
//!
//! The values do depend on layout — which rows fall inside the 800x600
//! window decides `paint_nodes_visited` — and every line box is therefore
//! declared (`line-height: 20px`, fixed paddings) rather than derived from a
//! font metric, so the numbers do not move with the host's font set.
//!
//! `PERF_BASELINE_PRINT=1 cargo test -p rinch-dom --test it
//! -- perf_counter_baselines:: --nocapture` prints each scenario's frame as a ready-to-paste baseline.
//! The `#[ignore]`d `perf_scenario_timings` prints wall-clock timings for the
//! same scenarios; run it in release:
//!
//! ```text
//! cargo test --release -p rinch-dom --test it -- perf_counter_baselines:: --ignored --nocapture
//! ```
//!
//! # Every document is measured at one viewport
//!
//! A viewport change of more than half a pixel re-runs layout, and restyles
//! whatever a media query or a viewport unit ties to the size — a second route
//! to most of these numbers; only the `resize_by_1px*` scenarios take it on
//! purpose.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::perf::{Counter, FrameStats};

use Counter::*;

mod animation;
mod control;
mod scenarios;
mod timings;

const ROWS: usize = 40;
const VP: (f32, f32) = (800.0, 600.0);

const CSS: &str = "
    body { font-family: sans-serif; font-size: 16px; line-height: 20px; }
    .list { display: flex; flex-direction: column; }
    .row { display: block; padding: 2px; }
    .row:hover { background-color: rgb(200, 0, 0); }
    .row.sel { background-color: rgb(0, 0, 200); }
    .chip { display: inline-block; padding: 2px; }
    @keyframes perf-spin { from { transform: rotate(0deg); } to { transform: rotate(360deg); } }
    .spin { animation: perf-spin 1000s linear infinite; }
";

struct Fixture {
    doc: RinchDocument,
    list: NodeId,
    rows: Vec<NodeId>,
    texts: Vec<NodeId>,
    chips: Vec<NodeId>,
    painter: TinySkiaPainter,
}

fn build(contents_wrapper: bool) -> Fixture {
    build_with(ROWS, contents_wrapper, "")
}

fn build_n(n_rows: usize, contents_wrapper: bool) -> Fixture {
    build_with(n_rows, contents_wrapper, "")
}

/// [`build`] with `n_rows` rows and `extra_css` loaded after the fixture's own
/// sheet.
fn build_with(n_rows: usize, contents_wrapper: bool, extra_css: &str) -> Fixture {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0)); // pinned: exact samples (#2267)
    doc.load_css(CSS);
    if !extra_css.is_empty() {
        doc.load_css(extra_css);
    }
    let body = doc.body();
    let list = doc.create_element("div");
    doc.set_attribute(list, "class", "list");
    let mut rows = Vec::new();
    let mut texts = Vec::new();
    let mut chips = Vec::new();
    for i in 0..n_rows {
        let row = doc.create_element("div");
        doc.set_attribute(row, "class", "row");
        let span = doc.create_element("span");
        let t = doc.create_text(&format!("Row number {i} with some text"));
        doc.append_child(span, t);
        doc.append_child(row, span);
        if contents_wrapper {
            let w = doc.create_element("span");
            doc.set_attribute(w, "style", "display: contents");
            let t2 = doc.create_text(&format!(" ({i})"));
            doc.append_child(w, t2);
            doc.append_child(row, w);
            texts.push(t2);
        } else {
            texts.push(t);
        }
        let chip = doc.create_element("span");
        doc.set_attribute(chip, "class", "chip");
        let t3 = doc.create_text("chip");
        doc.append_child(chip, t3);
        doc.append_child(row, chip);
        doc.append_child(list, row);
        rows.push(row);
        chips.push(chip);
    }
    doc.append_child(body, list);
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    let mut f = Fixture {
        doc,
        list,
        rows,
        texts,
        chips,
        painter: TinySkiaPainter::new(VP.0 as u32, VP.1 as u32),
    };
    paint(&mut f);
    f.doc.tree.perf.reset();
    f
}

/// Paint the whole window, then settle text residency, as the shell does
/// after each paint.
fn paint(f: &mut Fixture) {
    let doc = &mut f.doc;
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut f.painter,
        1.0,
        VP,
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
    doc.settle_text_residency();
}

/// One operation, then the frame the shell would paint for it.
fn frame(f: &mut Fixture, op: impl FnOnce(&mut Fixture)) -> FrameStats {
    op(f);
    f.doc.resolve_layout(VP.0, VP.1);
    paint(f);
    f.doc.tree.perf.end_frame()
}

/// Assert the whole frame: every counter in `baseline` has exactly that
/// value, and every other non-timing counter is `0`.
#[track_caller]
fn expect(name: &str, stats: &FrameStats, baseline: &[(Counter, u64)]) {
    if std::env::var_os("PERF_BASELINE_PRINT").is_some() {
        println!("{name}:");
        for (c, v) in stats.iter() {
            if v != 0 && !c.name().starts_with("time_") {
                println!("            ({c:?}, {v}),");
            }
        }
    }
    let mut diffs = Vec::new();
    for (c, v) in stats.iter() {
        if c.name().starts_with("time_") {
            continue;
        }
        let want = baseline
            .iter()
            .find(|(b, _)| *b == c)
            .map_or(0, |(_, w)| *w);
        if v != want {
            diffs.push(format!("{}: {v} (baseline {want})", c.name()));
        }
    }
    for (i, (c, _)) in baseline.iter().enumerate() {
        assert!(
            !baseline[..i].iter().any(|(d, _)| d == c),
            "{name}: {} listed twice in its baseline",
            c.name()
        );
    }
    assert!(
        diffs.is_empty(),
        "{name}: the frame differs from its recorded baseline.\n  {}\n\
         A rise is a path that got more expensive; a fall to 0 may be an \
         increment that stopped counting. If a fix moved these on purpose, \
         update the baseline (PERF_BASELINE_PRINT=1 prints it) and say why.",
        diffs.join("\n  ")
    );
}

fn hover(f: &mut Fixture, row: Option<NodeId>) {
    let mut changed = false;
    f.doc.update_hover(row.map(|r| r.0), &mut changed);
}
