//! Wall-clock timings of the same scenarios, in release and `#[ignore]`d:
//! informational, nothing asserted.

use super::*;

// ── Timings (release, ignored) ─────────────────────────────────────────────

/// Wall-clock per scenario, best of `REPS`, with the counters beside it.
/// Informational only; nothing is asserted.
#[test]
#[ignore]
fn perf_scenario_timings() {
    const REPS: usize = 20;
    type Op = fn(&mut Fixture, usize);
    let scenarios: [(&str, bool, Op); 7] = [
        ("idle", true, |_, _| {}),
        ("hover (no wrapper)", false, |f, r| {
            let row = f.rows[ROWS / 2];
            hover(f, (r % 2 == 0).then_some(row));
        }),
        ("hover (contents wrapper)", true, |f, r| {
            let row = f.rows[ROWS / 2];
            hover(f, (r % 2 == 0).then_some(row));
        }),
        ("class toggle (colour)", false, |f, r| {
            let row = f.rows[ROWS / 2];
            f.doc
                .set_attribute(row, "class", if r % 2 == 0 { "row sel" } else { "row" });
        }),
        ("append one row", true, |f, _| {
            let row = f.doc.create_element("div");
            let t = f.doc.create_text("new row");
            f.doc.append_child(row, t);
            let list = f.list;
            f.doc.append_child(list, row);
        }),
        ("set_text_content", true, |f, r| {
            let t = f.texts[ROWS / 2];
            f.doc
                .set_text_content(t, if r % 2 == 0 { " (changed)" } else { " (again)" });
        }),
        ("resize 1px", true, |f, r| {
            f.doc.resolve_layout(VP.0 + (r % 2) as f32 + 1.0, VP.1);
        }),
    ];
    println!(
        "{:<28} {:>10} {:>10} {:>10} {:>10}",
        "scenario", "style ms", "layout ms", "paint ms", "total ms"
    );
    for (name, contents, op) in scenarios {
        let mut f = build(contents);
        let mut best: Option<(f64, FrameStats)> = None;
        for r in 0..REPS {
            let t = std::time::Instant::now();
            op(&mut f, r);
            f.doc.resolve_layout(VP.0, VP.1);
            let pt = std::time::Instant::now();
            paint(&mut f);
            f.doc
                .tree
                .perf
                .add(Counter::TimePaintNs, pt.elapsed().as_nanos() as u64);
            let total = t.elapsed().as_secs_f64() * 1000.0;
            let stats = f.doc.tree.perf.end_frame();
            if best.as_ref().is_none_or(|(b, _)| total < *b) {
                best = Some((total, stats));
            }
        }
        let (total, s) = best.unwrap();
        let ms = |c| s.get(c) as f64 / 1e6;
        println!(
            "{name:<28} {:>10.3} {:>10.3} {:>10.3} {:>10.3}",
            ms(Counter::TimeStyleNs),
            ms(Counter::TimeLayoutNs),
            ms(Counter::TimePaintNs),
            total
        );
    }
}

/// Release wall-clock for the structural paths at scale — one append, one
/// removal and one `if`-style toggle (a row's chip removed, then put back) on
/// 500 and 2000 rows, with and without a `display: contents` wrapper per row —
/// with the counters that say why. Best of `REPS`; nothing asserted.
///
/// ```text
/// cargo test --release -p rinch-dom --test it perf_counter_baselines::timings::structural_timings_at_scale -- --ignored --nocapture
/// ```
#[test]
#[ignore]
fn structural_timings_at_scale() {
    const REPS: usize = 15;
    type Op = fn(&mut Fixture, usize);
    let ops: [(&str, Op); 3] = [
        ("append row", |f, _| {
            let row = f.doc.create_element("div");
            f.doc.set_attribute(row, "class", "row");
            let t = f.doc.create_text("new row");
            f.doc.append_child(row, t);
            let list = f.list;
            f.doc.append_child(list, row);
        }),
        ("remove row", |f, r| {
            let row = f.rows[f.rows.len() / 2 + r];
            let list = f.list;
            f.doc.remove_child(list, row);
        }),
        ("toggle chip", |f, r| {
            let row = f.rows[f.rows.len() / 2];
            let chip = f.chips[f.rows.len() / 2];
            if r % 2 == 0 {
                f.doc.remove_child(row, chip);
            } else {
                f.doc.append_child(row, chip);
            }
        }),
    ];
    println!(
        "{:<12} {:>6} {:>8} {:>10} {:>10} {:>7} {:>7} {:>7} {:>7} {:>8} {:>7} {:>6}",
        "op",
        "rows",
        "wrapper",
        "layout ms",
        "total ms",
        "ifc ms",
        "taffy",
        "build",
        "ib_cmp",
        "measure",
        "shapes",
        "scope"
    );
    for rows in [500usize, 2000] {
        for wrapper in [false, true] {
            for (name, op) in ops {
                let mut f = build_n(rows, wrapper);
                let mut best: Option<(f64, FrameStats)> = None;
                for r in 0..REPS {
                    let t = std::time::Instant::now();
                    op(&mut f, r);
                    f.doc.resolve_layout(VP.0, VP.1);
                    let total = t.elapsed().as_secs_f64() * 1000.0;
                    let stats = f.doc.tree.perf.end_frame();
                    if best.as_ref().is_none_or(|(b, _)| total < *b) {
                        best = Some((total, stats));
                    }
                }
                let (total, s) = best.unwrap();
                println!(
                    "{name:<12} {rows:>6} {wrapper:>8} {:>10.3} {total:>10.3} {:>7.3} {:>7.3} {:>7.3} {:>7} {:>8} {:>7} {:>6}",
                    s.get(Counter::TimeLayoutNs) as f64 / 1e6,
                    s.get(Counter::TimeIfcSetupNs) as f64 / 1e6,
                    s.get(Counter::TimeTaffyComputeNs) as f64 / 1e6,
                    s.get(Counter::TimeBuildIfcNs) as f64 / 1e6,
                    s.get(Counter::InlineBlockComputes),
                    s.get(Counter::TaffyMeasureCalls),
                    s.get(Counter::ShapeMeasureIfc) + s.get(Counter::ShapeAtomicInline),
                    s.get(Counter::IfcScopeNodes),
                );
            }
        }
    }
}
