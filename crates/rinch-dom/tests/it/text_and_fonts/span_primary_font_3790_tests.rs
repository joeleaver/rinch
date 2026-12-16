//! #3790: an inline element's background, and the selection over its text,
//! are measured from the element's **primary** font, not from the font a
//! glyph run was drawn in nor from the line.
//!
//! - A background is the primary font's content area, its ascent and
//!   descent each rounded, around the element's baseline, beside a glyph a
//!   fallback face drew, under `vertical-align`, in a line an atomic inline
//!   or a larger font makes taller.
//! - A selection covers its line box, and where the text's content area
//!   stands out of that box (a `line-height` smaller than the font), that
//!   area: the primary font's of the element the text is in.
//!
//! Every expected value is Chrome 159's (Linux, headless, through
//! Playwright), the bundled faces loaded with `@font-face` under the same
//! family names, each `<div>` absolutely placed at (20, 20), its text
//! transparent; a background's rows and a selection's (`::selection` in a
//! solid colour, the range the span's contents) read off a screenshot. The
//! Rinch Axis Test face has no `y`, so in `"AxisFace", InterT` a `y` is
//! Inter's. At 20px Inter's content area is 19 + 5 (a 24px line), the axis
//! face's 16 + 4, Space Grotesk's 20 + 6.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");

const W: u32 = 200;
const H: u32 = 120;
/// Where each case's `<div>` stands.
const TOP: f32 = 20.0;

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

/// The rows painted red, as `(first, past the last)` from the div's top.
fn red_rows(d: &mut RinchDocument) -> Option<(f32, f32)> {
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
    let px = painter.pixels().as_chunks::<4>().0.to_vec();
    let red = |y: u32| {
        (0..W).any(
            |x| matches!(px[(y * W + x) as usize], [r, g, b, _] if r > 200 && g < 50 && b < 50),
        )
    };
    let first = (0..H).find(|&y| red(y))?;
    let last = (0..H).rev().find(|&y| red(y))?;
    Some((first as f32 - TOP, last as f32 + 1.0 - TOP))
}

const BG: &str = "background: rgb(255, 0, 0)";

/// A span's background is its primary font's content area around its
/// baseline (module docs for Chrome's setup).
#[test]
fn a_span_background_is_its_primary_fonts_content_area() {
    let cases: &[(&str, &str, &str, (f32, f32))] = &[
        // The axis face's 16 + 4 around Inter's line baseline (19), though
        // the `y` is Inter's: 3..23. The run's font gave 0..24.
        (
            "fallback y",
            "font: 20px InterT",
            "<span style=\"font-family: AxisFace, InterT; BG\">y</span>",
            (3.0, 23.0),
        ),
        (
            "axis x",
            "font: 20px InterT",
            "<span style=\"font-family: AxisFace, InterT; BG\">x</span>",
            (3.0, 23.0),
        ),
        // Raised by 10px: the line grows to 34 and the span's baseline is
        // 19 from its top.
        (
            "fallback y raised",
            "font: 20px InterT",
            "<span style=\"font-family: AxisFace, InterT; vertical-align: 10px; BG\">y</span>",
            (3.0, 23.0),
        ),
        // A 40px line: the baseline is 27 down.
        (
            "fallback y at 40px",
            "font: 20px/40px InterT",
            "<span style=\"font-family: AxisFace, InterT; BG\">y</span>",
            (11.0, 31.0),
        ),
        // A 12px Inter span (11 + 3, rounded) in a 20px line: 7..22, not
        // the line's 0..24.
        (
            "small span",
            "font: 20px InterT",
            "a<span style=\"font-size: 12px; BG\">y</span>",
            (7.0, 22.0),
        ),
        // An Inter span in an axis-face line (20 tall, Inter's 24 over it):
        // Inter's own 0..24.
        (
            "Inter in an axis line",
            "font: 20px AxisFace",
            "x<span style=\"font-family: InterT; BG\">y</span>",
            (0.0, 24.0),
        ),
        // A Space Grotesk span in an Inter line: its own 26.
        (
            "Grotesk in an Inter line",
            "font: 20px InterT",
            "a<span style=\"font-family: Grotesk; BG\">y</span>",
            (0.0, 26.0),
        ),
        // A 40px inline-block in the span grows the line to 45 (its baseline
        // at 40); the span keeps its font's 19 + 5: 21..45, not 0..45.
        (
            "holding a tall inline-block",
            "font: 20px InterT",
            "<span style=\"BG\">a<span style=\"display: inline-block; width: 5px; \
             height: 40px\"></span></span>",
            (21.0, 45.0),
        ),
    ];
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|&(name, div, body, want)| {
            let (mut d, _) = scene(div, &body.replace("BG", BG));
            let got = red_rows(&mut d);
            (got != Some(want)).then(|| format!("{name}: {got:?}, Chrome {want:?}"))
        })
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// A selection over a line whose `line-height` is smaller than its text
/// covers the text's content area: its element's primary font's, around
/// the line's baseline, beside a glyph a fallback face drew. At a normal
/// line it is the line box (the last two cases).
#[test]
fn a_selection_beside_a_fallback_glyph_is_its_primary_fonts_content_area() {
    // `(name, the div's style, its HTML, bytes selected, Chrome's rows)`.
    type Case = (&'static str, &'static str, &'static str, usize, (f32, f32));
    let cases: &[Case] = &[
        // Inter's own `y`: 19 + 5 around the baseline, 12 down.
        (
            "Inter",
            "font: 20px/10px InterT",
            "<span>y</span>",
            1,
            (-7.0, 17.0),
        ),
        // The `y` is Inter's, in an axis-face span: the axis face's 16 + 4.
        // The line is 11 tall, its baseline 12 down. The run's font gave
        // -7..17.
        (
            "fallback y in a span",
            "font: 20px/10px InterT",
            "<span style=\"font-family: AxisFace, InterT\">y</span>",
            1,
            (-4.0, 16.0),
        ),
        // The div's own font is the axis face: its baseline is 11 down.
        (
            "fallback y in the div",
            "font: 20px/10px AxisFace, InterT",
            "<span>y</span>",
            1,
            (-5.0, 15.0),
        ),
        (
            "x and a fallback y in the div",
            "font: 20px/10px AxisFace, InterT",
            "<span>xy</span>",
            2,
            (-5.0, 15.0),
        ),
        (
            "Grotesk",
            "font: 20px/10px InterT",
            "<span style=\"font-family: Grotesk\">y</span>",
            1,
            (-8.0, 18.0),
        ),
        // At `normal` the line box, 24 tall, holds the content area.
        (
            "fallback y at normal",
            "font: 20px InterT",
            "<span style=\"font-family: AxisFace, InterT\">y</span>",
            1,
            (0.0, 24.0),
        ),
        (
            "fallback y at 40px",
            "font: 20px/40px InterT",
            "<span style=\"font-family: AxisFace, InterT\">y</span>",
            1,
            (0.0, 41.0),
        ),
    ];
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|&(name, div, body, len, want)| {
            let (d, root) = scene(div, body);
            let rects = d.query_selection_rects(root.0, 0, len);
            let got = match rects.as_slice() {
                [(_, y, _, h)] => Some((*y, y + h)),
                _ => None,
            };
            (got != Some(want)).then(|| format!("{name}: {rects:?}, Chrome {want:?}"))
        })
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}
