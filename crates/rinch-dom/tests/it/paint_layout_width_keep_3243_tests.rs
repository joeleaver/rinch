//! When an IFC root's paint layout survives a fractional change of the width
//! it is broken at (#3243, the perf review of #3202).
//!
//! Since #3202 a root's paint layout is broken at the box's **unrounded**
//! content width, the width its measure broke it at. That width moves by a
//! fraction of a pixel far more often than the rounded box does: one cell's
//! text in an auto-layout table shares the table's spare width between the
//! columns again, and every cell of every column moves. Rebuilding each of
//! them took `dom::table_cell_edit.rows_200` from 49.35M to 63.76M
//! instructions. A layout broken at one width is kept at another when
//! breaking at the other gives the same lines in the same places
//! (`ifc::width_keep`); these tests pin both halves: what is kept, and that a
//! kept layout is the one a fresh build would make.

use crate::support::perf_expect::expect;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::perf::Counter::*;

const VP: (f32, f32) = (400.0, 300.0);
const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

pub(super) fn doc_with(css: &str) -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(INTER)),
        Some(FontInfoOverride {
            family_name: Some("KeepInter"),
            ..Default::default()
        }),
    );
    doc.load_css("body { margin: 0; font-family: KeepInter; font-size: 14px; line-height: 18px; }");
    doc.load_css(css);
    doc
}

pub(super) fn el(doc: &mut RinchDocument, parent: NodeId, tag: &str, class: &str) -> NodeId {
    let e = doc.create_element(tag);
    if !class.is_empty() {
        doc.set_attribute(e, "class", class);
    }
    doc.append_child(parent, e);
    e
}

fn text(doc: &mut RinchDocument, parent: NodeId, s: &str) -> NodeId {
    let t = doc.create_text(s);
    doc.append_child(parent, t);
    t
}

/// The bench's table (`rinch_bench::table_fixture`): a 380px auto-layout
/// table of `rows` rows, each `Item i | pill | 3 uses`, but for row `four`,
/// which reads `4 uses`. Returns the document, laid out and settled, and the
/// third column's text nodes.
fn table(rows: usize, four: Option<usize>) -> (RinchDocument, Vec<NodeId>) {
    let mut doc = doc_with(
        "table { width: 380px; border-spacing: 0 } td { padding: 0 }
         .pill { display: inline-flex; max-width: 100% }",
    );
    let body = doc.body();
    let table = el(&mut doc, body, "table", "");
    let tbody = el(&mut doc, table, "tbody", "");
    let mut uses = Vec::new();
    for i in 0..rows {
        let tr = el(&mut doc, tbody, "tr", "");
        let a = el(&mut doc, tr, "td", "");
        text(&mut doc, a, &format!("Item {i}"));
        let b = el(&mut doc, tr, "td", "");
        let pill = el(&mut doc, b, "span", "pill");
        text(&mut doc, pill, "3d");
        let c = el(&mut doc, tr, "td", "");
        let count = if four == Some(i) { "4 uses" } else { "3 uses" };
        uses.push(text(&mut doc, c, count));
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    (doc, uses)
}

/// Every IFC root's paint-layout width, in tree order.
fn paint_widths(doc: &RinchDocument) -> Vec<f32> {
    let mut out = Vec::new();
    let mut stack = vec![doc.body().0];
    while let Some(id) = stack.pop() {
        let n = &doc.tree.nodes[id];
        if let Some(tl) = n.text_layout.as_ref() {
            out.push(tl.max_width);
        }
        stack.extend(n.children.iter().rev().copied());
    }
    out
}

/// "3 uses" and "4 uses" differ in width, so the edit moves the table's
/// columns by a fraction of a pixel and every cell's unrounded width with
/// them, while the rounded boxes stay put. No other cell's lines change, so
/// only the edited cell's root is shaped again (`shape_ifc_build` 1).
#[test]
fn a_fractional_column_shift_reshapes_only_the_edited_cell() {
    let rows = 12;
    let (mut doc, uses) = table(rows, None);
    let before = paint_widths(&doc);
    doc.tree.perf.reset();
    doc.set_text_content(uses[rows / 2], "4 uses");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();

    // The premise: the edit moves most roots' unrounded widths, each by less
    // than a pixel. `fresh` is the same table built with the edited text,
    // every root broken at its final width.
    let fresh = paint_widths(&table(rows, Some(rows / 2)).0);
    assert_eq!(before.len(), fresh.len());
    let moved = before
        .iter()
        .zip(&fresh)
        .filter(|(a, b)| (*a - *b).abs() >= 0.01 && (*a - *b).abs() < 1.0)
        .count();
    assert!(
        moved > rows,
        "premise: the edit moves most roots' unrounded widths by a fraction \
         ({moved} moved; before {before:?}, fresh {fresh:?})"
    );

    expect(
        &format!("a fractional column shift in a table of {rows} rows"),
        &s,
        &[
            (ShapeMeasureIfc, 50),
            (IfcRebreakAtWidth, 1),
            (ShapeIfcBuild, 1),
            (ShapeAtomicInline, 24),
            (IfcMeasureCacheHits, 25),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 75),
            (InlineBlockComputes, 24),
        ],
    );
}

