//! The scroll range around a table cell whose content is not at its top, and
//! an offset at the end of it, across layouts (#3935).
//!
//! `vertical-align` is applied after the compute, and the layout's clamp of
//! the scroll offsets ran in between: it measured the cell's content at the
//! cell's top, so the range was short by the shift and an offset at the end
//! was lost on every layout.
//!
//! Every number is Chrome 159's for the same markup. Every case takes the
//! offset to the end first, and asks for the range last: a layout must keep
//! the offset by itself, with nothing measured between.

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::compute_absolute_position;

const CSS: &str = "
    body { margin: 0; line-height: 0; }
    table { border-spacing: 0; }
    td { padding: 0; }
    .s { width: 200px; height: 100px; overflow: auto; position: relative; }
    .h { height: 10px; }
    .t { height: 300px; width: 20px; }
    .ib { display: inline-block; vertical-align: top; width: 20px; }
";
const DEEP: &str = r#"<div id="k" class="h"><div class="t"></div></div>"#;
/// Past any end here.
const FAR: f64 = 100_000.0;

fn build(html: &str) -> RinchDocument {
    let mut d = RinchDocument::new();
    d.load_css(CSS);
    let body = d.body();
    d.set_inner_html(body, &format!(r#"{html}<div id="other"></div>"#));
    d.resolve_layout(800.0, 600.0);
    d
}

fn id(d: &RinchDocument, id: &str) -> NodeId {
    d.query_selector(&format!("#{id}")).expect(id)
}

/// An 80px cell with `style`, holding `content`, in a 100px scroller.
fn cell(style: &str, content: &str, beside: &str) -> String {
    format!(
        r#"<div id="s" class="s"><table><tr><td id="c" style="height: 80px; {style}">{content}</td>{beside}</tr></table></div>"#
    )
}

fn style(d: &mut RinchDocument, node: &str, property: &str, value: &str) {
    let node = id(d, node);
    d.set_style(node, property, value);
}

fn top(d: &RinchDocument) -> f64 {
    d.scroll_top(id(d, "s"))
}

/// Go to the end; where that is.
fn end(d: &mut RinchDocument) -> f64 {
    let s = id(d, "s");
    d.set_scroll_top(s, FAR);
    d.scroll_top(s)
}

/// How far `node`'s box starts below the scroller's top, nothing scrolled.
fn y(d: &RinchDocument, node: &str) -> f64 {
    let at = |n| compute_absolute_position(&d.tree, id(d, n).0, 1.0).1;
    at(node) - at("s") + top(d)
}

/// One change of a style, and `(offset, range, #k's place)` after its layout.
type Step = (
    &'static str,
    &'static str,
    &'static str,
    (f64, f64, Option<f64>),
);

fn steps(what: &str, html: &str, first: (f64, Option<f64>), steps: &[Step]) {
    let mut d = build(html);
    assert_eq!(end(&mut d), first.0, "{what}: at first");
    if let Some(k) = first.1 {
        assert_eq!(y(&d, "k"), k, "{what}: at first, #k");
    }
    for &(node, property, value, (offset, range, k)) in steps {
        let what = format!("{what}, #{node} {property}: {value}");
        style(&mut d, node, property, value);
        d.resolve_layout(800.0, 600.0);
        assert_eq!(top(&d), offset, "{what}: the offset");
        if let Some(k) = k {
            assert_eq!(y(&d, "k"), k, "{what}: #k");
        }
        let s = id(&d, "s");
        let ranged = d.scroll_height(s) - d.client_height(s);
        assert_eq!(ranged, range, "{what}: the range");
    }
}

/// The cell grows, shrinks back, loses its room and is restyled in place.
#[test]
fn the_range_and_the_end_follow_the_cells_content() {
    let ib = r#"<div id="k" class="ib h"><div class="t"></div></div>"#;
    for (align, content, range, grown) in [
        ("top", DEEP, 200.0, 200.0),
        ("middle", DEEP, 235.0, 295.0),
        ("bottom", DEEP, 270.0, 390.0),
        ("middle", ib, 235.0, 295.0),
        ("bottom", ib, 270.0, 390.0),
    ] {
        let k = |range: f64| Some(range - 200.0);
        let kept = (range, range, k(range));
        steps(
            &format!("{align} {content}"),
            &cell(&format!("vertical-align: {align}"), content, ""),
            (range, k(range)),
            &[
                ("other", "height", "5px", kept),
                ("other", "height", "9px", kept),
                ("c", "color", "red", kept),
                ("k", "background-color", "blue", kept),
                ("c", "height", "200px", (range, grown, k(grown))),
                ("c", "height", "80px", kept),
                ("c", "height", "0px", (200.0, 200.0, Some(0.0))),
                ("c", "height", "80px", (200.0, range, k(range))),
                ("c", "vertical-align", "bottom", (200.0, 270.0, Some(70.0))),
                ("c", "vertical-align", "top", (200.0, 200.0, Some(0.0))),
            ],
        );
    }
}

/// A cell on its row's baseline moves with another cell's content alone.
#[test]
fn the_range_and_the_end_follow_the_rows_baseline() {
    let beside = r#"<td id="b" style="vertical-align: baseline"><div id="bb" class="ib" style="vertical-align: baseline; height: 50px"></div></td>"#;
    steps(
        "baseline",
        &cell("vertical-align: baseline", DEEP, beside),
        (240.0, Some(40.0)),
        &[
            ("other", "height", "5px", (240.0, 240.0, Some(40.0))),
            ("bb", "height", "20px", (210.0, 210.0, Some(10.0))),
            ("bb", "height", "70px", (210.0, 260.0, Some(60.0))),
            ("bb", "height", "5px", (200.0, 200.0, Some(0.0))),
        ],
    );
}

/// A cell in a cell, each aligned, and a scroller in one beside a tall box.
#[test]
fn nested_cells_and_scrollers() {
    let inner = r#"<table id="k"><tr><td style="height: 40px; vertical-align: bottom"><div class="h"><div class="t"></div></div></td></tr></table>"#;
    steps(
        "a cell in a cell",
        &cell("vertical-align: bottom", inner, ""),
        (270.0, Some(40.0)),
        &[
            ("other", "height", "5px", (270.0, 270.0, Some(40.0))),
            ("c", "height", "200px", (270.0, 390.0, Some(160.0))),
            ("c", "height", "0px", (230.0, 230.0, Some(0.0))),
        ],
    );
    let scroller = r#"<div id="k" style="height: 10px; overflow: auto; width: 60px"><div class="t"></div></div><div class="h"><div class="t"></div></div>"#;
    let html = cell("vertical-align: bottom", scroller, "");
    steps(
        "a scroller in a cell",
        &html,
        (270.0, Some(60.0)),
        &[
            ("other", "height", "5px", (270.0, 270.0, Some(60.0))),
            ("c", "height", "200px", (270.0, 390.0, Some(180.0))),
            ("c", "height", "0px", (210.0, 210.0, Some(0.0))),
        ],
    );
    let mut d = build(&html);
    let k = id(&d, "k");
    d.set_scroll_top(k, FAR);
    end(&mut d);
    style(&mut d, "other", "height", "5px");
    d.resolve_layout(800.0, 600.0);
    assert_eq!((d.scroll_top(k), top(&d)), (290.0, 270.0), "each its own");
}

/// The cell is the scroller itself.
#[test]
fn a_cell_that_scrolls() {
    for (align, range) in [("top", 220.0), ("middle", 255.0), ("bottom", 290.0)] {
        let k = Some(range - 220.0);
        steps(
            &format!("a scrolling cell, {align}"),
            &format!(
                r#"<table><tr><td id="s" style="height: 80px; width: 100px; overflow: auto; vertical-align: {align}">{DEEP}</td></tr></table>"#
            ),
            (range, k),
            &[
                ("other", "height", "5px", (range, range, k)),
                ("s", "color", "red", (range, range, k)),
            ],
        );
    }
}

/// An out-of-flow box in the cell: with an inset it is placed from its
/// containing block, which the alignment does not move, and without one it
/// moves with the content. It is no content of the cell's.
#[test]
fn an_absolute_box_in_an_aligned_cell() {
    let inside = |st: &str| {
        format!(
            r#"<div id="k" class="h"><div id="a" style="position: absolute; width: 5px; height: 300px; {st}"></div></div>"#
        )
    };
    let child = |st: &str| {
        format!(
            r#"<div id="k" class="h"></div><div id="a" style="position: absolute; width: 5px; height: 300px; {st}"></div>"#
        )
    };
    // Among the cell's own lines, and among an anonymous box's.
    let line = |st: &str| {
        format!(
            r#"<div id="k" class="ib h"></div><span id="a" style="position: absolute; width: 5px; height: 300px; {st}"></span>"#
        )
    };
    let mixed = |st: &str| format!(r#"{}<div style="height: 0"></div>"#, line(st));
    let atomic = |st: &str| {
        format!(
            r#"<div id="k" class="ib h"><div id="a" style="position: absolute; width: 5px; height: 300px; {st}"></div></div>"#
        )
    };
    let relative = "position: relative";
    let mut wrong = Vec::new();
    for (what, content, positioned, a, range) in [
        ("inside, top", inside("top: 0"), "", 0.0, 200.0),
        ("inside, static", inside(""), "", 70.0, 270.0),
        ("inside, top, cell", inside("top: 0"), relative, 0.0, 200.0),
        ("inside, static, cell", inside(""), relative, 70.0, 270.0),
        ("child, top", child("top: 0"), "", 0.0, 200.0),
        ("child, static", child(""), "", 80.0, 280.0),
        ("child, top, cell", child("top: 0"), relative, 0.0, 200.0),
        (
            "child, bottom, cell",
            child("bottom: 0"),
            relative,
            -220.0,
            0.0,
        ),
        ("child, static, cell", child(""), relative, 80.0, 280.0),
        ("line, static", line(""), "", 70.0, 270.0),
        ("line, static, cell", line(""), relative, 70.0, 270.0),
        ("line, top, cell", line("top: 0"), relative, 0.0, 200.0),
        ("mixed, static", mixed(""), "", 70.0, 270.0),
        ("mixed, static, cell", mixed(""), relative, 70.0, 270.0),
        ("mixed, top, cell", mixed("top: 0"), relative, 0.0, 200.0),
        ("atomic, top", atomic("top: 0"), "", 0.0, 200.0),
        ("atomic, static", atomic(""), "", 70.0, 270.0),
        (
            "fixed, top",
            child("position: fixed; top: 7px"),
            "",
            7.0,
            0.0,
        ),
        ("fixed, static", child("position: fixed"), "", 80.0, 0.0),
    ] {
        let mut d = build(&cell(
            &format!("vertical-align: bottom; {positioned}"),
            &content,
            "",
        ));
        let mut check = |d: &mut RinchDocument, when: &str, moved: f64| {
            // What Chrome moves with the content, by as much as it moves.
            let by = if what.contains("static") { moved } else { 0.0 };
            // A box at the cell's bottom goes down as the cell grows.
            let by = if what.contains("bottom") { moved } else { by };
            let fixed = what.contains("fixed");
            let range = if range == 0.0 { 0.0 } else { range + by };
            let rel = y(d, "a") - if fixed { top(d) } else { 0.0 };
            let got = (y(d, "k"), rel, end(d));
            let want = (70.0 + moved, a + by, range.max(moved - 20.0));
            if got != want {
                wrong.push(format!("{what}, {when}: {got:?}, Chrome {want:?}"));
            }
        };
        check(&mut d, "at first", 0.0);
        for (node, property, value) in [
            ("other", "height", "5px"),
            ("c", "color", "red"),
            ("other", "height", "9px"),
        ] {
            let before = top(&d);
            style(&mut d, node, property, value);
            d.resolve_layout(800.0, 600.0);
            assert_eq!(top(&d), before, "{what}: {property}: {value}: the offset");
            check(&mut d, value, 0.0);
        }
        style(&mut d, "c", "height", "100px");
        d.resolve_layout(800.0, 600.0);
        check(&mut d, "grown", 20.0);
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// A layout that leaves a cell aligned as it was does not repaint it, and one
/// that moves its content does, its own text included, which no box of its
/// own says: only the cell's padding moved.
#[test]
fn a_cell_is_repainted_when_its_content_moves() {
    let beside = |v: &str| {
        format!(
            r#"<td style="vertical-align: baseline"><div id="bb" class="ib" style="vertical-align: baseline; height: {v}"></div></td>"#
        )
    };
    for content in [DEEP, r#"<span class="ib h"></span>"#] {
        let html = cell("vertical-align: baseline", content, &beside("50px"));
        let mut d = build(&html);
        d.tree.consume_paint_dirty();
        let dirty = |d: &RinchDocument| {
            let c = id(d, "c");
            d.tree.damage.paint_dirty_nodes.contains(&c.0)
        };
        for h in ["5px", "9px"] {
            style(&mut d, "other", "height", h);
            d.resolve_layout(800.0, 600.0);
            assert!(!dirty(&d), "{content}: left as it was");
            d.tree.consume_paint_dirty();
        }
        style(&mut d, "bb", "height", "30px");
        d.resolve_layout(800.0, 600.0);
        assert!(dirty(&d), "{content}: moved by the other cell's baseline");
    }
}

/// Random changes to a table of aligned cells, one of them holding a table:
/// after each the boxes, the range and the offset are those of a document laid
/// out from the start with the same styles.
#[test]
fn a_changed_document_is_as_a_fresh_one() {
    const NODES: &[&str] = &["c", "d", "e", "k", "i", "n", "a", "other"];
    let html = |styles: &[String]| {
        let st = |n: &str| &styles[NODES.iter().position(|m| *m == n).unwrap()];
        format!(
            r#"<div id="s" class="s"><table><tr><td id="c" style="{}"><div id="k" class="h" style="{}"><div class="t"></div><div id="a" style="position: absolute; width: 5px; height: 280px; {}"></div></div></td><td id="d" style="{}"><table><tr><td id="i" style="{}"><div class="h"><div class="t"></div></div></td><td id="n" style="{}"><div class="ib h"></div></td></tr></table></td><td id="e" style="{}"><div class="ib" style="height: 30px; vertical-align: baseline"></div></td></tr></table></div><div id="other" style="{}"></div>"#,
            st("c"),
            st("k"),
            st("a"),
            st("d"),
            st("i"),
            st("n"),
            st("e"),
            st("other"),
        )
    };
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut pick = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as usize % n
    };
    let aligns = ["top", "middle", "bottom", "baseline"];
    let heights = ["10px", "40px", "80px", "130px"];
    for round in 0..12 {
        let mut set: Vec<Vec<(&str, &str)>> = vec![Vec::new(); NODES.len()];
        let inline = |set: &[Vec<(&str, &str)>]| -> Vec<String> {
            set.iter()
                .map(|s| s.iter().map(|(p, v)| format!("{p}: {v};")).collect())
                .collect()
        };
        let mut d = build(&html(&inline(&set)));
        let mut said = Vec::new();
        for step in 0..25 {
            for _ in 0..=pick(2) {
                let n = pick(NODES.len());
                let (property, value) = match (NODES[n], pick(3)) {
                    ("other", _) => ("height", heights[pick(4)]),
                    ("a", 0) => ("top", ["auto", "3px"][pick(2)]),
                    ("a", _) => ("height", ["280px", "350px"][pick(2)]),
                    ("k", 0) => ("color", ["red", "blue"][pick(2)]),
                    ("k", _) => ("height", heights[pick(2)]),
                    (_, 0) => ("vertical-align", aligns[pick(4)]),
                    (_, 1) => ("height", heights[pick(4)]),
                    _ => ("color", ["red", "blue"][pick(2)]),
                };
                set[n].retain(|(p, _)| *p != property);
                set[n].push((property, value));
                style(&mut d, NODES[n], property, value);
                said.push(format!("{}.{property}={value}", NODES[n]));
            }
            let before = top(&d);
            d.resolve_layout(800.0, 600.0);
            let kept = top(&d);
            let mut fresh = build(&html(&inline(&set)));
            let what = format!("round {round}, step {step}: {}", said.join(" "));
            // Not `#other`, which is not in the scroller.
            for n in &NODES[..NODES.len() - 1] {
                assert_eq!(y(&d, n), y(&fresh, n), "{what}: #{n}");
            }
            let range = end(&mut fresh);
            assert_eq!(kept, before.min(range), "{what}: the offset");
            assert_eq!(end(&mut d), range, "{what}: the range");
        }
    }
}

/// A child with no box keeps a zero rect in an aligned cell, counts in no
/// height and moves with nothing: hidden, shown and hidden again it is as in a
/// fresh document, and so is what stands beside it. A `display: contents`
/// wrapper hands its children to the cell.
#[test]
fn a_child_without_a_box_is_not_aligned() {
    let html = |align: &str, x: &str, display: &str| {
        let content = format!(
            r#"<!-- c --><div id="k" class="h"></div><div id="x" style="{x}; display: {display}"><div id="g" class="h"></div></div>"#
        );
        cell(&format!("vertical-align: {align}"), &content, "")
    };
    let all = |d: &RinchDocument| {
        ["c", "k", "x", "g"].map(|n| {
            let l = &d.tree.get(id(d, n).0).unwrap().layout;
            (l.x, l.y, l.width, l.height)
        })
    };
    // #k's place with #x hidden, and with #x shown in the flow.
    for (align, hidden, shown) in [
        ("top", 0.0, 0.0),
        ("middle", 35.0, 30.0),
        ("bottom", 70.0, 60.0),
        ("baseline", 0.0, 0.0),
    ] {
        for x in ["color: red", "position: absolute"] {
            let mut d = build(&html(align, x, "none"));
            for display in [
                "none", "block", "none", "contents", "none", "contents", "block",
            ] {
                style(&mut d, "x", "display", display);
                d.resolve_layout(800.0, 600.0);
                let fresh = build(&html(align, x, display));
                // Again with the cell restyled, and again with it left alone.
                for (node, property, value) in [
                    ("other", "height", "5px"),
                    ("c", "color", "red"),
                    ("other", "height", "9px"),
                    ("c", "color", "blue"),
                ] {
                    let what = format!("{align}, {x}, {display}, {node} {property}");
                    assert_eq!(all(&d), all(&fresh), "{what}");
                    let out = display == "none" || (display == "block" && x.contains("absolute"));
                    assert_eq!(y(&d, "k"), if out { hidden } else { shown }, "{what}");
                    assert_eq!(d.taffy_tree_violations(), Vec::<String>::new(), "{what}");
                    style(&mut d, node, property, value);
                    d.resolve_layout(800.0, 600.0);
                }
            }
        }
    }
}
