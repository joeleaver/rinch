//! #3839: a selection's highlight leaves out what lies between its text and
//! is not text: an inline element's padding, border and margin (its edge
//! boxes), and every atomic inline but an `<img>`, which is highlighted over
//! its column the line box tall. The editor, which names the boxes it
//! selected (#1120), highlights those and leaves the edges out too.
//!
//! Every expected value is Chrome 159's (Linux, headless, through
//! Playwright), Inter loaded with `@font-face` as `InterT`, each `<div>`
//! absolutely placed at (20, 20), its text transparent, the whole of it
//! selected with `::selection` in a solid colour, the columns and rows of the
//! highlight read off a screenshot. Chrome paints its selection over a
//! selected `<img>` at 80% (a red image under a blue selection is
//! `51,0,204`), the image's border box wide (its margin left out, which
//! rinch's lines do not yet give an atomic inline, #1405) and the line box
//! tall; over an `<svg>`, a `<canvas>`, an `<input>`, a `<button>`
//! or an inline-block it paints nothing.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;

const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

/// A document holding `<div style="{div}">{body}</div>`, laid out, and the
/// div.
fn scene(div: &str, body: &str) -> (RinchDocument, NodeId) {
    let mut d = RinchDocument::new();
    d.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(INTER)),
        Some(FontInfoOverride {
            family_name: Some("InterT"),
            ..Default::default()
        }),
    );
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

/// Each rect as `(left, right, top, bottom)`, rounded to whole pixels as a
/// screenshot's columns and rows are.
fn spans(rects: &[(f32, f32, f32, f32)]) -> Vec<(i32, i32, i32, i32)> {
    rects
        .iter()
        .map(|&(x, y, w, h)| {
            (
                x.round() as i32,
                (x + w).round() as i32,
                y.round() as i32,
                (y + h).round() as i32,
            )
        })
        .collect()
}

/// The read-only highlight of the whole of the div, or of `range`.
fn highlight(div: &str, body: &str, range: Option<(usize, usize)>) -> Vec<(i32, i32, i32, i32)> {
    let (d, root) = scene(div, body);
    let len = d
        .tree
        .get(root.0)
        .unwrap()
        .text_layout
        .as_ref()
        .unwrap()
        .text_content
        .len();
    let (a, b) = range.unwrap_or((0, len));
    spans(&d.query_selection_rects(root.0, a, b))
}

type Case = (
    &'static str,
    &'static str,
    Option<(usize, usize)>,
    &'static [(i32, i32, i32, i32)],
);

fn check(cases: &[Case]) {
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|&(div, body, range, want)| {
            let got = highlight(div, body, range);
            (got != want).then(|| format!("{div} {body}:\n  rinch  {got:?}\n  Chrome {want:?}"))
        })
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

const SMALL: &str = "font: 20px/10px InterT";
const TALL: &str = "font: 20px/30px InterT";

/// An inline element's padding, border and margin between selected text
/// are left out, at a `line-height` that holds the text and at one that
/// does not (the issue's case, where each piece is Inter's content area).
#[test]
fn a_selection_leaves_out_an_inline_elements_edges() {
    check(&[
        (
            SMALL,
            "aaa<span style='padding: 0 10px'>yyy</span>bbb",
            None,
            &[(0, 34, -7, 17), (44, 77, -7, 17), (87, 124, -7, 17)],
        ),
        (
            TALL,
            "aaa<span style='padding: 0 10px'>yyy</span>bbb",
            None,
            &[(0, 34, 0, 30), (44, 77, 0, 30), (87, 124, 0, 30)],
        ),
        (
            TALL,
            "aaa<span style='border: 0 solid red; border-width: 0 6px; margin: 0 4px'>yyy</span>bbb",
            None,
            &[(0, 34, 0, 30), (44, 77, 0, 30), (87, 124, 0, 30)],
        ),
        // An element holding no text: its padding is a gap of its own.
        (
            TALL,
            "aaa<span style='padding: 0 10px'></span>bbb",
            None,
            &[(0, 34, 0, 30), (54, 90, 0, 30)],
        ),
        // A range from inside `aaa` to inside `yyy` (bytes 1..5).
        (
            TALL,
            "aaa<span style='padding: 0 10px'>yyy</span>bbb",
            Some((1, 5)),
            &[(11, 34, 0, 30), (44, 66, 0, 30)],
        ),
    ]);
}