// ── A kept layout is the one a fresh build makes ───────────────────────────

/// A block `.r` holding `text_s`, stretched to a parent `w` px wide, so its
/// unrounded content width is `w` and its rounded one `w` rounded. Laid out
/// and settled. Returns the document, the parent and the root.
pub(super) fn stretched(css: &str, text_s: &str, w: f32) -> (RinchDocument, NodeId, NodeId) {
    let mut doc = doc_with(css);
    let body = doc.body();
    let parent = el(&mut doc, body, "div", "");
    doc.set_attribute(parent, "style", &format!("width: {w}px"));
    let root = el(&mut doc, parent, "div", "r");
    text(&mut doc, root, text_s);
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    (doc, parent, root)
}

/// Each line of `root`'s paint layout: its text, why it ended, where it is
/// placed and how far it reaches, how much of it hangs, where each of its
/// glyph runs and inline boxes ends (a justified line's stretch shows only
/// there), and what paint draws of it (a cut line with its "…").
pub(super) fn lines(doc: &RinchDocument, root: NodeId) -> Vec<String> {
    let tl = doc.tree.nodes[root.0]
        .text_layout
        .as_ref()
        .expect("the root has a paint layout");
    let painted = tl.painted_lines();
    tl.layout
        .lines()
        .enumerate()
        .map(|(i, l)| {
            let m = l.metrics();
            let ends: Vec<String> = l
                .items()
                .map(|item| match item {
                    parley::PositionedLayoutItem::GlyphRun(g) => {
                        let last = g.positioned_glyphs().last().map(|p| p.x);
                        format!("{:.4}", last.unwrap_or(g.offset()))
                    }
                    parley::PositionedLayoutItem::InlineBox(b) => format!("box {:.4}", b.x),
                })
                .collect();
            format!(
                "{:?} {:?} offset {:.4} indent {:.4} advance {:.4} hanging {:.4} \
                 baseline {:.4} ends {ends:?} painted {:?}",
                // A line of inline boxes alone has no text: its range is
                // not one into the text.
                tl.text_content.get(l.text_range()),
                l.break_reason(),
                m.offset,
                m.indent,
                m.advance,
                m.hanging_advance,
                m.baseline,
                painted.as_ref().map(|p| p[i].clone()),
            )
        })
        .collect()
}

/// `.r`'s widest line, laid out with room to spare.
fn own_width(css: &str, text_s: &str) -> f32 {
    let (doc, _, root) = stretched(css, text_s, 380.0);
    let tl = doc.tree.nodes[root.0].text_layout.as_ref().unwrap();
    tl.layout.width()
}

/// Lay `.r` out at `w1`, move its parent to `w2` (its only change: the root's
/// text and style are untouched), and compare with a document built at `w2`.
/// Returns how many paint layouts the move built.
#[track_caller]
fn move_and_compare(css: &str, text_s: &str, w1: f32, w2: f32) -> u64 {
    assert_eq!(w1.round(), w2.round(), "premise: the same rounded box");
    let (mut doc, parent, root) = stretched(css, text_s, w1);
    doc.tree.perf.reset();
    doc.set_attribute(parent, "style", &format!("width: {w2}px"));
    doc.resolve_layout(VP.0, VP.1);
    let built = doc.tree.perf.end_frame().get(ShapeIfcBuild);
    let (fresh, _, fresh_root) = stretched(css, text_s, w2);
    assert_eq!(
        lines(&doc, root),
        lines(&fresh, fresh_root),
        "{css} {text_s:?}: moved from {w1} to {w2}, the lines are not the ones \
         a layout at {w2} makes"
    );
    built
}

/// The kept case itself: a paragraph that fits on one line, start-aligned,
/// moved by a fraction of a pixel either way, is not built again, and its
/// lines are a fresh build's.
#[test]
fn a_line_that_fits_both_widths_is_kept() {
    let t = "Item 12 of a short list";
    let base = own_width("", t).ceil() + 3.0;
    assert_eq!(move_and_compare("", t, base + 0.1, base + 0.4), 0);
    assert_eq!(move_and_compare("", t, base + 0.4, base + 0.1), 0);
}

