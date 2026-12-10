//! Animation ticks: a `transform` animation on one chip, the skipped ticks
//! of #3318, and an animated inherited value over 1000 descendants (#2571).

use super::*;

/// One tick of a `transform` animation on one chip, on rows **without**
/// wrappers: a transform moves no box, so the frame must take the paint-only
/// path — no cascade, no compute, no shaping. The spinning chip is a stacking
/// context of its own, so paint builds two sequences (body + chip).
#[test]
fn transform_animation_tick() {
    let mut f = build(false);
    let chip = f.chips[ROWS / 2];
    f.doc.set_attribute(chip, "class", "chip spin");
    f.doc.resolve_layout(VP.0, VP.1);
    paint(&mut f);
    f.doc.tree.perf.reset();
    f.doc.advance_animation_clock_ms(5.0);
    let s = frame(&mut f, |f| {
        f.doc.tick_animations();
    });
    expect(
        "transform animation tick",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 2),
        ],
    );
}

/// The same tick, with every row holding a **finished** one-shot entrance
/// animation without a fill (#783, review of #2000): the frame must be
/// `transform_animation_tick`'s exactly. The markers those leave behind are
/// kept in `finished_animations`, which no tick walks, so they add no cascade
/// (a tick that restyled them again — the review's mutant MD — shows here as
/// `elements_cascaded`), no paint and no layout. The positive control: the 40
/// markers are there, and the spinner is the only animation a tick sees.
#[test]
fn transform_animation_tick_beside_finished_one_shots() {
    let mut f = build_with(
        ROWS,
        false,
        "@keyframes perf-fade { from { opacity: 0.2; } to { opacity: 0.8; } }
         .row { animation: perf-fade 200ms linear 1; }",
    );
    for row in &f.rows {
        for a in f
            .doc
            .tree
            .animations
            .active_animations
            .get_mut(&row.0)
            .unwrap()
        {
            a.start_time_ms -= 1000.0;
        }
    }
    f.doc.tick_animations();
    f.doc.resolve_layout(VP.0, VP.1);
    let chip = f.chips[ROWS / 2];
    f.doc.set_attribute(chip, "class", "chip spin");
    f.doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        f.doc.tree.animations.finished_animations.len(),
        ROWS,
        "positive control: every row's one-shot has finished and is kept"
    );
    assert_eq!(
        f.doc.tree.animations.active_animations.len(),
        1,
        "and the spinner is the only node a tick walks"
    );
    paint(&mut f);
    f.doc.tree.perf.reset();
    f.doc.advance_animation_clock_ms(5.0);
    let s = frame(&mut f, |f| {
        f.doc.tick_animations();
    });
    expect(
        "transform animation tick beside finished one-shots",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 2),
        ],
    );
}

/// A `to`-only spinner (an implicit `from`) on a box with a width, height,
/// margin, padding and font-size ticks exactly as `transform_animation_tick`
/// does: the implicit stop carries `transform` alone, never the layout
/// properties the base style also holds (#767), so the tick stays paint-only.
#[test]
fn to_only_transform_animation_tick() {
    let mut f = build_with(
        ROWS,
        false,
        "@keyframes k767 { to { transform: rotate(360deg); } }
         .k767 { width: 30px; height: 10px; margin-left: 3px; padding: 2px; font-size: 12px; animation: k767 1000s linear infinite; }",
    );
    let chip = f.chips[ROWS / 2];
    f.doc.set_attribute(chip, "class", "chip k767");
    f.doc.resolve_layout(VP.0, VP.1);
    paint(&mut f);
    f.doc.tree.perf.reset();
    f.doc.advance_animation_clock_ms(5.0);
    let s = frame(&mut f, |f| {
        f.doc.tick_animations();
    });
    expect(
        "to-only transform animation tick",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 2),
        ],
    );
}

/// A spinner that has started, ticked 5ms on (#3318): `rotate(360deg)` over
/// 1000s turns 0.0018° in 5ms, which moves nothing within the viewport's
/// diagonal of its origin by a quarter of a device pixel, so the tick writes
/// nothing, marks nothing dirty, and the layout that follows finds nothing to
/// do (its early return, which counts as `layout_skipped_paint_only` as an
/// idle frame's does). No paint is measured: with no node dirty the shell
/// paints and presents nothing, and sleeps until the animation's next change.
///
/// It was `transform_animation_tick`'s frame on every vsync: the sample
/// written, the node paint-dirty, the paint-only layout path and a paint of
/// 50 nodes in 2 stacking orders.
#[test]
fn transform_animation_tick_below_the_tolerance() {
    let mut f = started_spinner();
    f.doc.advance_animation_clock_ms(5.0);
    let marked = f.doc.tree.damage.paint_dirty_nodes.len();
    assert!(f.doc.tick_animations(), "the spinner still runs");
    assert_eq!(
        f.doc.tree.damage.paint_dirty_nodes.len(),
        marked,
        "the tick marked nothing for paint"
    );
    assert!(f.doc.tree.animations.ticked.is_empty(), "and drew no node");
    f.doc.resolve_layout(VP.0, VP.1);
    let s = f.doc.tree.perf.end_frame();
    let due = f.doc.animation_next_tick_due_ms().expect("it still runs") - f.doc.animation_now_ms();
    assert!(
        due > 5.0,
        "and the next tick is not the next vsync ({due}ms)"
    );
    expect(
        "transform animation tick below the tolerance",
        &s,
        &[(LayoutResolves, 1), (LayoutSkippedPaintOnly, 1)],
    );
}