/// An atomic inline the range passes over is left out, unless it is an
/// `<img>`: then its column is highlighted the line box tall (Chrome's
/// `0..12` at `20px/10px`, where the image's 10px stand on the baseline 12
/// down), not the text's content area.
#[test]
fn a_selection_leaves_out_atomic_inlines_but_an_image() {
    check(&[
        (
            SMALL,
            "aaa<span style='display: inline-block; width: 10px; height: 5px'></span>bbb",
            None,
            &[(0, 34, -7, 17), (44, 80, -7, 17)],
        ),
        (
            TALL,
            "aaa<span style='display: inline-flex; width: 10px; height: 10px'></span>bbb",
            None,
            &[(0, 34, 0, 30), (44, 80, 0, 30)],
        ),
        (
            TALL,
            "aaa<svg width=10 height=10></svg>bbb",
            None,
            &[(0, 34, 0, 30), (44, 80, 0, 30)],
        ),
        (
            TALL,
            "aaa<button style='width: 10px; height: 10px; padding: 0; border: 0'></button>bbb",
            None,
            &[(0, 34, 0, 30), (44, 80, 0, 30)],
        ),
        // An inline-block's own text is its own formatting context's
        // selection; the outer line's highlight leaves the whole box out.
        (
            TALL,
            "aaa<span style='display: inline-block; width: 30px'>cc</span>bbb",
            None,
            &[(0, 34, 0, 30), (64, 100, 0, 30)],
        ),
        (
            TALL,
            "aaa<img style='width: 10px; height: 10px'>bbb",
            None,
            &[(0, 80, 0, 30)],
        ),
        (
            SMALL,
            "aaa<img style='width: 10px; height: 10px'>bbb",
            None,
            &[(0, 34, -7, 17), (34, 44, 0, 12), (44, 80, -7, 17)],
        ),
        // A range ending before it.
        (
            TALL,
            "aaa<img style='width: 10px; height: 10px'>bbb",
            Some((1, 3)),
            &[(11, 34, 0, 30)],
        ),
    ]);
}

/// A right-to-left paragraph leaves the padding out as a left-to-right one
/// does, and so does a right-to-left run inside left-to-right text. Inter
/// has no Hebrew, so the faces drawing it are the host's, in Chrome and here
/// alike: what is pinned is the gaps between the pieces, the padding's 10px
/// and the inline-block's 10px (Chrome 159: `104..124, 134..161, 171..200`;
/// `0..46, 56..74, 84..146`; `0..46, 56..118`).
#[test]
fn a_bidi_selection_leaves_out_an_inline_elements_edges() {
    let cases: &[(&str, &str, &[i32])] = &[
        (
            "font: 20px/30px InterT; direction: rtl; width: 200px",
            "אאא<span style='padding: 0 10px'>בבב</span>גגג",
            &[10, 10],
        ),
        (
            TALL,
            "aaa אא<span style='padding: 0 10px'>בב</span>ג bbb",
            &[10, 10],
        ),
        (
            TALL,
            "aaa אא<span style='display: inline-block; width: 10px; height: 5px'></span>ג bbb",
            &[10],
        ),
    ];
    for &(div, body, want) in cases {
        let got = highlight(div, body, None);
        let gaps: Vec<i32> = got.windows(2).map(|w| w[1].0 - w[0].1).collect();
        assert_eq!(gaps, want, "{body}: {got:?}");
    }
}

/// The editor's path (#1120) leaves an element's padding out, as Chrome
/// does in a `contenteditable`, and highlights the boxes it names selected.
#[test]
fn the_editors_selection_leaves_out_edges_and_covers_its_boxes() {
    let (d, root) = scene(TALL, "aaa<span style='padding: 0 10px'>yyy</span>bbb");
    let got = spans(&d.query_selection_rects_with_boxes(root.0, 0, 9, &[]));
    assert_eq!(got, [(0, 34, 0, 30), (44, 77, 0, 30), (87, 124, 0, 30)]);
    let body = "aaa<span id=b style='display: inline-block; width: 10px; height: 5px'></span>bbb";
    let (d, root) = scene(TALL, body);
    let b = rinch_dom::testing::query_selector(&d.tree, "#b")[0];
    let got = spans(&d.query_selection_rects_with_boxes(root.0, 0, 6, &[b]));
    assert_eq!(got, [(0, 80, 0, 30)], "the named box is highlighted");
    let got = spans(&d.query_selection_rects_with_boxes(root.0, 0, 6, &[]));
    assert_eq!(
        got,
        [(0, 34, 0, 30), (44, 80, 0, 30)],
        "an unnamed one is not"
    );
}
