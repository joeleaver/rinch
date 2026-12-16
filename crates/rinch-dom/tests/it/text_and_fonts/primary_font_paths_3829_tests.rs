//! #3829: the paths #3790 left on a run's font, or off where the element is
//! drawn.
//!
//! - An inline element that `vertical-align` moved and that holds no text on
//!   its line (only an atomic inline) has its background around its moved
//!   baseline, as one holding text has.
//! - A selection over a text leaf's own layout (a flex container's text) and
//!   over a `<textarea>`'s value covers the content area of its element's
//!   primary font where that stands out of the line box, as the caret there
//!   does, not the run's font beside a fallback glyph.
//! - The outline of an inline element takes in an atomic inline under a
//!   nested `position: relative` span where that span draws it.
//!
//! Every expected value is Chrome 159's (Linux, headless, through
//! Playwright), the bundled faces loaded with `@font-face` under the same
//! family names, each `<div>` absolutely placed at (20, 20), its text
//! transparent; a background's, an outline's and a selection's rows
//! (`::selection` in a solid colour) read off a screenshot. At 20px Inter's
//! content area is 19 + 5, the Rinch Axis Test face's 16 + 4; the axis face
//! has no `y`, so in `AxisFace, InterT` a `y` is Inter's.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");

const W: u32 = 200;
const H: u32 = 120;
/// Where each case's `<div>` stands.
const ORIGIN: i32 = 20;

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
    d.resolve_layout(W as f32, H as f32);
    let root = rinch_dom::testing::query_selector(&d.tree, "#root")[0];
    (d, NodeId(root))
}

/// `d` painted, as RGBA pixels.
fn paint(d: &mut RinchDocument) -> Vec<[u8; 4]> {
    let mut painter = TinySkiaPainter::new(W, H);
    painter.fill_white();
    let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &d.tree,
        &mut painter,
        1.0,
        (W as f32, H as f32),
        &mut d.font_cx,
        &mut cx,
    );
    painter.pixels().as_chunks::<4>().0.to_vec()
}

fn is_red(p: [u8; 4]) -> bool {
    matches!(p, [r, g, b, _] if r > 200 && g < 50 && b < 50)
}

/// The rows `(first, past the last)` from the div's top that `hit` finds in
/// column `x` (from the div's left) of `px`.
fn column_rows(px: &[[u8; 4]], x: i32, hit: impl Fn([u8; 4]) -> bool) -> Option<(i32, i32)> {
    let at = |y: u32| hit(px[(y * W + (x + ORIGIN) as u32) as usize]);
    let first = (0..H).find(|&y| at(y))?;
    let last = (0..H).rev().find(|&y| at(y))?;
    Some((first as i32 - ORIGIN, last as i32 + 1 - ORIGIN))
}

/// A 10x10 inline-block, the only thing a span holds.
const BOX: &str = "<span style=\"display: inline-block; width: 10px; height: 10px\"></span>";

