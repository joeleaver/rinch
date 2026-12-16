//! #3826: a selection over a line that mixes fonts is cut where the content
//! area of its text changes. Each piece covers the line box, and where its
//! own text's content area stands out of that box (a `line-height` smaller
//! than the font), that area: the primary font's ascent and descent, each
//! rounded, around the baseline the text stands on, which `vertical-align`
//! moves. At a `line-height` that holds the text every piece is the line box
//! and the line is one rect.
//!
//! Every expected value is Chrome 159's (Linux, headless, through
//! Playwright), the bundled faces loaded with `@font-face` under the same
//! family names, each `<div>` absolutely placed at (20, 20), its text
//! transparent, the whole of it selected (`::selection` in a solid colour),
//! the rows of each piece read off a screenshot column by column. At 20px
//! Inter's content area is 19 + 5, the Rinch Axis Test face's 16 + 4, Space
//! Grotesk's 20 + 6; the axis face has no `y`, so in `AxisFace, InterT` a `y`
//! is Inter's.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");

/// A document holding `<div style="{div}">{body}</div>` at (20, 20), laid
/// out, and the div.
fn scene(div: &str, body: &str) -> (RinchDocument, NodeId) {
    let mut d = RinchDocument::new();
    for (bytes, family) in [(AXIS, "AxisFace"), (INTER, "InterT"), (GROTESK, "Grotesk")] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some(family),
                ..Default::default()
            }),
        );
    }
    d.load_css("html, body { margin: 0; background: #fff }");
    let b = d.body();
    d.set_inner_html(
        b,
        &format!(
            "<div id=root style=\"position: absolute; top: 20px; left: 20px; \
             color: transparent; {div}\">{body}</div>"
        ),
    );
    d.resolve_layout(300.0, 140.0);
    let root = rinch_dom::testing::query_selector(&d.tree, "#root")[0];
    (d, NodeId(root))
}

/// The selection rects over the first `len` bytes of the div, each as its
/// rows `(top, bottom)` from the div's top, left to right.
fn piece_rows(div: &str, body: &str, len: usize) -> Vec<(f32, f32)> {
    let (d, root) = scene(div, body);
    let rects = d.query_selection_rects(root.0, 0, len);
    // The pieces of one line meet: each starts where the one before it ends.
    for w in rects.windows(2) {
        assert!(
            (w[0].0 + w[0].2 - w[1].0).abs() < 0.01,
            "{body}: pieces apart: {rects:?}"
        );
    }
    rects.iter().map(|&(_, y, _, h)| (y, y + h)).collect()
}

