//! #3850: an inline element's fragment on a line takes in the boxes it holds
//! there (the atomic inlines in it, #2597, and the edge boxes of the inline
//! elements in it, #3838), and each line reads only its own. A span around a
//! paragraph of padded pills and inline-blocks over many lines is drawn,
//! ringed and hit where it was before the boxes were bucketed by line.
//!
//! The expected rows are what rinch drew before #3850 (the boxes filtered per
//! line), so the tables pin that bucketing changed nothing. The text is
//! transparent, so the wrapper's background and outline are the only ink.

use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

const W: u32 = 240;
const H: u32 = 520;

const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

const CSS: &str = "html, body { margin: 0; background: #fff; }
     div { position: absolute; left: 0; width: 220px; font: 14px/18px ProbeFace; color: transparent; }
     .p { padding: 0 5px; margin: 0 2px; }
     .ib { display: inline-block; width: 12px; height: 6px; }";

/// The wrapper's content: 36 items, each text, a padded pill, and every
/// fourth an inline-block, wrapping over a dozen lines.
fn items() -> String {
    let mut s = String::new();
    for i in 0..36 {
        s.push_str("ab <span class=\"p\">cd</span> ");
        if i % 4 == 3 {
            s.push_str("<span class=\"ib\"></span> ");
        }
    }
    s
}

/// A background wrapper at the top, an outlined one below it.
fn page() -> String {
    let items = items();
    format!(
        "<div id=\"bg\" style=\"top:0\"><span id=\"w\" style=\"background:#000\">{items}</span></div>\
         <div style=\"top:260px\"><span style=\"outline:1px solid #000\">{items}</span></div>"
    )
}

fn document() -> RinchDocument {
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
    doc.set_inner_html(b, &page());
    doc.resolve_layout(W as f32, H as f32);
    doc
}

fn paint(doc: &mut RinchDocument) -> Vec<[u8; 4]> {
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

fn dark(p: [u8; 4]) -> bool {
    (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000 < 100
}

type Changes = Vec<(u32, Vec<(u32, u32)>)>;

/// The dark runs of rows `y0..y1`, listed where they change.
fn changes(px: &[[u8; 4]], y0: u32, y1: u32) -> Changes {
    let mut out: Changes = Vec::new();
    for y in y0..y1 {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for x in 0..W {
            if dark(px[(y * W + x) as usize]) {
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

fn expected(table: &[(u32, &[(u32, u32)])]) -> Changes {
    table.iter().map(|&(y, r)| (y, r.to_vec())).collect()
}

#[rustfmt::skip]
const BACKGROUND: &[(u32, &[(u32, u32)])] = &[
    (0, &[(0, 215)]),
    (17, &[]),
    (18, &[(0, 196)]),
    (35, &[]),
    (36, &[(0, 210)]),
    (53, &[]),
    (54, &[(0, 196)]),
    (71, &[]),
    (72, &[(0, 210)]),
    (89, &[]),
    (90, &[(0, 196)]),
    (107, &[]),
    (108, &[(0, 210)]),
    (125, &[]),
    (126, &[(0, 196)]),
    (143, &[]),
    (144, &[(0, 210)]),
    (161, &[]),
    (162, &[(0, 215)]),
    (179, &[]),
    (180, &[(0, 11)]),
    (197, &[]),
];

#[rustfmt::skip]
const OUTLINE: &[(u32, &[(u32, u32)])] = &[
    (255, &[]),
    (259, &[(0, 216)]),
    (260, &[(216, 216)]),
    (277, &[(197, 216)]),
    (278, &[(197, 197)]),
    (295, &[(197, 211)]),
    (296, &[(211, 211)]),
    (313, &[(197, 211)]),
    (314, &[(197, 197)]),
    (331, &[(197, 211)]),
    (332, &[(211, 211)]),
    (349, &[(197, 211)]),
    (350, &[(197, 197)]),
    (367, &[(197, 211)]),
    (368, &[(211, 211)]),
    (385, &[(197, 211)]),
    (386, &[(197, 197)]),
    (403, &[(197, 211)]),
    (404, &[(211, 211)]),
    (421, &[(211, 216)]),
    (422, &[(216, 216)]),
    (439, &[(12, 216)]),
    (440, &[(12, 12)]),
    (457, &[(0, 12)]),
    (458, &[]),
];

/// The background's fragments, one per line, each out to the pills' margins
/// and the inline-blocks it holds on that line.
#[test]
fn a_background_around_many_pills_fills_each_line_out_to_what_it_holds() {
    let mut doc = document();
    let px = paint(&mut doc);
    let got = changes(&px, 0, 255);
    assert_eq!(got, expected(BACKGROUND), "background rows: {got:?}");
}

/// The outline rings the same fragments.
#[test]
fn an_outline_around_many_pills_rings_each_line_out_to_what_it_holds() {
    let mut doc = document();
    let px = paint(&mut doc);
    let got = changes(&px, 255, H);
    assert_eq!(got, expected(OUTLINE), "outline rows: {got:?}");
}

/// A point is over the wrapper (or a pill in it) exactly where its
/// background is drawn: the hit test measures the fragments paint does. The
/// pixels one off a fragment's edge are left out, where snapping decides.
#[test]
fn the_hit_test_finds_the_wrapper_where_its_background_is_drawn() {
    let mut doc = document();
    let px = paint(&mut doc);
    // `#bg` is at the page's origin, with no padding or border: its content
    // origin, which the hit test measures from, is the pixels'.
    let root = rinch_dom::testing::query_selector(&doc.tree, "#bg")[0];
    let node = doc.tree.get(root).expect("root");
    let inline = node.text_layout.as_ref().expect("an IFC root");
    let mut checked = 0;
    for y in 1..254u32 {
        for x in 1..W - 1 {
            let at = |dx: i32, dy: i32| {
                dark(px[((y as i32 + dy) as u32 * W + (x as i32 + dx) as u32) as usize])
            };
            let here = at(0, 0);
            if [(-1, 0), (1, 0), (0, -1), (0, 1)]
                .iter()
                .any(|&(dx, dy)| at(dx, dy) != here)
            {
                continue;
            }
            let hit = rinch_dom::paint::inline_element_at(
                |id| doc.tree.get(id),
                inline,
                x as f32 + 0.5,
                y as f32 + 0.5,
            );
            assert_eq!(hit.is_some(), here, "({x}, {y}): hit {hit:?}, drawn {here}");
            checked += 1;
        }
    }
    assert!(checked > 10_000, "the grid was walked: {checked} points");
}
