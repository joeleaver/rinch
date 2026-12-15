//! #3153: COLR colour glyphs on the GPU painter agree with the software
//! painter, and with Chrome.
//!
//! The Vello fork's COLR painter (`DrawColorGlyphs`) drew every W3C blend
//! mode of a `PaintComposite` (`multiply`, `screen`, ...) as source-over,
//! drew sweep gradients mirrored, and filled a bare `fill` under a clip box
//! over the box's font-unit rectangle untransformed, so away from the origin
//! it missed the glyph. The software painter has followed the spec since
//! #3151, so one emoji could look different on the two renderers.
//! joeleaver/vello-fork#26 fixed all three. These tests draw the glyphs of
//! the fixture face, `rinch-dom/assets/fonts/colr-test/RinchColrTest.ttf`
//! (`make_colr_font.py` lists them), with `VelloPainter` rendered by Vello
//! (lavapipe in CI) and with `TinySkiaPainter`. Two checks:
//!
//! - **parity**: the two painters' pixels agree across the inside of each
//!   glyph's box: solid, `clear`, `dest_out`, the linear and sweep
//!   gradients, a palette alpha, the foreground, `multiply`, `screen` and
//!   `clip_fill`.
//!   The radial gradient and `repeat` / `reflect` are held to a looser
//!   tolerance. Vello works out a gradient's colour at the pixel's corner,
//!   not its centre (#3564). That is half a pixel off, which on their steep
//!   colour lines is 5-6 levels. Chrome agrees with the software painter
//!   there;
//! - **Chrome**: `multiply`, `screen`, the sweep and `clip_fill` give Chrome 159's
//!   pixels for the same glyphs at the same size. Chrome's values come from a
//!   headless screenshot of the face in an `@font-face`.
//!
//! Before the fork fix, the blend modes came out grey (128, 128, 128) on the
//! GPU, the sweep's top and bottom were swapped, and `clip_fill`, 1200px
//! from the origin, was blank. Both tests failed.
//!
//! Needs an adapter, so `#[ignore]`d: run with
//! `cargo test -p rinch --features gpu --test it -- gpu_colr_glyphs_3153:: --ignored --test-threads=1`.

use crate::support::vello_pixels as pixels;

use peniko::Brush;
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::paint::vello_painter::VelloPainter;

const FACE: &[u8] = include_bytes!("../../../rinch-dom/assets/fonts/colr-test/RinchColrTest.ttf");

/// The glyphs drawn, in order along one line. Each advance is 1000 units,
/// 100px at the 100px size, so glyph `i`'s box (100, 0)-(900, 800) covers
/// x `100 i + 10 .. 100 i + 90`.
const GLYPHS: [(char, &str); 13] = [
    ('\u{E100}', "solid"),
    ('\u{E101}', "clear"),
    ('\u{E102}', "destout"),
    ('\u{E105}', "linear"),
    ('\u{E106}', "radial"),
    ('\u{E107}', "sweep"),
    ('\u{E109}', "palette"),
    ('\u{E10A}', "foreground"),
    ('\u{E10B}', "repeat"),
    ('\u{E10C}', "reflect"),
    ('\u{E10D}', "multiply"),
    ('\u{E10E}', "screen"),
    ('\u{E119}', "clip_fill"),
];

const W: u32 = 100 * GLYPHS.len() as u32;
const H: u32 = 100;

/// The baseline. `line-height: 100px` at the face's 800 / -200 ascent and
/// descent leaves no half-leading, so the baseline is 80px down. Each box
/// covers y 0..80, and its centre (the sweep's and the radial's) is at y 40.
const CENTRE_Y: i32 = 40;

/// Levels a channel may differ between the painters. Vello reads a
/// gradient's colour from a 512-texel ramp, rounded to the nearest texel.
/// tiny-skia's shader works it out per pixel.
const TOL: u8 = 3;

fn document() -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    let registered = doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeColr3153"),
            ..Default::default()
        }),
    );
    assert_eq!(registered.len(), 1, "one file, one family");
    doc.load_css("html, body { margin: 0; background: #fff; }");
    let body = doc.body();
    let text: String = GLYPHS.iter().map(|(ch, _)| *ch).collect();
    doc.set_inner_html(
        body,
        &format!(
            "<div style=\"font: 100px/100px ProbeColr3153; color: #000; \
             white-space: nowrap\">{text}</div>"
        ),
    );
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
    // The window background the GPU render's base colour gives.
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

