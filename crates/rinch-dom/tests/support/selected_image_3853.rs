//! The scene and Chrome's pixels of #3853, shared by the software painter's
//! `selected_image_3853_tests` and the GPU painter's `gpu_selected_image_3853`
//! (`rinch/tests`, through `#[path]`): a selected `<img>` is tinted by the
//! selection over the image, drawn after it, and its column above and below
//! it is washed once.
//!
//! Chrome 159 (Linux, headless, through Playwright), a 10x10 red `<img>`
//! between `aa` and `bb` in `font: 20px/30px`, all of it selected under
//! `::selection { background: rgba(51, 154, 240, 0.392) }` (rinch's own
//! wash): `175,60,94` over the image (the wash once over red), `175,215,249`
//! above and below it in its column (the wash once over white). Under an
//! opaque `::selection` Chrome draws the tint at 80% (`#00f` over red is
//! `51,0,204`), which rinch's translucent wash never is. Before #3853 rinch
//! drew the wash under the image, which covered it: `255,0,0`.
//!
//! Each case's `<div>` is its own IFC root: the image in it directly, in a
//! `position: relative` span (drawn by the span's own entry, #2819), and
//! `position: relative` itself.

#![allow(dead_code)]

use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::image_cache::DecodedImage;

const FACE: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

pub const W: u32 = 120;
pub const H: u32 = 160;

const IMG: &str = "<img src=r.png style='width: 10px; height: 10px'>";
const REL_IMG: &str =
    "<img src=r.png style='width: 10px; height: 10px; position: relative; top: 0'>";

/// Each case's body, and its `<div>`'s top: the line box is its first 30
/// rows.
fn cases() -> [(String, u32); 3] {
    [
        (format!("aa{IMG}bb"), 10),
        (
            format!("aa<span style='position: relative; left: 7px'>a{IMG}b</span>bb"),
            60,
        ),
        (format!("aa{REL_IMG}bb"), 110),
    ]
}

/// The tint over the red image: rinch's wash once over red.
pub const TINT: [u8; 3] = [175, 60, 94];
/// Its column above and below the image: the wash once over white.
pub const WASH: [u8; 3] = [175, 215, 249];

/// The document: each case's `<div>` at its top, left 10, its text
/// transparent, all of it selected.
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
         div { position: absolute; left: 10px; font: 20px/30px ProbeFace; color: transparent }",
    );
    let body = d.body();
    let html: String = cases()
        .iter()
        .enumerate()
        .map(|(i, (b, top))| format!("<div id=c{i} style='top: {top}px'>{b}</div>"))
        .collect();
    d.set_inner_html(body, &html);
    d.resolve_layout(W as f32, H as f32);
    for i in 0..cases().len() {
        let root = rinch_dom::testing::query_selector(&d.tree, &format!("#c{i}"))[0];
        let len = d
            .tree
            .get(root)
            .unwrap()
            .text_layout
            .as_ref()
            .unwrap()
            .text_content
            .len();
        d.set_read_only_selection(root, &[(0, len)]);
    }
    d.resolve_layout(W as f32, H as f32);
    d
}

/// What `px` (`w` device px wide, painted at `scale`) gets wrong, a line per
/// case: a pixel of the image that is not tinted, or a row of its column
/// above or below it that is not washed once.
pub fn misses(px: &[[u8; 4]], w: u32, scale: f64) -> Vec<String> {
    let near = |p: [u8; 4], q: [u8; 3]| (0..3).all(|i| p[i].abs_diff(q[i]) <= 3);
    let at = |x: u32, y: u32| px[(y * w + x) as usize];
    let dev = |v: u32| (v as f64 * scale).round() as u32;
    let mut bad = Vec::new();
    for (i, (body, top)) in cases().iter().enumerate() {
        let (y0, y1) = (dev(*top), dev(top + 30));
        // The image: the pixels of the line box that are not washed white or
        // gray (red, tinted or not).
        let image: Vec<(u32, u32)> = (y0..y1)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let p = at(x, y);
                p[0] > 120 && p[1] < 150
            })
            .collect();
        let (Some(l), Some(r)) = (
            image.iter().map(|p| p.0).min(),
            image.iter().map(|p| p.0).max(),
        ) else {
            bad.push(format!("case {i} {body:?}: no image"));
            continue;
        };
        let (t, b) = (
            image.iter().map(|p| p.1).min().unwrap(),
            image.iter().map(|p| p.1).max().unwrap(),
        );
        // Inside its edges, which are antialiased at a fractional left.
        let untinted: Vec<_> = image
            .iter()
            .filter(|&&(x, y)| x > l && x < r && y > t && y < b && !near(at(x, y), TINT))
            .map(|&(x, y)| at(x, y))
            .collect();
        if let Some(p) = untinted.first() {
            bad.push(format!(
                "case {i} {body:?}: {} image px not the tint {TINT:?}, e.g. {p:?}",
                untinted.len()
            ));
        }
        for (what, y) in [("above", y0 + 1), ("below", y1 - 2)] {
            let off: Vec<_> = (l + 1..r)
                .map(|x| at(x, y))
                .filter(|&p| !near(p, WASH))
                .collect();
            if let Some(p) = off.first() {
                bad.push(format!(
                    "case {i} {body:?}: its column {what} it at row {y} is {p:?}, not the wash {WASH:?}"
                ));
            }
        }
    }
    bad
}
