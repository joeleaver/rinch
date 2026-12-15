//! #3153: COLR colour glyphs on the GPU painter agree with the software
//! painter, and with Chrome.
//!
//! The Vello fork's COLR painter (`DrawColorGlyphs`) drew every W3C blend
//! mode of a `PaintComposite` (`multiply`, `screen`, ...) as source-over,
//! drew sweep gradients mirrored, and filled a bare `fill` under a clip box
//! over the box's font-unit rectangle untransformed, so away from the origin
//! it missed the glyph. The software painter has followed the spec since
//! #3151, so one emoji could look different on the two renderers.
//! joeleaver/vello-fork#26 fixed all three, and #27 moved its gradients
//! from the pixel's corner to its centre (#3564) and held sweeps, brush
//! transforms, every blend mode and clip boxes to Chrome's pixels (#3592).
//! These tests draw the glyphs of
//! the fixture face, `rinch-dom/assets/fonts/colr-test/RinchColrTest.ttf`
//! (`make_colr_font.py` lists them), with `VelloPainter` rendered by Vello
//! (lavapipe in CI) and with `TinySkiaPainter`. Two checks:
//!
//! - **parity**: the two painters' pixels agree across the inside of each
//!   glyph's box, to one tolerance: solid, `clear`, `dest_out`, the linear,
//!   radial and sweep gradients (`repeat` and `reflect` among them, steep
//!   enough that a half-pixel offset showed as 5-6 levels before #3564), a
//!   palette alpha, the foreground, every blend mode, sweeps through a bare
//!   fill, under a brush transform, from a start angle, repeated and
//!   reflected, and clip boxes: under a fill, inside their clip glyph,
//!   reached through a scaled `PaintColrGlyph` (with a crossing box of the
//!   outer glyph's own) and absent; a sweep whose start and end angles
//!   coincide (#3593); and the Porter-Duff composites `src`, `dest`,
//!   `src_atop`, `dest_atop`, `plus`, `dest_over` and `clear` over a partly
//!   overlapping backdrop (#3600);
//! - **Chrome**: the blend modes, the sweeps, the clip boxes and the
//!   Porter-Duff composites give Chrome 159's pixels for the same glyphs at
//!   the same size. Chrome's values come from a headless screenshot of the
//!   face in an `@font-face`.
//!
//! Before the fork fix, the blend modes came out grey (128, 128, 128) on the
//! GPU, the sweep's top and bottom were swapped, and `clip_fill`, 1200px
//! from the origin, was blank. Both tests failed. Before
//! joeleaver/vello-fork#28, `sweep_flat` was blank on the GPU (white) where
//! Chrome and the software painter draw it red over its top-right quarter
//! and blue elsewhere; both tests failed again.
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
const GLYPHS: [(char, &str); 43] = [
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
    ('\u{E11A}', "sweep_fill"),
    ('\u{E11B}', "sweep_transform"),
    ('\u{E11C}', "sweep_start"),
    ('\u{E11D}', "sweep_repeat"),
    ('\u{E11E}', "sweep_reflect"),
    ('\u{E120}', "overlay"),
    ('\u{E121}', "darken"),
    ('\u{E122}', "lighten"),
    ('\u{E123}', "color_dodge"),
    ('\u{E124}', "color_burn"),
    ('\u{E125}', "hard_light"),
    ('\u{E126}', "soft_light"),
    ('\u{E127}', "difference"),
    ('\u{E128}', "exclusion"),
    ('\u{E129}', "hue"),
    ('\u{E12A}', "saturation"),
    ('\u{E12B}', "color"),
    ('\u{E12C}', "luminosity"),
    ('\u{E130}', "clip_inner"),
    ('\u{E11F}', "clip_nested"),
    ('\u{E12D}', "clip_nested_boxed"),
    ('\u{E12E}', "clip_unboxed"),
    ('\u{E12F}', "sweep_flat"),
    ('\u{E131}', "pd_src"),
    ('\u{E132}', "pd_dest"),
    ('\u{E133}', "pd_src_atop"),
    ('\u{E134}', "pd_dest_atop"),
    ('\u{E135}', "pd_plus"),
    ('\u{E136}', "pd_dest_over"),
    ('\u{E137}', "pd_clear"),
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
        for dy in STEPS {
            for dx in STEPS {
                let (g, c) = (at(&gpu, i, dx, dy), at(&cpu, i, dx, dy));
                if off(g, c) > TOL {
                    failures.push(format!(
                        "{name} ({dx}, {dy}): GPU {g:?}, software {c:?}, over {TOL}"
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

const RED: [u8; 3] = [255, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const BLUE: [u8; 3] = [0, 0, 255];

/// Chrome 159's pixels: `(glyph, dx, dy, rgb)`, offsets from the box centre.
/// The blends composite a steel square over a rose one (`multiply` and
/// `screen` grey over red). A red-to-blue sweep from 0 to 360 degrees is a
/// quarter of the way to blue at the top of the box, three quarters at the
/// bottom, and half way on the left; the other sweeps turn, start, repeat
/// and reflect it; `sweep_flat`, whose angles coincide, is red over the
/// box's top-right quarter and blue elsewhere. `clip_fill` is red, the
/// source of its `src_over` composite, and the clip glyphs are red inside
/// their clip boxes only. The Porter-Duff glyphs composite a blue source at
/// alpha 0.6 (right, x offsets -10..40) onto a red backdrop at alpha 0.8
/// (left, -40..10): the backdrop alone at -25, both at 0, the source alone
/// at 25.
const CHROME: [(&str, i32, i32, [u8; 3]); 91] = [
    ("multiply", 0, -35, [128, 0, 0]),
    ("multiply", 0, 35, [128, 0, 0]),
    ("multiply", -35, 10, [128, 0, 0]),
    ("screen", 0, -35, [255, 128, 128]),
    ("screen", 0, 35, [255, 128, 128]),
    ("screen", -35, 10, [255, 128, 128]),
    ("sweep", 0, -35, [192, 0, 63]),
    ("sweep", 0, 35, [63, 0, 192]),
    ("sweep", -35, 0, [127, 0, 128]),
    ("sweep_fill", 0, -35, [192, 0, 63]),
    ("sweep_fill", -20, -20, [159, 0, 96]),
    ("sweep_fill", 20, 20, [32, 0, 223]),
    ("sweep_transform", -20, -20, [236, 0, 19]),
    ("sweep_transform", -35, 0, [190, 0, 65]),
    ("sweep_transform", 20, -20, [20, 0, 235]),
    ("sweep_start", 0, 35, [0, 0, 255]),
    ("sweep_start", -35, 0, [126, 0, 129]),
    ("sweep_start", -20, -20, [191, 0, 64]),
    ("sweep_repeat", 20, -20, [132, 0, 123]),
    ("sweep_repeat", -20, 20, [123, 0, 132]),
    ("sweep_repeat", -20, -20, [127, 0, 128]),
    ("sweep_reflect", 0, 35, [2, 0, 253]),
    ("sweep_reflect", -35, 0, [253, 0, 2]),
    ("sweep_reflect", 20, 20, [128, 0, 127]),
    ("overlay", 0, 0, [92, 102, 163]),
    ("darken", 0, 0, [51, 102, 102]),
    ("lighten", 0, 0, [153, 128, 204]),
    ("color_dodge", 0, 0, [191, 205, 255]),
    ("color_burn", 0, 0, [0, 0, 64]),
    ("hard_light", 0, 0, [61, 103, 194]),
    ("soft_light", 0, 0, [116, 102, 138]),
    ("difference", 0, 0, [102, 26, 102]),
    ("exclusion", 0, 0, [142, 128, 142]),
    ("hue", 0, 0, [97, 122, 148]),
    ("saturation", 0, 0, [224, 71, 71]),
    ("color", 0, 0, [55, 132, 208]),
    ("luminosity", 0, 0, [149, 98, 98]),
    ("luminosity", -30, -30, [149, 98, 98]),
    ("luminosity", 30, 30, [149, 98, 98]),
    ("clip_fill", 0, -35, RED),
    ("clip_fill", 35, 35, RED),
    ("clip_fill", -35, 10, RED),
    ("clip_inner", 5, 5, RED),
    ("clip_inner", -18, -8, RED),
    ("clip_inner", 28, 18, RED),
    ("clip_inner", -25, 5, WHITE),
    ("clip_inner", 5, -15, WHITE),
    ("clip_inner", 35, 5, WHITE),
    ("clip_nested", 2, 2, RED),
    ("clip_nested", -5, -3, RED),
    ("clip_nested", 12, 8, RED),
    ("clip_nested", -15, 2, WHITE),
    ("clip_nested", 2, -10, WHITE),
    ("clip_nested", 18, 2, WHITE),
    ("clip_nested_boxed", -5, 2, RED),
    ("clip_nested_boxed", 5, 2, WHITE),
    ("clip_nested_boxed", -15, 2, WHITE),
    ("clip_nested_boxed", 2, -10, WHITE),
    ("clip_unboxed", 0, 0, RED),
    ("clip_unboxed", -35, -35, RED),
    ("clip_unboxed", 35, 35, RED),
    ("clip_unboxed", -45, 0, WHITE),
    ("sweep_flat", 20, -20, RED),
    ("sweep_flat", 5, -5, RED),
    ("sweep_flat", 30, -10, RED),
    ("sweep_flat", 10, -30, RED),
    ("sweep_flat", -20, -20, BLUE),
    ("sweep_flat", 20, 20, BLUE),
    ("sweep_flat", -20, 20, BLUE),
    ("sweep_flat", -35, 0, BLUE),
    ("pd_src", -25, 0, WHITE),
    ("pd_src", 0, 0, [102, 102, 255]),
    ("pd_src", 25, 0, [102, 102, 255]),
    ("pd_dest", -25, 0, [255, 51, 51]),
    ("pd_dest", 0, 0, [255, 51, 51]),
    ("pd_dest", 25, 0, WHITE),
    ("pd_src_atop", -25, 0, [255, 51, 51]),
    ("pd_src_atop", 0, 0, [133, 51, 173]),
    ("pd_src_atop", 25, 0, WHITE),
    ("pd_dest_atop", -25, 0, WHITE),
    ("pd_dest_atop", 0, 0, [224, 102, 133]),
    ("pd_dest_atop", 25, 0, [102, 102, 255]),
    ("pd_plus", -25, 0, [255, 51, 51]),
    ("pd_plus", 0, 0, [204, 0, 153]),
    ("pd_plus", 25, 0, [102, 102, 255]),
    ("pd_dest_over", -25, 0, [255, 51, 51]),
    ("pd_dest_over", 0, 0, [224, 20, 51]),
    ("pd_dest_over", 25, 0, [102, 102, 255]),
    ("pd_clear", -25, 0, WHITE),
    ("pd_clear", 0, 0, WHITE),
    ("pd_clear", 25, 0, WHITE),
];

/// The GPU draws [`CHROME`]'s glyphs as Chrome does. Before
/// joeleaver/vello-fork#26 the blend modes came out grey, the sweep's top
/// and bottom were swapped, and `clip_fill`, far from the origin, was blank.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_colr_blends_sweeps_and_clips_match_chrome() {
    let index = |name: &str| GLYPHS.iter().position(|(_, n)| *n == name).unwrap();
    let px = gpu_pixels(&mut document());
    let failures: Vec<String> = CHROME
        .iter()
        .filter_map(|&(name, dx, dy, want)| {
            let got = at(&px, index(name), dx, dy);
            (off(got, want) > 2)
                .then(|| format!("{name} ({dx}, {dy}): the GPU draws {got:?}, Chrome {want:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
