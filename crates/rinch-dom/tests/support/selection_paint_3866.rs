//! The scene and Chrome's pixels of #3866, #3867 and #3868, shared by the
//! software painter's `selection_paint_3866_tests` and the GPU painter's
//! `gpu_selection_paint_3866` (`rinch/tests`, through `#[path]`).
//!
//! Chrome 159 (Linux, headless, through Playwright), a 10x10 red `<img>` and
//! some text in `font: 20px/30px`, all selected under rinch's own wash:
//! an image moved by a `position: relative` span has its column at the image's
//! `x`, over both the line box (which stays) and the image; a `transform` moves the
//! whole column; `opacity: 0` draws neither, `opacity: 0.5` halves both
//! (`215,235,252` and `214,156,173`); a zero-height block is washed as any
//! other.

#![allow(dead_code)]

use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::image_cache::DecodedImage;

const FACE: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

/// Wide, so the damage of a selection change is not a large part of the frame
/// (which is then repainted whole).
pub const W: u32 = 500;
pub const H: u32 = 420;

const WASH: [u8; 3] = [175, 215, 249];
const TINT: [u8; 3] = [175, 60, 94];
const WHITE: [u8; 3] = [255, 255, 255];

/// Each case's `<div>`: its extra style, its image's, and its top.
const CASES: [(&str, &str, u32); 5] = [
    // In a moved `position: relative` span (the case below).
    ("", "", 10),
    ("", "transform: translate(60px, 8px)", 100),
    ("", "opacity: 0", 170),
    ("", "opacity: 0.5", 230),
    ("height: 0; width: 100px", "", 300),
];

/// The document, with nothing selected.
pub fn document() -> RinchDocument {
    let mut d = RinchDocument::new();
    d.font_cx.collection.register_fonts(
        parley::fontique::Blob::new(std::sync::Arc::new(FACE)),
        Some(parley::fontique::FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    let red = [255u8, 0, 0, 255].repeat(100);
    d.tree
        .image_cache
        .insert_decoded("r.png".to_string(), DecodedImage::new(red, 10, 10));
    d.load_css(
        "html, body { margin: 0; background: #fff }
         div { position: absolute; left: 10px; font: 20px/30px ProbeFace; color: transparent }
         img { width: 10px; height: 10px }",
    );
    let body = d.body();
    let html: String = CASES
        .iter()
        .enumerate()
        .map(|(i, (div, img, top))| {
            let mut img = format!("<img id=i{i} src=r.png style='{img}'>");
            if i == 0 {
                img =
                    format!("<span style='position: relative; left: 60px; top: 40px'>{img}</span>");
            }
            format!("<div id=c{i} style='top: {top}px; {div}'>{img}bb</div>")
        })
        .collect();
    d.set_inner_html(body, &html);
    d.resolve_layout(W as f32, H as f32);
    d
}

fn id(d: &RinchDocument, sel: &str) -> u64 {
    rinch_dom::testing::query_selector(&d.tree, sel)[0]
}

/// Select all of every case's text, or none of it.
pub fn select(d: &mut RinchDocument, on: bool) {
    for i in 0..CASES.len() {
        let root = id(d, &format!("#c{i}"));
        let len = d
            .tree
            .get(root)
            .unwrap()
            .text_layout
            .as_ref()
            .unwrap()
            .text_content
            .len();
        let all = [(0, len)];
        d.set_read_only_selection(root, if on { &all } else { &[] });
    }
    d.resolve_layout(W as f32, H as f32);
}

/// What `px` (`w` device px wide, painted at `scale`, all selected) gets
/// wrong, a line per probe.
pub fn misses(d: &RinchDocument, px: &[[u8; 4]], w: u32, scale: f64) -> Vec<String> {
    let mut bad = Vec::new();
    let mut probe = |case: usize, what: &str, x: f32, y: f32, want: [u8; 3]| {
        let at = |v: f32| (f64::from(v) * scale) as u32;
        let p = px[(at(y) * w + at(x)) as usize];
        if (0..3).any(|i| p[i].abs_diff(want[i]) > 3) {
            bad.push(format!(
                "case {case}, {what} at ({x}, {y}): {p:?}, not {want:?}"
            ));
        }
    };
    // The image's middle where it is drawn, in CSS px.
    let image = |case: usize, dx: f32, dy: f32| {
        let l = d.tree.get(id(d, &format!("#i{case}"))).unwrap().layout;
        (10.0 + l.x + 5.0 + dx, CASES[case].2 as f32 + l.y + 5.0 + dy)
    };
    let top = |case: usize| CASES[case].2 as f32;

    // Moved by the span's `left` and `top` (the layout holds both).
    let (x, y) = image(0, 0.0, 0.0);
    probe(0, "the image", x, y, TINT);
    probe(0, "its column in the line box", x, top(0) + 2.0, WASH);
    probe(0, "its column under the line box", x, top(0) + 35.0, WASH);
    probe(0, "where it was laid out", 15.0, top(0) + 2.0, WHITE);
    // Transformed: the column goes with it.
    let (x, y) = image(1, 60.0, 8.0);
    probe(1, "the image", x, y, TINT);
    probe(1, "above its column", x, top(1) + 3.0, WHITE);
    probe(1, "its column", x, top(1) + 36.0, WASH);
    let (x, y) = image(2, 0.0, 0.0);
    probe(2, "the image", x, y, WHITE);
    probe(2, "its column", x, top(2) + 2.0, WHITE);
    let (x, y) = image(3, 0.0, 0.0);
    probe(3, "the image", x, y, [214, 156, 173]);
    probe(3, "its column", x, top(3) + 2.0, [215, 235, 252]);
    let (x, y) = image(4, 0.0, 0.0);
    probe(4, "the image", x, y, TINT);
    probe(4, "its column", x, top(4) + 2.0, WASH);
    probe(4, "the text's wash", 28.0, top(4) + 2.0, WASH);
    bad
}
