//! #3851: the edge cases #3838's inline outline left unmeasured, each
//! against **Chrome 159**'s pixels, taken as `inline_outline_layered_3838_tests`
//! takes them (the same harness, CSS and regions; Inter as `ProbeFace`,
//! transparent text, dark runs of luminance under 100). What Chrome draws:
//!
//! - **A `visibility: hidden` layered descendant still adds its fragments**
//!   to its ancestor's outline: a hidden relative span's moved box is ringed
//!   as a visible one's is, and a hidden `opacity` 40px span's font box too.
//!   (Its own background and outline are not drawn.)
//! - **Right-to-left**: a relative span moved by `left: -20px` in a
//!   `direction: rtl` line is ringed where it is drawn, alone or as one shape
//!   with the outer's fragment where its padding and border make the bands
//!   meet; a relative span wrapped over two right-aligned lines adds a
//!   fragment per line; an inner element's edge boxes are in the outer's
//!   background in an RTL line as in an LTR one. (A padded span that ends
//!   the line's Latin run, `a<span padded>b</span>` with nothing after it,
//!   is not here: parley puts its end edge box on the far side of the run,
//!   #3870.)
//! - **An unmoved `font-size: 0` span** draws its background and outline
//!   round its padding and border alone, centred on the line's baseline: its
//!   content area is `(0, 0)` there.
//! - **A layered span whose entry is not painted** (a drag ghost of a plain
//!   box: no stacking context of the snapshot holds the span's entry, so its
//!   IFC root draws it, #2819) is ringed as in the document's paint.

use super::inline_outline_layered_3838_tests::{
    Case, H, REGIONS, W, changes, check, document, expected,
};
use rinch_dom::paint::skia_painter::TinySkiaPainter;

const PAGE_4: &str = r#"
<div style="top:10px;left:10px"><span class="o">a<span class="r" style="visibility:hidden">b</span></span></div>
<div style="top:10px;left:160px"><span class="o">a<span style="opacity:.5;font-size:40px;visibility:hidden">b</span></span></div>
<div style="top:110px;left:10px;direction:rtl"><span class="o">a<span class="r" style="left:-20px">b</span></span></div>
<div style="top:110px;left:160px;direction:rtl"><span class="o">a<span class="r" style="left:-20px;padding:3px;border:2px solid transparent">b</span>c</span></div>
<div style="top:210px;left:10px;width:40px;direction:rtl"><span class="o">a<span style="position:relative;top:4px;left:-3px">bb cc</span></span></div>
<div style="top:210px;left:160px;direction:rtl"><span style="background:#000">a<span style="padding:0 8px;margin-right:4px">b</span></span></div>
<div style="top:310px;left:10px">a<span style="font-size:0;padding:5px;background:#000">b</span>c</div>
<div style="top:310px;left:160px">a<span style="font-size:0;padding:5px;border:2px solid transparent;outline:2px solid #000">b</span>c</div>
"#;

#[rustfmt::skip]
const CHROME_4: &[Case] = &[
    (0, &[(0, &[]), (8, &[(8, 34)]), (10, &[(8, 9), (33, 34)]), (34, &[(8, 34)]), (36, &[]), (38, &[(39, 54)]), (40, &[(39, 40), (53, 54)]), (64, &[(39, 54)]), (66, &[])]),
    (1, &[(0, &[]), (8, &[(169, 197)]), (10, &[(169, 170), (196, 197)]), (28, &[(158, 170), (196, 197)]), (30, &[(158, 159), (196, 197)]), (54, &[(158, 170), (196, 197)]), (56, &[(169, 170), (196, 197)]), (59, &[(169, 197)]), (61, &[])]),
    (2, &[(105, &[]), (108, &[(125, 151)]), (110, &[(125, 126), (150, 151)]), (134, &[(125, 151)]), (136, &[]), (138, &[(116, 131)]), (140, &[(116, 117), (130, 131)]), (164, &[(116, 131)]), (166, &[])]),
    (3, &[(105, &[]), (108, &[(253, 301)]), (110, &[(253, 254), (300, 301)]), (133, &[(244, 254), (300, 301)]), (134, &[(244, 254), (269, 301)]), (135, &[(244, 245), (269, 301)]), (136, &[(244, 245), (269, 270)]), (169, &[(244, 270)]), (171, &[])]),
    (4, &[(205, &[]), (208, &[(12, 51)]), (210, &[(12, 13), (50, 51)]), (234, &[(12, 22), (50, 51)]), (236, &[(21, 22), (50, 51)]), (238, &[(21, 23), (50, 51)]), (240, &[(22, 23), (50, 51)]), (258, &[(22, 23), (47, 51)]), (260, &[(22, 23), (47, 48)]), (262, &[(22, 48)]), (264, &[])]),
    (5, &[(205, &[]), (210, &[(257, 299)]), (234, &[])]),
    (6, &[(305, &[]), (324, &[(21, 30)]), (334, &[])]),
    (7, &[(305, &[]), (320, &[(169, 186)]), (322, &[(169, 170), (185, 186)]), (336, &[(169, 186)]), (338, &[])]),
];