/// The pixel at offset (`dx`, `dy`) from glyph `i`'s box centre.
fn at(px: &[[u8; 4]], i: usize, dx: i32, dy: i32) -> [u8; 3] {
    let x = (100 * i as i32 + 50 + dx) as usize;
    let y = (CENTRE_Y + dy) as usize;
    let p = px[y * W as usize + x];
    [p[0], p[1], p[2]]
}

fn off(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap()
}

/// Offsets from the centre, 30px each way. They stay clear of the box's
/// edges, which are 40px away, and of the sweep's seam on the centre's row.
const STEPS: [i32; 6] = [-30, -20, -10, 10, 20, 30];

/// Glyphs whose gradients are too steep for [`TOL`] while Vello samples
/// gradients at pixel corners, half a pixel from tiny-skia's and Chrome's
/// centres (#3564): they differ by up to 6 levels. They are held to
/// [`STEEP_TOL`] instead, which still catches a gradient drawn wrong.
const HALF_PIXEL_OFF: [&str; 3] = ["radial", "repeat", "reflect"];

/// The tolerance for [`HALF_PIXEL_OFF`]'s glyphs. Tighten it to [`TOL`]
/// when #3564 is fixed.
const STEEP_TOL: u8 = 10;

/// The GPU's colour glyphs are the software painter's, paint for paint.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_colr_glyphs_match_the_software_painter() {
    let mut doc = document();
    let gpu = gpu_pixels(&mut doc);
    let cpu = software_pixels(&mut doc);
    // The layout put each glyph where the module docs say: the solid box is
    // red to its corners on both painters, and white just outside them.
    for px in [&gpu, &cpu] {
        assert_eq!(at(px, 0, -38, -38), [255, 0, 0], "solid box, top left");
        assert_eq!(at(px, 0, 38, 38), [255, 0, 0], "solid box, bottom right");
        assert_eq!(at(px, 0, -43, 0), [255, 255, 255], "left of the box");
        assert_eq!(at(px, 0, 0, 43), [255, 255, 255], "below the baseline");
    }
    let mut failures = Vec::new();
    for (i, (_, name)) in GLYPHS.iter().enumerate() {
        let tol = if HALF_PIXEL_OFF.contains(name) {
            STEEP_TOL
        } else {
            TOL
        };
        for dy in STEPS {
            for dx in STEPS {
                let (g, c) = (at(&gpu, i, dx, dy), at(&cpu, i, dx, dy));
                if off(g, c) > tol {
                    failures.push(format!(
                        "{name} ({dx}, {dy}): GPU {g:?}, software {c:?}, over {tol}"
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} samples differ by more than their tolerance:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The blend modes blend, the sweep turns counter-clockwise (in the font's
/// y-up space), and a fill under a clip box covers the glyph far from the
/// origin, as Chrome draws them. A grey source multiplied over
/// red is dark red, and screened it is pink. A red-to-blue sweep from 0 to
/// 360 degrees is a quarter of the way to blue at the top of the box,
/// three quarters at the bottom, and half way on the left. `clip_fill` is
/// red, the source of its `src_over` composite.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_colr_blends_and_sweep_match_chrome() {
    let index = |name: &str| GLYPHS.iter().position(|(_, n)| *n == name).unwrap();
    let px = gpu_pixels(&mut document());
    let chrome: [(&str, i32, i32, [u8; 3]); 12] = [
        ("multiply", 0, -35, [128, 0, 0]),
        ("multiply", 0, 35, [128, 0, 0]),
        ("multiply", -35, 10, [128, 0, 0]),
        ("screen", 0, -35, [255, 128, 128]),
        ("screen", 0, 35, [255, 128, 128]),
        ("screen", -35, 10, [255, 128, 128]),
        ("sweep", 0, -35, [192, 0, 63]),
        ("sweep", 0, 35, [63, 0, 192]),
        ("sweep", -35, 0, [127, 0, 128]),
        ("clip_fill", 0, -35, [255, 0, 0]),
        ("clip_fill", 35, 35, [255, 0, 0]),
        ("clip_fill", -35, 10, [255, 0, 0]),
    ];
    for (name, dx, dy, want) in chrome {
        let got = at(&px, index(name), dx, dy);
        assert!(
            off(got, want) <= 2,
            "{name} ({dx}, {dy}): the GPU draws {got:?}, Chrome {want:?}"
        );
    }
}