/// The same started spinner, ticked 2s on: 0.72°, which moves a point a
/// viewport's diagonal from the origin by about 12 px, so the tick draws it
/// and the frame is `transform_animation_tick`'s.
#[test]
fn transform_animation_tick_past_the_tolerance() {
    let mut f = started_spinner();
    f.doc.advance_animation_clock_ms(2000.0);
    let chip = f.chips[ROWS / 2];
    let s = frame(&mut f, |f| {
        f.doc.tick_animations();
    });
    assert_eq!(
        f.doc.tree.animations.ticked,
        [chip.0],
        "the tick drew the chip"
    );
    expect(
        "transform animation tick past the tolerance",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 2),
        ],
    );
}

/// The list with its middle chip spinning, its first tick taken (which starts
/// the animation, #768) and painted, the counters zeroed.
fn started_spinner() -> Fixture {
    let mut f = build(false);
    let chip = f.chips[ROWS / 2];
    f.doc.set_attribute(chip, "class", "chip spin");
    f.doc.resolve_layout(VP.0, VP.1);
    f.doc.tick_animations();
    f.doc.resolve_layout(VP.0, VP.1);
    paint(&mut f);
    f.doc.tree.perf.reset();
    f
}

// ── An animated inherited value over 1000 descendants (#2571) ──────────────

const KIDS: usize = 1000;

const INHERIT_CSS: &str = "
    @keyframes perf-colour { from { color: rgb(0, 0, 0); } to { color: rgb(200, 100, 0); } }
    @keyframes perf-size { from { font-size: 12px; } to { font-size: 24px; } }
    .colour { animation: perf-colour 1s linear infinite; }
    .size { animation: perf-size 1s linear infinite; }
    .kid { display: block; }
";

/// `body > div.<class> > KIDS × div.kid > "k"`, or with `nested` each
/// `div.kid` inside the one before it, its animation running and painted
/// once. `rows` holds the kids. Only a block's own line of text moves with
/// the font set, and every line box is declared (`line-height: 20px`).
fn build_inherit(nested: bool, class: &str) -> Fixture {
    build_inherit_with(nested, class, "")
}

/// [`build_inherit`] with `extra_css` loaded after its sheets.
fn build_inherit_with(nested: bool, class: &str, extra_css: &str) -> Fixture {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0)); // pinned: exact samples (#2267)
    doc.load_css(CSS);
    doc.load_css(INHERIT_CSS);
    if !extra_css.is_empty() {
        doc.load_css(extra_css);
    }
    let body = doc.body();
    let top = doc.create_element("div");
    let mut parent = top;
    let mut rows = Vec::new();
    let mut texts = Vec::new();
    for _ in 0..KIDS {
        let kid = doc.create_element("div");
        doc.set_attribute(kid, "class", "kid");
        let t = doc.create_text("k");
        doc.append_child(kid, t);
        doc.append_child(parent, kid);
        if nested {
            parent = kid;
        }
        rows.push(kid);
        texts.push(t);
    }
    doc.append_child(body, top);
    doc.resolve_layout(VP.0, VP.1);
    doc.set_attribute(top, "class", class);
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    let mut f = Fixture {
        doc,
        list: top,
        rows,
        texts,
        chips: Vec::new(),
        painter: TinySkiaPainter::new(VP.0 as u32, VP.1 as u32),
    };
    paint(&mut f);
    f.doc.tree.perf.reset();
    f
}

/// One animation tick on a fixture from [`build_inherit`]: 30 ms of a 1 s
/// animation, a step every sample can see (a colour moves 6 of 255).
fn inherit_tick(f: &mut Fixture) -> FrameStats {
    f.doc.advance_animation_clock_ms(30.0);
    frame(f, |f| {
        f.doc.tick_animations();
    })
}