/// A span `vertical-align` moved that holds only an inline-block has its
/// background, its primary font's content area (Inter's 19 + 5, or 12px
/// Inter's 12 + 3), around the baseline it was moved to, beside an `a` on
/// the line: rows from the div's top over the box, at x 11..21.
#[test]
fn a_moved_span_holding_only_a_box_has_its_background_where_it_was_moved() {
    let cases: &[(&str, (i32, i32))] = &[
        // The line grows 10px above for the raised span: the span's
        // baseline is 19 down, the line's 29. On the line's it was 10..34.
        ("10px", (0, 24)),
        ("super", (0, 24)),
        ("50%", (0, 24)),
        // Lowered 5: the line grows below and its baseline stays 19 down.
        ("sub", (5, 29)),
        ("-5px", (5, 29)),
        // Parley places these by the line and the font: read off the box.
        ("middle", (2, 26)),
        ("top", (0, 24)),
        ("text-top", (0, 24)),
        ("bottom", (0, 24)),
        ("baseline", (0, 24)),
    ];
    let mut bad: Vec<String> = cases
        .iter()
        .filter_map(|&(align, want)| {
            let (mut d, _) = scene(
                "font: 20px InterT",
                &format!(
                    "a<span style=\"vertical-align: {align}; background: rgb(255, 0, 0)\">\
                     {BOX}</span>"
                ),
            );
            let got = column_rows(&paint(&mut d), 15, is_red);
            (got != Some(want)).then(|| format!("{align}: {got:?}, Chrome {want:?}"))
        })
        .collect();
    let (mut d, _) = scene(
        "font: 20px InterT",
        &format!(
            "a<span style=\"vertical-align: 10px; font-size: 12px; \
             background: rgb(255, 0, 0)\">{BOX}</span>"
        ),
    );
    let got = column_rows(&paint(&mut d), 15, is_red);
    if got != Some((0, 15)) {
        bad.push(format!("12px, 10px: {got:?}, Chrome Some((0, 15))"));
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The outline of a `top: 10px` span holding `a` and, in a `left: 20px;
/// top: 30px` span, a 10x30 inline-block, rings the box where the inner
/// span draws it, 40px below its place on the line and 20 right: rows
/// 38..72 at x 29 (the ring's left edge, 2px outside the box), and the `a`
/// at 19..47 at x -2. The inner span is `font-size: 0`, so its own font
/// box, which Chrome takes into the ring (#3838,
/// `inline_outline_layered_3838_tests`), is empty and adds nothing. The box
/// was ringed where the line put it, 0..34.
#[test]
fn an_outline_rings_a_box_where_its_nested_relative_span_draws_it() {
    let (mut d, _) = scene(
        "font: 20px InterT",
        "<span style=\"position: relative; top: 10px; outline: 2px solid rgb(255, 0, 0)\">a\
         <span style=\"position: relative; left: 20px; top: 30px; font-size: 0\">\
         <span style=\"display: inline-block; width: 10px; height: 30px\"></span></span></span>",
    );
    let px = paint(&mut d);
    assert_eq!(column_rows(&px, -2, is_red), Some((19, 47)), "the a's ring");
    assert_eq!(
        column_rows(&px, 29, is_red),
        Some((38, 72)),
        "the box's ring"
    );
}

/// The selection over a flex container's own text (a text leaf, laid out
/// on its own) covers its element's primary font's content area where that
/// stands out of a 10px line: the axis face's 16 + 4 around a baseline 11
/// down, though the `y`s are Inter's (the run's font gave -8..16), and
/// Inter's own 19 + 5 around one 12 down.
#[test]
fn a_text_leafs_selection_is_its_elements_primary_font() {
    for (font, text, want) in [
        ("20px/10px AxisFace, InterT", "xyy", (-5.0, 15.0)),
        ("20px/10px InterT", "aaa", (-7.0, 17.0)),
        ("20px AxisFace, InterT", "xyy", (0.0, 24.0)),
    ] {
        let (d, root) = scene(&format!("display: flex; font: {font}"), text);
        let leaf = d.tree.get(root.0).unwrap().children[0];
        assert!(
            d.tree.get(leaf).unwrap().cached_text_parley.is_some(),
            "{font}: the text is a leaf"
        );
        let rects = d.query_selection_rects(leaf, 0, text.len());
        let got = match rects.as_slice() {
            [(_, y, _, h)] => Some((*y, y + h)),
            _ => None,
        };
        assert_eq!(got, Some(want), "{font}: {rects:?}");
    }
}

/// A focused text control holding `value` with all of it selected, painted:
/// the rows the selection's wash covers in column 5.
fn field_selection_rows(tag: &str, font: &str, value: &str) -> Option<(i32, i32)> {
    let style = format!(
        "font: {font}; border: 0; padding: 0; display: block; width: 150px; \
         height: 60px; background: #fff; color: transparent"
    );
    let html = match tag {
        "textarea" => format!("<textarea id=f style=\"{style}\">{value}</textarea>"),
        _ => format!("<input id=f value=\"{value}\" style=\"{style}\">"),
    };
    let (mut d, _) = scene("", &html);
    let f = NodeId(rinch_dom::testing::query_selector(&d.tree, "#f")[0]);
    for (k, v) in [
        ("data-focused", "true".to_string()),
        ("data-cursor-visible", "false".to_string()),
        ("data-selection-start", "0".to_string()),
        ("data-cursor-pos", value.len().to_string()),
    ] {
        d.set_attribute(f, k, &v);
    }
    d.resolve_layout(W as f32, H as f32);
    column_rows(&paint(&mut d), 5, |p| p[..3].iter().any(|&c| c < 240))
}

/// A `<textarea>`'s selection on a 10px line covers its primary font's
/// content area, cut at the textarea's top as Chrome cuts it: the axis
/// face's 16 + 4 around a baseline 11 down beside Inter's `y`s, Inter's
/// 19 + 5 around one 12 down. It was the line box, 0..10. An `<input>` lays
/// its value out at `line-height: normal` (#3779), so its line holds the
/// text: 18..42, centred in its 60px.
#[test]
fn a_text_controls_selection_is_its_primary_fonts_content_area() {
    let cases = [
        ("textarea", "20px/10px AxisFace, InterT", "xyy", (0, 15)),
        ("textarea", "20px/10px InterT", "aaa", (0, 17)),
        ("input", "20px/10px AxisFace, InterT", "xyy", (18, 42)),
        ("input", "20px/10px InterT", "aaa", (18, 42)),
        ("input", "20px/10px Grotesk", "yyy", (17, 43)),
    ];
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|&(tag, font, value, want)| {
            let got = field_selection_rows(tag, font, value);
            (got != Some(want)).then(|| format!("{tag} {font}: {got:?}, Chrome {want:?}"))
        })
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}
