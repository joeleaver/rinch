//! #3838: the outline of an inline element takes in the fragments of every
//! inline element under it that has a paint layer of its own — a
//! `position: relative` one where its offset moved it, a `sticky` one, a
//! static one with an `opacity` — each its own font's content area grown by
//! its padding and border. Before, the outline was drawn round the outer
//! element's own fragments alone, so the moved text of
//! `a<span style="position: relative; top: 30px">b</span>` stood outside it.
//!
//! The expected pixels are **Chrome 159's**, from a headless screenshot at
//! 1x of the same pages (`PAGE_1`, `PAGE_2`, the text in this crate's Inter,
//! loaded by Chrome through `@font-face` from the same file, and transparent
//! so the outline is the only ink): each case's dark runs (luminance under
//! 100) in its own region, listed where they change. What Chrome draws:
//!
//! - a relative descendant's fragment, moved by its offset, ringed apart
//!   from the outer's (`a<b moved>`), or as one shape with it where their
//!   bands meet (its padding and border make it larger);
//! - a non-positioned span between them changes nothing; nested relative
//!   spans each add their own fragment, at their composed offsets;
//! - a layered span that is not moved still adds its own fragment: a 40px
//!   one (relative, `sticky` or `opacity: .5`) rings its 40px font box with
//!   the outer's 20px one; a 40px span with no layer is inside the outer's
//!   line box and adds nothing, and a padded one adds only its padding on
//!   the line, which the outer's fragment takes in as its content;
//! - an inline-block in a moved span is ringed with the span's own font box
//!   (the box itself moved by #3829's fix), 5px below the box (Inter's
//!   descent);
//! - a relative span over two lines adds a fragment per line.

use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

pub(super) const W: u32 = 320;
pub(super) const H: u32 = 420;

const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

const CSS: &str = "html, body { margin: 0; background: #fff; }
     div { position: absolute; width: 140px; font: 20px ProbeFace; color: transparent; }
     .o { outline: 2px solid #000; }
     .r { position: relative; top: 30px; left: 20px; }";

const PAGE_1: &str = r#"
<div style="top:10px;left:10px"><span class="o">a<span class="r">b</span></span></div>
<div style="top:10px;left:160px"><span class="o">a<span class="r" style="padding:3px;border:2px solid transparent">b</span></span></div>
<div style="top:110px;left:10px"><span class="o">a<span>c<span class="r">b</span></span></span></div>
<div style="top:110px;left:160px"><span class="o">a<span style="position:relative;top:15px">c<span style="position:relative;top:20px;left:10px">b</span></span></span></div>
<div style="top:210px;left:10px"><span class="o">a<span style="position:relative;font-size:40px">b</span></span></div>
<div style="top:210px;left:160px"><span class="o">a<span class="r"><span style="display:inline-block;width:10px;height:30px"></span></span></span></div>
<div style="top:310px;left:10px"><span class="o" style="position:relative;top:5px">a<span class="r">b</span></span></div>
<div style="top:310px;left:160px"><span class="o">a<span class="r" style="font-size:10px">b</span></span></div>
"#;

const PAGE_2: &str = r#"
<div style="top:10px;left:10px"><span class="o">a<span style="opacity:.5;font-size:40px">b</span></span></div>
<div style="top:10px;left:160px"><span class="o">a<span style="position:sticky;font-size:40px">b</span></span></div>
<div style="top:110px;left:10px"><span class="o">a<span style="padding:8px;border:2px solid transparent">b</span></span></div>
<div style="top:110px;left:160px"><span class="o">a<span style="position:relative;top:30px">b<span style="font-size:40px">c</span></span></span></div>
<div style="top:210px;left:10px;width:40px"><span class="o">a<span style="position:relative;top:4px;left:3px">bb cc</span></span></div>
<div style="top:210px;left:160px"><span class="o">a<span style="position:relative;top:30px;outline:2px solid #000">b</span></span></div>
"#;

/// The page's regions, `(x0, x1, y0, y1)`: two columns of 100px rows.
pub(super) const REGIONS: [(u32, u32, u32, u32); 8] = [
    (0, 155, 0, 105),
    (155, 320, 0, 105),
    (0, 155, 105, 205),
    (155, 320, 105, 205),
    (0, 155, 205, 305),
    (155, 320, 205, 305),
    (0, 155, 305, 420),
    (155, 320, 305, 420),
];

pub(super) type Changes = Vec<(u32, Vec<(u32, u32)>)>;

/// One case's Chrome rows: the index of its region in [`REGIONS`], and its
/// dark runs where they change.
pub(super) type Case = (usize, &'static [(u32, &'static [(u32, u32)])]);

