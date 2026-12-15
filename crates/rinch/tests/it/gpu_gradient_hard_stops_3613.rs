//! #3613: a gradient's hard stop is drawn where it is on the GPU painter, as
//! Chrome and the software painter draw it.
//!
//! Vello reads a gradient's colour from a ramp of 512 samples of its colour
//! line, the sample nearest each pixel's place on the line. A hard stop
//! therefore fell halfway between two samples, up to half a sample (1/1022
//! of the line) from where it is, so on a gradient over 511px long whole
//! pixels took the wrong colour. The fork's ramp now marks each hard stop's
//! place within its sample (joeleaver/vello-fork#29).
//!
//! Three boxes, 1024px wide, half a sample a pixel. Each gradient has stops
//! at 0% and 100%, so its ramp spans the whole line: rinch lays a gradient
//! out over its first to last stop, and a gradient that is only a hard stop
//! (`red 30%, blue 30%`) is a line 0.001px long, which no sample splits.
//! - `#a`, `red 0%, red 100%, blue 100%`: the line ends on a hard stop, so
//!   blue only past it. Every pixel is red; the GPU drew the last pixel blue.
//! - `#b`, `red 0%, red 30%, blue 30%, blue 100%`: the hard stop at
//!   x = 307.2. Pixels 0 to 306 are red and 307 on blue; the GPU drew 307 red.
//! - `#c`, `conic-gradient(at 512px 592px, red 0%, red 25%, blue 25%,
//!   blue 100%)`: red from straight up to 90 degrees, so the top-right
//!   quarter, and blue elsewhere. The GPU drew the 373 pixels within 0.18
//!   degrees short of 90, along the bottom of the red quarter, blue. (A
//!   conic gradient's colour at 100% is the one approaching it, so rinch
//!   never ends a sweep on a hard stop.)
//!
//! Chrome 159 draws exactly that (headless, one device pixel a CSS pixel).
//! Needs an adapter, so `#[ignore]`d: run with
//! `cargo test -p rinch --features gpu --test it -- gpu_gradient_hard_stops_3613:: --ignored`.

use crate::support::vello_pixels as pixels;

use peniko::Brush;
use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::paint::vello_painter::VelloPainter;

const W: u32 = 1024;
const H: u32 = 608;

const CSS: &str = "html, body { margin: 0; background: #fff; }
div { position: absolute; left: 0; width: 1024px; }
#a { top: 0; height: 4px; background: linear-gradient(to right, red 0%, red 100%, blue 100%); }
#b { top: 4px; height: 4px; background: linear-gradient(to right, red 0%, red 30%, blue 30%, blue 100%); }
#c { top: 8px; height: 600px; background: conic-gradient(at 512px 592px, red 0%, red 25%, blue 25%, blue 100%); }";

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

fn document() -> RinchDocument {
    let mut doc = RinchDocument::new();
    doc.load_css(CSS);
    let body = doc.body();
    for id in ["a", "b", "c"] {
        let n = doc.create_element("div");
        doc.set_attribute(n, "id", id);
        doc.append_child(body, n);
    }
    doc.resolve_layout(W as f32, H as f32);
    doc
}

fn gpu_pixels(doc: &mut RinchDocument) -> Vec<[u8; 4]> {
    let mut painter = VelloPainter::new();
    let mut layout_cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        (W as f32, H as f32),
        &mut doc.font_cx,
        &mut layout_cx,
    );
    pixels::render(painter.scene(), W, H)
}

fn software_pixels(doc: &mut RinchDocument) -> Vec<[u8; 4]> {
    let mut painter = TinySkiaPainter::new(W, H);
    painter.pixels_mut().fill(255);
    let mut layout_cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        (W as f32, H as f32),
        &mut doc.font_cx,
        &mut layout_cx,
    );
    painter.pixels().as_chunks::<4>().0.to_vec()
}

/// Chrome's colour at pixel (x, y) (see the module docs).
fn chrome(x: u32, y: u32) -> [u8; 3] {
    match y {
        0..4 => RED,
        4..8 if x < 307 => RED,
        4..8 => BLUE,
        _ if x >= 512 && y < 8 + 592 => RED,
        _ => BLUE,
    }
}

/// Every pixel, on each painter, is Chrome's colour exactly: the boxes are
/// flat red and blue on either side of each hard stop.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_hard_stops_match_chrome_and_the_software_painter() {
    let mut doc = document();
    for (painter, px) in [
        ("GPU", gpu_pixels(&mut doc)),
        ("software", software_pixels(&mut doc)),
    ] {
        let bad: Vec<_> = (0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .filter_map(|(x, y)| {
                let got: [u8; 3] = px[(y * W + x) as usize][..3].try_into().unwrap();
                (got != chrome(x, y)).then_some(((x, y), got, chrome(x, y)))
            })
            .collect();
        assert!(
            bad.is_empty(),
            "{painter}: {} pixels differ from Chrome, the first (point, got, Chrome): {:?}",
            bad.len(),
            &bad[..bad.len().min(8)]
        );
    }
}