/// Text that soft-wraps is kept too when the move leaves every break where
/// it was (#3249, `paint_layout_width_keep_3249_tests`): parley reports the
/// widths its breaking holds at, and these two are inside them.
#[test]
fn a_soft_wrapped_paragraph_whose_breaks_hold_is_kept() {
    let t = "the quick brown fox jumps over the lazy dog again and again";
    assert_eq!(move_and_compare("", t, 150.1, 150.4), 0);
    assert_eq!(move_and_compare("", t, 150.4, 150.1), 0);
}

/// A line that fits the old width and not the new one wraps there, inside
/// the same rounded box, and back.
#[test]
fn a_line_that_no_longer_fits_wraps() {
    // A text whose own width is far enough past a whole pixel that a width
    // on either side of it rounds to the same box.
    let t = (0..40)
        .map(|n| format!("alpha beta {}", "i".repeat(n)))
        .find(|t| (0.15..0.4).contains(&own_width("", t).fract()))
        .expect("some text's width has a usable fraction");
    let own = own_width("", &t);
    let (wide, narrow) = (own.floor() + 0.45, own - 0.1);
    let (doc, _, root) = stretched("", &t, narrow);
    assert_eq!(lines(&doc, root).len(), 2, "premise: it wraps at {narrow}");
    assert_eq!(move_and_compare("", &t, wide, narrow), 1);
    assert_eq!(move_and_compare("", &t, narrow, wide), 1);
}

/// A right-aligned or centred line is placed within the width it is broken
/// at, so a move of a fraction of a pixel moves it, and its layout is built
/// again; so is one in a right-to-left paragraph.
#[test]
fn an_aligned_line_moves_with_the_width() {
    for css in [
        ".r { text-align: right }",
        ".r { text-align: center }",
        ".r { text-align: end }",
        ".r { direction: rtl }",
    ] {
        assert_eq!(move_and_compare(css, "Item 12", 150.1, 150.4), 1, "{css}");
    }
}

/// Text that may not wrap keeps its lines whatever the width, and a line
/// aligned away from the start is aligned within the rounded box: kept, and
/// the same as a fresh build, overflowing or not. A box sized from its text
/// is aligned within the text's own width, which is the width it is broken
/// at, so moving that width off the text's moves the line
/// (`aligned_within`): built again.
#[test]
fn a_line_that_may_not_wrap_is_aligned_within_the_rounded_box() {
    let long = "a nowrap line wider than its box, which overflows it";
    for css in [
        ".r { white-space: nowrap }",
        ".r { white-space: nowrap; text-align: right }",
        ".r { white-space: pre; text-align: center }",
    ] {
        assert_eq!(move_and_compare(css, "Item 12", 150.1, 150.4), 0, "{css}");
        assert_eq!(move_and_compare(css, long, 150.4, 150.1), 0, "{css}");
    }
    let css = ".r { white-space: nowrap; text-align: right }";
    // A text a fraction under a whole pixel: its own width rounds up, so the
    // rounded box leaves the line room to move into.
    let t = (0..40)
        .map(|n| format!("Item {}", "i".repeat(n)))
        .find(|t| (0.55..0.85).contains(&own_width(css, t).fract()))
        .expect("some text's width has a usable fraction");
    let own = own_width(css, &t);
    let off = own.round() + 0.2;
    assert_eq!(move_and_compare(css, &t, own, off), 1);
    assert_eq!(move_and_compare(css, &t, off, own), 1);
}

/// `text-overflow: ellipsis` cuts the lines at the width they are broken at:
/// a root that may cut is built again on any move, and its cut is a fresh
/// build's.
#[test]
fn an_ellipsis_root_is_cut_at_the_new_width() {
    let css = ".r { white-space: nowrap; overflow: hidden; text-overflow: ellipsis }";
    let t = "iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii";
    // Two widths in one rounded box whose cuts differ, so a kept cut would
    // be wrong.
    let cut = |w: f32| {
        let (doc, _, root) = stretched(css, t, w);
        lines(&doc, root)
    };
    let (w1, w2) = (100..140)
        .flat_map(|b| (1..5).map(move |k| (b as f32 + 0.05, b as f32 + 0.05 + 0.1 * k as f32)))
        .find(|&(w1, w2)| cut(w1) != cut(w2))
        .expect("two widths a fraction apart cut the line differently");
    assert_eq!(move_and_compare(css, t, w1, w2), 1);
    assert_eq!(move_and_compare(css, t, w2, w1), 1);
}