/// A document of `markup` over this file's `CSS`, with Inter registered as
/// `ProbeFace`, laid out at the page's size.
pub(super) fn document(markup: &str) -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    let registered = doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    assert_eq!(registered.len(), 1, "one file, one family");
    doc.load_css(CSS);
    let b = doc.body();
    doc.set_inner_html(b, markup);
    doc.resolve_layout(W as f32, H as f32);
    doc
}

fn paint(markup: &str) -> Vec<[u8; 4]> {
    let mut doc = document(markup);
    let mut painter = TinySkiaPainter::new(W, H);
    painter.fill_white();
    let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        (W as f32, H as f32),
        &mut doc.font_cx,
        &mut cx,
    );
    painter.pixels().as_chunks::<4>().0.to_vec()
}

fn lum(p: [u8; 4]) -> u32 {
    (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000
}

/// The dark runs of region `(x0, x1, y0, y1)`, row by row, listed where
/// they change.
pub(super) fn changes(px: &[[u8; 4]], (x0, x1, y0, y1): (u32, u32, u32, u32)) -> Changes {
    let mut out: Changes = Vec::new();
    for y in y0..y1 {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for x in x0..x1 {
            if lum(px[(y * W + x) as usize]) < 100 {
                match runs.last_mut() {
                    Some(r) if r.1 + 1 == x => r.1 = x,
                    _ => runs.push((x, x)),
                }
            }
        }
        if out.last().is_none_or(|(_, last)| *last != runs) {
            out.push((y, runs));
        }
    }
    out
}

pub(super) fn expected(table: &[(u32, &[(u32, u32)])]) -> Changes {
    table.iter().map(|&(y, r)| (y, r.to_vec())).collect()
}

/// Checks `page`'s cases (one per markup line) against `chrome`, each table
/// with the index of its region in [`REGIONS`].
pub(super) fn check(page: &str, chrome: &[Case]) {
    let px = paint(page);
    let cases: Vec<&str> = page.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(cases.len(), chrome.len(), "a table per case");
    let mut wrong = Vec::new();
    for (i, &(region, table)) in chrome.iter().enumerate() {
        let got = changes(&px, REGIONS[region]);
        if got != expected(table) {
            wrong.push(format!(
                "{}\n  rinch:  {got:?}\n  chrome: {table:?}",
                cases[i]
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[rustfmt::skip]
const CHROME_1: &[Case] = &[
    (0, &[(0, &[]), (8, &[(8, 34)]), (10, &[(8, 9), (33, 34)]), (34, &[(8, 34)]), (36, &[]), (38, &[(39, 54)]), (40, &[(39, 40), (53, 54)]), (64, &[(39, 54)]), (66, &[])]),
    (1, &[(0, &[]), (8, &[(158, 194)]), (10, &[(158, 159), (193, 194)]), (33, &[(158, 159), (193, 214)]), (34, &[(158, 190), (193, 214)]), (35, &[(158, 190), (213, 214)]), (36, &[(189, 190), (213, 214)]), (69, &[(189, 214)]), (71, &[])]),
    (2, &[(105, &[]), (108, &[(8, 46)]), (110, &[(8, 9), (45, 46)]), (134, &[(8, 46)]), (136, &[]), (138, &[(51, 66)]), (140, &[(51, 52), (65, 66)]), (164, &[(51, 66)]), (166, &[])]),
    (3, &[(105, &[]), (108, &[(158, 196)]), (110, &[(158, 159), (195, 196)]), (134, &[(158, 170), (195, 196)]), (136, &[(169, 170), (195, 196)]), (143, &[(169, 170), (195, 206)]), (145, &[(169, 170), (205, 206)]), (149, &[(169, 192), (205, 206)]), (151, &[(191, 192), (205, 206)]), (169, &[(191, 206)]), (171, &[])]),
    (4, &[(205, &[]), (208, &[(19, 47)]), (210, &[(19, 20), (46, 47)]), (228, &[(8, 20), (46, 47)]), (230, &[(8, 9), (46, 47)]), (254, &[(8, 20), (46, 47)]), (256, &[(19, 20), (46, 47)]), (259, &[(19, 47)]), (261, &[])]),
    (5, &[(205, &[]), (219, &[(158, 182)]), (221, &[(158, 159), (181, 182)]), (238, &[(158, 159), (181, 182), (189, 202)]), (240, &[(158, 159), (181, 182), (189, 190), (201, 202)]), (245, &[(158, 182), (189, 190), (201, 202)]), (247, &[(189, 190), (201, 202)]), (275, &[(189, 202)]), (277, &[])]),
    (6, &[(305, &[]), (313, &[(8, 34)]), (315, &[(8, 9), (33, 34)]), (339, &[(8, 34)]), (341, &[]), (343, &[(39, 54)]), (345, &[(39, 40), (53, 54)]), (369, &[(39, 54)]), (371, &[])]),
    (7, &[(305, &[]), (308, &[(158, 178)]), (310, &[(158, 159), (177, 178)]), (334, &[(158, 178)]), (336, &[]), (347, &[(189, 198)]), (349, &[(189, 190), (197, 198)]), (361, &[(189, 198)]), (363, &[])]),
];

#[rustfmt::skip]
const CHROME_2: &[Case] = &[
    (0, &[(0, &[]), (8, &[(19, 47)]), (10, &[(19, 20), (46, 47)]), (28, &[(8, 20), (46, 47)]), (30, &[(8, 9), (46, 47)]), (54, &[(8, 20), (46, 47)]), (56, &[(19, 20), (46, 47)]), (59, &[(19, 47)]), (61, &[])]),
    (1, &[(0, &[]), (8, &[(169, 197)]), (10, &[(169, 170), (196, 197)]), (28, &[(158, 170), (196, 197)]), (30, &[(158, 159), (196, 197)]), (54, &[(158, 170), (196, 197)]), (56, &[(169, 170), (196, 197)]), (59, &[(169, 197)]), (61, &[])]),
    (2, &[(105, &[]), (108, &[(8, 54)]), (110, &[(8, 9), (53, 54)]), (134, &[(8, 54)]), (136, &[])]),
    (3, &[(105, &[]), (128, &[(158, 207)]), (130, &[(158, 159), (206, 207)]), (154, &[(158, 207)]), (156, &[]), (158, &[(169, 207)]), (160, &[(169, 170), (206, 207)]), (184, &[(169, 207)]), (186, &[])]),
    (4, &[(205, &[]), (208, &[(8, 47)]), (210, &[(8, 9), (46, 47)]), (212, &[(8, 9), (46, 50)]), (214, &[(8, 9), (49, 50)]), (238, &[(8, 9), (36, 50)]), (240, &[(8, 9), (36, 37)]), (258, &[(8, 12), (36, 37)]), (260, &[(11, 12), (36, 37)]), (262, &[(11, 37)]), (264, &[])]),
    (5, &[(205, &[]), (208, &[(158, 184)]), (210, &[(158, 159), (183, 184)]), (234, &[(158, 184)]), (236, &[]), (238, &[(169, 184)]), (240, &[(169, 170), (183, 184)]), (264, &[(169, 184)]), (266, &[])]),
];

/// Relative descendants, moved, nested, padded, holding an inline-block, in
/// a moved outer and in a smaller font: Chrome 159's rows (`PAGE_1`).
#[test]
fn an_outline_takes_in_relative_descendants_where_they_are_drawn() {
    check(PAGE_1, CHROME_1);
}

/// Layered descendants that are not moved (`opacity`, `sticky`), spans with
/// no layer (padded) that add nothing, a relative span over a larger
/// unlayered one, wrapped over two lines, and outlined itself: Chrome 159's
/// rows (`PAGE_2`).
#[test]
fn an_outline_takes_in_layered_descendants_and_no_others() {
    check(PAGE_2, CHROME_2);
}

/// The fragment takes in an inner element's edge boxes for a background as
/// well: Chrome 159 fills `a<span style="padding: 0 8px; margin-right: 4px">
/// b</span>`'s outer background out to the inner one's margin, where the
/// glyphs end 12px before it.
const PAGE_3: &str = r#"
<div style="top:10px;left:10px"><span style="background:#000">a<span style="padding:0 8px;margin-right:4px">b</span></span></div>
"#;

#[rustfmt::skip]
const CHROME_3: &[Case] = &[
    (0, &[(0, &[]), (10, &[(10, 52)]), (34, &[])]),
];

#[test]
fn a_background_takes_in_an_inner_elements_edge_boxes() {
    check(PAGE_3, CHROME_3);
}