/// A line mixing fonts at `line-height: 10px` is one piece per font, each
/// its own content area (the module docs for Chrome's setup).
#[test]
fn a_small_line_is_cut_where_its_texts_content_area_changes() {
    type Case = (
        &'static str,
        &'static str,
        &'static str,
        usize,
        &'static [(f32, f32)],
    );
    let cases: &[Case] = &[
        // The issue's case: Inter's 19 + 5 around a baseline 12 down, then
        // Space Grotesk's 20 + 6. One rect over both was -8..18.
        (
            "Inter then Space Grotesk",
            "font: 20px/10px InterT",
            "aaa<span style=\"font-family: Grotesk\">yyy</span>",
            6,
            &[(-7.0, 17.0), (-8.0, 18.0)],
        ),
        // A `y` an axis-face span holds is Inter's glyph and the axis
        // face's content area, 16 + 4.
        (
            "a fallback glyph between",
            "font: 20px/10px InterT",
            "aaa<span style=\"font-family: AxisFace, InterT\">yyy</span>bbb",
            9,
            &[(-7.0, 17.0), (-4.0, 16.0), (-7.0, 17.0)],
        ),
        // A 12px span's content area (12 + 3) around the baseline, 12
        // down: 0..15, past the line box's bottom.
        (
            "a smaller span",
            "font: 20px/10px InterT",
            "aaa<span style=\"font-size: 12px\">yyy</span>bbb",
            9,
            &[(-7.0, 17.0), (0.0, 15.0), (-7.0, 17.0)],
        ),
        // A 30px span (29 + 7) moves the baseline 16 down.
        (
            "a larger span",
            "font: 20px/10px InterT",
            "aaa<span style=\"font-size: 30px\">yyy</span>bbb",
            9,
            &[(-3.0, 21.0), (-13.0, 23.0), (-3.0, 21.0)],
        ),
        // Raised 10px: the line box is 0..20, its baseline 22 down, the
        // raised text's 12. Each piece is the box grown by its own text.
        (
            "a raised span",
            "font: 20px/10px InterT",
            "aaa<span style=\"vertical-align: 10px\">yyy</span>bbb",
            9,
            &[(0.0, 27.0), (-7.0, 20.0), (0.0, 27.0)],
        ),
        // At 22px the line box (0..22) is a pixel short of Inter's 24 and
        // two of Space Grotesk's 26.
        (
            "a 22px line",
            "font: 20px/22px InterT",
            "aaa<span style=\"font-family: Grotesk\">yyy</span>",
            6,
            &[(-1.0, 23.0), (-2.0, 24.0)],
        ),
        // At `normal` the line box (Space Grotesk's 26 makes it 0..26)
        // holds both: one rect.
        (
            "a normal line",
            "font: 20px InterT",
            "aaa<span style=\"font-family: Grotesk\">yyy</span>",
            6,
            &[(0.0, 26.0)],
        ),
    ];
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|&(name, div, body, len, want)| {
            let got = piece_rows(div, body, len);
            (got != want).then(|| format!("{name}: {got:?}, Chrome {want:?}"))
        })
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The pieces of a selection that starts or ends inside a stretch of one
/// font are cut at the selection's own ends: `aa` then `yy` of
/// `aaa<span>yyy</span>` is two pieces, from the first `a`'s right edge.
#[test]
fn a_part_of_a_line_is_cut_inside_the_selection() {
    let (d, root) = scene(
        "font: 20px/10px InterT",
        "aaa<span style=\"font-family: Grotesk\">yyy</span>",
    );
    let whole = d.query_selection_rects(root.0, 0, 6);
    let part = d.query_selection_rects(root.0, 1, 5);
    let rows: Vec<(f32, f32)> = part.iter().map(|&(_, y, _, h)| (y, y + h)).collect();
    assert_eq!(rows, vec![(-7.0, 17.0), (-8.0, 18.0)], "{part:?}");
    assert!(part[0].0 > whole[0].0, "starts after the first a: {part:?}");
    assert!(
        (part[0].0 + part[0].2 - whole[1].0).abs() < 0.01,
        "cut where Space Grotesk starts: {part:?} against {whole:?}"
    );
    let end = part[1].0 + part[1].2;
    assert!(
        end < whole[1].0 + whole[1].2,
        "ends before the last y: {part:?}"
    );
}

/// A bare layout, asked with no element's primary font, cannot tell a
/// fallback face from a styled one, so it is not cut by its runs' fonts:
/// its line is one rect, the union of their content areas (the line of the
/// issue's case, -8..18). A fallback face taller than the line cut a
/// right-to-left line into five pieces where the host's Hebrew face was
/// 1px taller than Inter (`inline_edge_room_1426_tests`).
#[test]
fn a_bare_layout_is_not_cut_by_its_runs_fonts() {
    let (d, root) = scene(
        "font: 20px/10px InterT",
        "aaa<span style=\"font-family: Grotesk\">yyy</span>",
    );
    let n = d.tree.get(root.0).unwrap();
    let il = n.text_layout.as_ref().unwrap();
    for rects in [
        rinch_dom::text_query::selection_rects_for_layout(&il.layout, 0, 6),
        rinch_dom::text_query::selection_rects_with_boxes(&il.layout, 0, 6, &[]),
    ] {
        let rows: Vec<(f32, f32)> = rects.iter().map(|&(_, y, _, h)| (y, y + h)).collect();
        assert_eq!(rows, [(-8.0, 18.0)], "{rects:?}");
    }
}