/// Hidden layered descendants, right-to-left lines and unmoved
/// `font-size: 0` spans: Chrome 159's rows (`PAGE_4`).
#[test]
fn inline_outline_edge_cases_match_chrome() {
    check(PAGE_4, CHROME_4);
}

/// A drag ghost of a plain box (`position: absolute`, no stacking context)
/// draws its relative spans with their IFC root, as no sequence it paints
/// holds their entries (`layered_entry_is_painted`). Their fragments are
/// still in the outer's outline, where they are drawn, and an outlined
/// relative span is still ringed: the ghost, painted where the box is,
/// draws Chrome 159's rows for the page (`CHROME_1`'s first case, and
/// `CHROME_2`'s sixth moved to this box). The outline's geometry does not
/// read `layered_entry_is_painted`; what this pins is that the root, drawing
/// the spans itself, still draws their outlines and the moved fragments.
#[test]
fn a_ghosts_unpainted_layered_entries_are_in_the_outline() {
    const PAGE: &str = r#"
<div style="top:10px;left:10px"><span class="o">a<span class="r">b</span></span></div>
<div style="top:110px;left:10px"><span class="o">a<span style="position:relative;top:30px;outline:2px solid #000">b</span></span></div>
"#;
    #[rustfmt::skip]
    const CHROME: &[Case] = &[
        (0, &[(0, &[]), (8, &[(8, 34)]), (10, &[(8, 9), (33, 34)]), (34, &[(8, 34)]), (36, &[]), (38, &[(39, 54)]), (40, &[(39, 40), (53, 54)]), (64, &[(39, 54)]), (66, &[])]),
        (2, &[(105, &[]), (108, &[(8, 34)]), (110, &[(8, 9), (33, 34)]), (134, &[(8, 34)]), (136, &[]), (138, &[(19, 34)]), (140, &[(19, 20), (33, 34)]), (164, &[(19, 34)]), (166, &[])]),
    ];
    // The document's paint is Chrome's (the control).
    check(PAGE, CHROME);

    let mut doc = document(PAGE);
    let divs = doc.query_selector_all("div");
    assert_eq!(divs.len(), 2);
    let mut wrong = Vec::new();
    for (div, &(region, table)) in divs.iter().zip(CHROME) {
        let (x, y) = {
            let n = doc.tree.get(div.0).expect("the div");
            (n.layout.x as f64, n.layout.y as f64)
        };
        let mut painter = TinySkiaPainter::new(W, H);
        painter.fill_white();
        let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
        rinch_dom::paint::paint_subtree_at(
            &doc.tree,
            &mut painter,
            div.0,
            1.0,
            (x, y),
            &mut doc.font_cx,
            &mut cx,
        );
        let px = painter.pixels().as_chunks::<4>().0.to_vec();
        let got = changes(&px, REGIONS[region]);
        if got != expected(table) {
            wrong.push(format!(
                "ghost {region}\n  rinch:  {got:?}\n  chrome: {table:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A hidden outlined element draws no outline, though it holds visible
/// text and a visible relative span: Chrome 159 draws nothing on this page.
#[test]
fn a_hidden_element_draws_no_outline() {
    const PAGE: &str = r#"
<div style="top:10px;left:10px"><span class="o" style="visibility:hidden">a<span style="visibility:visible">b</span></span></div>
<div style="top:10px;left:160px"><span class="o" style="visibility:hidden">a<span class="r" style="visibility:visible">b</span></span></div>
"#;
    const CHROME: &[Case] = &[(0, &[(0, &[])]), (1, &[(0, &[])])];
    check(PAGE, CHROME);
}