/// A deep tree is a deep recursion in the style walk and in layout: run it on
/// a stack that holds 1000 levels in a debug build.
fn with_big_stack(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

/// One tick of a `color` animation on a parent of 1000 element children.
/// The colour is inherited, so every child is cascaded again (#2564) — with
/// the rules its last match found: `elements_recascaded` 1001 (the parent,
/// `RECASCADE_SELF`, and each child), `elements_cascaded` 0. Before #2571
/// every one of them matched selectors again (`elements_cascaded` 1001).
/// The texts take their colour from their parent at paint, so nothing is
/// shaped and no layout runs.
#[test]
fn colour_animation_over_1000_children() {
    let mut f = build_inherit(false, "colour");
    let s = inherit_tick(&mut f);
    expect(
        "colour animation over 1000 children",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsRecascaded, 1001),
            (StyleNodesVisited, 1001),
            (TaffyStyleSyncs, 1001),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 36),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The same over 1000 **nested** children: the inherited colour reaches each
/// level through the one above it.
#[test]
fn colour_animation_over_1000_nested_children() {
    with_big_stack(|| {
        let mut f = build_inherit(true, "colour");
        let s = inherit_tick(&mut f);
        expect(
            "colour animation over 1000 nested children",
            &s,
            &[
                (StyleResolves, 1),
                (ElementsRecascaded, 1001),
                (StyleNodesVisited, 1001),
                (TaffyStyleSyncs, 1001),
                (LayoutResolves, 1),
                (LayoutSkippedPaintOnly, 1),
                (PaintNodesVisited, 972),
                (StackingOrderBuilds, 1),
            ],
        );
    });
}

/// One tick of a `font-size` animation on a parent of 1000 element children:
/// every child recascades (no matching), and every child's text is shaped
/// again at the new size (`shape_measure_ifc` and `shape_ifc_build` 1000
/// each), with one Taffy compute. Before #2571, `elements_cascaded` 1001.
#[test]
fn font_size_animation_over_1000_children() {
    let mut f = build_inherit(false, "size");
    let s = inherit_tick(&mut f);
    expect(
        "font-size animation over 1000 children",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsRecascaded, 1001),
            (StyleNodesVisited, 1001),
            (TaffyStyleSyncs, 1001),
            (ShapeMeasureIfc, 1000),
            (ShapeIfcBuild, 1000),
            (IfcMeasureInvalidations, 1000),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1000),
            (PaintNodesVisited, 36),
            (StackingOrderBuilds, 1),
            // Of the 1000 children shaped again, the 966 the paint does not
            // draw are evicted by the pass after it (`text_residency`); the
            // 34 in the window are kept.
            (TextLayoutsEvicted, 966),
        ],
    );
}

/// Release wall-clock for the three ticks above, best of `REPS`, with the
/// cascade counters beside it (#2571). Nothing asserted.
///
/// ```text
/// cargo test --release -p rinch-dom --test it perf_counter_baselines::animation::inherited_animation_timings -- --ignored --nocapture
/// ```
#[test]
#[ignore]
fn inherited_animation_timings() {
    with_big_stack(|| {
        const REPS: usize = 20;
        let count = |s: &FrameStats, name: &str| Counter::from_name(name).map_or(0, |c| s.get(c));
        println!(
            "{:<40} {:>9} {:>10} {:>9} {:>10} {:>11}",
            "scenario", "style ms", "layout ms", "cascaded", "recascaded", "ifc shapes"
        );
        // A sheet nearer an app's: 200 rules in `.kid`'s bucket, so every
        // child is matched against each of them (none matches).
        let div_rules: String = (0..200)
            .map(|i| format!("div:not(.x{i}) > .kid[data-y{i}] {{ width: {i}px; }}\n"))
            .collect();
        for (name, nested, class, extra) in [
            ("colour, 1000 children", false, "colour", ""),
            ("colour, 1000 nested children", true, "colour", ""),
            ("font-size, 1000 children", false, "size", ""),
            (
                "colour, 1000 children, 200 .kid rules",
                false,
                "colour",
                div_rules.as_str(),
            ),
        ] {
            let mut f = build_inherit_with(nested, class, extra);
            let mut best: Option<FrameStats> = None;
            for _ in 0..REPS {
                let s = inherit_tick(&mut f);
                if best
                    .as_ref()
                    .is_none_or(|b| s.get(Counter::TimeStyleNs) < b.get(Counter::TimeStyleNs))
                {
                    best = Some(s);
                }
            }
            let s = best.unwrap();
            println!(
                "{name:<40} {:>9.3} {:>10.3} {:>9} {:>10} {:>11}",
                s.get(Counter::TimeStyleNs) as f64 / 1e6,
                s.get(Counter::TimeLayoutNs) as f64 / 1e6,
                count(&s, "elements_cascaded"),
                count(&s, "elements_recascaded"),
                count(&s, "shape_ifc_build"),
            );
        }
    });
}
