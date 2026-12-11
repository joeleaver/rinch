//! Subpixel (LCD) text, #2286 stage 3, on the software painter, and the
//! decisions the Vello painter makes before the GPU sees anything.
//!
//! Black text on white makes the fringes exact: a pixel is `255 * (1 - c)`
//! in each channel, `c` that channel's coverage, so a grey glyph has equal
//! channels everywhere and a subpixel one does not, and the BGR render is the
//! RGB render with red and blue swapped, pixel for pixel.
//!
//! - over an opaque page, per channel; through a clip (rounded
//!   `overflow: hidden`), still per channel;
//! - inside an opacity group, a mask or a `filter`, grey; over a transparent surface (a transparent window) or
//!   a translucent background, grey per pixel;
//! - under a rotation, grey; under a uniform `scale()`, per channel;
//! - BGR is RGB with red and blue swapped;
//! - the Vello painter asks the atlas for LCD masks where tiny-skia does, and
//!   grey ones inside a layer.
//!
//! Inter, registered under its own name, at declared sizes and line heights.

use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::paint::glyph_atlas::{GlyphAtlas, LcdMode, SharedAtlas};
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::paint::text_rasterization::{
    LcdFilter, ResolvedTextRasterization, SubpixelOrder, SystemTextSettings, TextAntialias,
    TextRasterization, reset_thread_policy, set_thread_policy,
};
use rinch_dom::paint::vello_painter::VelloPainter;

const FACE: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const W: u32 = 320;
const H: u32 = 60;

fn policy(order: Option<SubpixelOrder>) -> ResolvedTextRasterization {
    let r = TextRasterization::default()
        .stem_darkening(rinch_dom::paint::text_rasterization::StemDarkening::Off);
    match order {
        Some(order) => r
            .antialias(TextAntialias::Subpixel)
            .subpixel_order(Some(order))
            .lcd_filter(Some(LcdFilter::Default)),
        None => r.antialias(TextAntialias::Grayscale),
    }
    .resolve(&SystemTextSettings::default())
}

/// `html` in the body, Inter 13px/18px, the body `body_css`.
fn document(body_css: &str, html: &str) -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    let registered = doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    assert_eq!(registered.len(), 1);
    doc.load_css(&format!(
        "html {{ margin: 0; }} body {{ margin: 0; padding: 10px 4.3px; \
         font: 13px/18px ProbeFace; color: #000; {body_css} }}"
    ));
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(W as f32, H as f32);
    doc
}

const TEXT: &str = "Sphinx of black quartz, judge my vow.";

/// RGBA (premultiplied) painted by tiny-skia under `policy`, on a surface
/// starting transparent.
fn software(doc: &mut RinchDocument, policy: ResolvedTextRasterization) -> Vec<[u8; 4]> {
    set_thread_policy(policy);
    let mut painter = TinySkiaPainter::new(W, H);
    painter.set_glyph_atlas(std::rc::Rc::new(std::cell::RefCell::new(
        GlyphAtlas::default(),
    )));
    let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        (W as f32, H as f32),
        &mut doc.font_cx,
        &mut cx,
    );
    reset_thread_policy();
    painter.pixels().as_chunks::<4>().0.to_vec()
}

/// Pixels whose colour channels differ by at least 24: subpixel fringes.
fn fringed(px: &[[u8; 4]]) -> usize {
    px.iter()
        .filter(|p| {
            let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
            hi - lo >= 24
        })
        .count()
}

/// Pixels with any ink: not the page's white (or not transparent).
fn inked(px: &[[u8; 4]], page: [u8; 4]) -> usize {
    px.iter().filter(|&&p| p != page).count()
}

/// Over an opaque white page the text is per channel (red at the parent: the
/// policy was recorded and drawn grey before stage 3), and grey with the
/// grey policy; through a rounded `overflow: hidden` clip it is still per
/// channel.
#[test]
fn software_subpixel_text_over_an_opaque_page() {
    let mut d = document(
        "background: #fff;",
        &format!("<p style='margin:0'>{TEXT}</p>"),
    );
    let lcd = software(&mut d, policy(Some(SubpixelOrder::Rgb)));
    let grey = software(&mut d, policy(None));
    assert!(inked(&grey, [255; 4]) > 400, "the text is painted");
    assert_eq!(fringed(&grey), 0, "grey text has equal channels");
    let n = fringed(&lcd);
    assert!(n > 150, "per-channel pixels: {n}");
    // Every pixel stays opaque.
    assert!(lcd.iter().all(|p| p[3] == 255));

    let mut clipped = document(
        "background: #fff;",
        &format!(
            "<div style='overflow:hidden; border-radius: 6px; height: 30px'>\
             <p style='margin:0'>{TEXT}</p></div>"
        ),
    );
    let c = software(&mut clipped, policy(Some(SubpixelOrder::Rgb)));
    assert!(fringed(&c) > 150, "through a clip: {}", fringed(&c));
}

/// Subpixel text cut by a clip whose mask does not start at the surface's
/// origin (#3314: a clip mask covers only its clip, and the subpixel blit
/// reads it by hand in the mask's own coordinates). Inside the clip, on whole
/// pixels `50..150`, every pixel is the unclipped text's; outside it, the
/// page. A coverage read one pixel off at either edge fails here; the
/// reference painter, which reads its surface-sized masks the same way,
/// cannot tell.
#[test]
fn software_subpixel_text_through_a_clip_off_the_origin() {
    let text = |overflow: &str| {
        format!(
            "<div style='position:absolute; left:50px; top:12px; width:100px;              height:30px; {overflow}'><p style='margin:0; position:relative;              left:-17px; white-space:nowrap'>{TEXT}</p></div>"
        )
    };
    let lcd = policy(Some(SubpixelOrder::Rgb));
    let open = software(&mut document("background: #fff;", &text("")), lcd);
    let clipped = software(
        &mut document("background: #fff;", &text("overflow:hidden")),
        lcd,
    );
    let mut inside_ink = 0;
    for y in 0..H as usize {
        for x in 0..W as usize {
            let (o, c) = (open[y * W as usize + x], clipped[y * W as usize + x]);
            if (50..150).contains(&x) && (12..42).contains(&y) {
                assert_eq!(c, o, "inside the clip at ({x}, {y})");
                inside_ink += usize::from(o != [255; 4]);
            } else {
                assert_eq!(c, [255; 4], "outside the clip at ({x}, {y})");
            }
        }
    }
    // Positive controls: the text reaches both of the clip's side edges, and
    // is per channel there.
    let col =
        |px: &[[u8; 4]], x: usize| (0..H as usize).any(|y| px[y * W as usize + x] != [255; 4]);
    for x in [49, 50, 149, 150] {
        assert!(col(&open, x), "the open text inks column {x}");
    }
    assert!(inside_ink > 200, "{inside_ink}");
    assert!(fringed(&clipped) > 50, "{}", fringed(&clipped));
}

/// BGR is RGB with red and blue swapped, exactly, for black on white.
#[test]
fn software_bgr_swaps_red_and_blue() {
    let mut d = document(
        "background: #fff;",
        &format!("<p style='margin:0'>{TEXT}</p>"),
    );
    let rgb = software(&mut d, policy(Some(SubpixelOrder::Rgb)));
    let bgr = software(&mut d, policy(Some(SubpixelOrder::Bgr)));
    assert_ne!(rgb, bgr);
    for (i, (a, b)) in rgb.iter().zip(&bgr).enumerate() {
        assert_eq!([a[2], a[1], a[0], a[3]], *b, "pixel {i}");
    }
}

/// Inside a layer the text is grey: an opacity group (even 0.99), a mask
/// (a `destination-in` layer), a filter (rinch parses no `mix-blend-mode`;
/// blend modes reach only backgrounds). Beside the layer, in the same document, it is per channel.
#[test]
fn software_layers_draw_grey_text() {
    for wrapper in [
        "opacity: 0.99",
        // The one f32 below 1 within its epsilon: tiny-skia composites it as
        // no layer at all (#560's no-op branch), Vello as a layer; both grey.
        "opacity: 0.99999994",
        "mask-image: linear-gradient(#000, #000)",
        "filter: grayscale(1)",
    ] {
        let mut d = document(
            "background: #fff;",
            &format!("<p style='margin:0; {wrapper}'>{TEXT}</p><p style='margin:0'>{TEXT}</p>"),
        );
        let px = software(&mut d, policy(Some(SubpixelOrder::Rgb)));
        let rows = |y0: u32, y1: u32| -> Vec<[u8; 4]> {
            px[(y0 * W) as usize..(y1 * W) as usize].to_vec()
        };
        // The first paragraph's line box is rows 10..28, the second 28..46.
        let inside = rows(10, 28);
        let beside = rows(28, 46);
        assert!(inked(&inside, [255; 4]) > 400, "{wrapper}: painted");
        assert_eq!(fringed(&inside), 0, "{wrapper}: grey inside the layer");
        assert!(fringed(&beside) > 150, "{wrapper}: per channel beside it");
    }
}

/// Over a surface that is not opaque the text is grey, per pixel: a
/// transparent window (nothing under the text), and a translucent
/// background. Over an opaque box on the same transparent surface it is per
/// channel.
#[test]
fn software_text_over_transparency_is_grey() {
    let mut d = document(
        "",
        &format!(
            "<p style='margin:0'>{TEXT}</p>\
             <p style='margin:0; background: rgba(255,255,255,0.6)'>{TEXT}</p>\
             <p style='margin:0; background: #fff'>{TEXT}</p>"
        ),
    );
    // A light colour on transparency would be invisible in a check of
    // channels: black text on transparent is all zero colour, so look at
    // the pixels' channel spread after compositing over white.
    let px = software(&mut d, policy(Some(SubpixelOrder::Rgb)));
    let over_white: Vec<[u8; 4]> = px
        .iter()
        .map(|p| {
            let a = 255 - p[3] as u16;
            let c = |v: u8| (v as u16 + a).min(255) as u8;
            [c(p[0]), c(p[1]), c(p[2]), 255]
        })
        .collect();
    let rows = |y0: u32, y1: u32| over_white[(y0 * W) as usize..(y1 * W) as usize].to_vec();
    let (bare, translucent, opaque) = (rows(10, 28), rows(28, 46), rows(46, H));
    assert!(inked(&bare, [255; 4]) > 400);
    assert_eq!(fringed(&bare), 0, "over a transparent window: grey");
    assert_eq!(
        fringed(&translucent),
        0,
        "over a translucent background: grey"
    );
    assert!(
        fringed(&opaque) > 100,
        "over an opaque box: {}",
        fringed(&opaque)
    );
}

/// Off the device grid (a rotation) the text is grey; a uniform scale is
/// rasterised at the device size and stays per channel.
#[test]
fn software_transforms() {
    let mut rotated = document(
        "background: #fff;",
        &format!("<p style='margin:0; transform: rotate(4deg)'>{TEXT}</p>"),
    );
    let px = software(&mut rotated, policy(Some(SubpixelOrder::Rgb)));
    assert!(inked(&px, [255; 4]) > 400);
    assert_eq!(fringed(&px), 0, "rotated: grey");
    let mut scaled = document(
        "background: #fff;",
        &format!("<p style='margin:0; transform: scale(1.25); transform-origin: 0 0'>{TEXT}</p>"),
    );
    let px = software(&mut scaled, policy(Some(SubpixelOrder::Rgb)));
    assert!(fringed(&px) > 150, "scaled: {}", fringed(&px));
}

/// The Vello painter's choice, which needs no GPU: the runs it asks the atlas
/// for are LCD ones outside layers and grey ones inside, the same runs the
/// software painter asks for; and `set_subpixel_text(false)` asks for grey.
#[test]
fn vello_asks_for_lcd_masks_where_software_does() {
    let lcd = Some(LcdMode {
        order: SubpixelOrder::Rgb,
        filter: LcdFilter::Default,
    });
    let modes = |html: &str, subpixel: bool| -> Vec<Option<LcdMode>> {
        let mut d = document("background: #fff;", html);
        let atlas: SharedAtlas = std::rc::Rc::new(std::cell::RefCell::new(GlyphAtlas::default()));
        let mut p = VelloPainter::new();
        p.set_glyph_atlas(atlas.clone());
        p.set_subpixel_text(subpixel);
        set_thread_policy(policy(Some(SubpixelOrder::Rgb)));
        let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
        use rinch_dom::paint::painter::Painter;
        p.reset();
        rinch_dom::paint::paint_document(
            &d.tree,
            &mut p,
            1.0,
            (W as f32, H as f32),
            &mut d.font_cx,
            &mut cx,
        );
        reset_thread_policy();
        atlas.borrow().run_lcd_modes()
    };
    assert_eq!(modes(&format!("<p>{TEXT}</p>"), true), vec![lcd]);
    assert_eq!(
        modes(&format!("<p style='opacity: .5'>{TEXT}</p>"), true),
        vec![None]
    );
    assert_eq!(
        modes(
            &format!("<p style='opacity: .5'>{TEXT}</p><p>{TEXT}</p>"),
            true
        ),
        vec![lcd, None],
        "the opacity group paints last, as a stacking context"
    );
    assert_eq!(
        modes(
            &format!(
                "<p style='opacity: .5'>{TEXT}</p>\
                 <p style='position: relative; z-index: 1'>{TEXT}</p>"
            ),
            true
        ),
        vec![None, lcd],
        "the layer's pop gives LCD back to what paints after it"
    );
    assert_eq!(modes(&format!("<p>{TEXT}</p>"), false), vec![None]);
}

/// The quality check against FreeType (#2286 stage 3), not run by default:
/// lays out a pangram in Inter and in each `RINCH_LCD_PROBE_FONTS` file at
/// 11, 13 and 16px, on quarter-pixel origins (so FreeType's `b4` placement in
/// design-2286's `ftref2286.c` is the atlas's), and writes to
/// `RINCH_LCD_PROBE_DIR` the `glyphs.txt` that `ftref2286` renders and
/// `rinch_lcd.ppm`, the atlas's RGB lcddefault masks summed the way
/// `ftref2286` sums FreeType's (`ft_lcd_b4.ppm`).
#[test]
#[ignore = "a probe: writes files for design-2286's FreeType reference"]
fn lcd_quality_probe_2286() {
    use rinch_dom::paint::glyph_atlas::{AtlasStats, RunSpec, place};
    let dir = std::path::PathBuf::from(std::env::var("RINCH_LCD_PROBE_DIR").expect("a dir"));
    let inter = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/fonts/Inter-Regular.ttf"
    );
    let mut fonts = vec![inter.to_string()];
    if let Ok(more) = std::env::var("RINCH_LCD_PROBE_FONTS") {
        fonts.extend(more.split(':').map(str::to_string));
    }
    let (w, h) = (420u32, 30 * 3 * fonts.len() as u32 + 10);
    let mut cov = vec![0f32; (w * h * 3) as usize];
    let mut txt = format!("W {w} H {h}\n");
    let mut atlas = GlyphAtlas::default();
    let mut stats = AtlasStats::default();
    let mut baseline = 20.0;
    for path in &fonts {
        let bytes: &'static [u8] = Box::leak(std::fs::read(path).unwrap().into_boxed_slice());
        let font = peniko::FontData::new(peniko::Blob::new(std::sync::Arc::new(bytes)), 0);
        let face = swash::FontRef::from_index(bytes, 0).unwrap();
        for size in [11.0f32, 13.0, 16.0] {
            txt.push_str(&format!("R {path} {size} 0 0 0\n"));
            let metrics = face.glyph_metrics(&[]).scale(size);
            let mut x = 4.0f64;
            let spec = RunSpec {
                foreground: [0; 3],
                font: &font,
                size,
                hint: true,
                embolden: 0.0,
                synthetic_bold: 0.0,
                skew: 0.0,
                coords: &[],
                lcd: Some(LcdMode {
                    order: SubpixelOrder::Rgb,
                    filter: LcdFilter::Default,
                }),
            };
            for ch in "Sphinx of black quartz, judge my vow. 0123456789".chars() {
                let gid = face.charmap().map(ch);
                let qx = (x * 4.0).round() / 4.0;
                let pl = place(qx, baseline);
                txt.push_str(&format!("G {gid} {qx} {baseline}\n"));
                atlas.lookup(
                    &spec,
                    &[(gid as u32, pl.bucket)],
                    false,
                    &mut stats,
                    |_, m| {
                        let Some(m) = m.mask() else { return };
                        for my in 0..m.height as i32 {
                            for mx in 0..m.width as i32 {
                                let (px, py) = (pl.x + m.left + mx, pl.y - m.top + my);
                                if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                                    continue;
                                }
                                for c in 0..3 {
                                    let v = m.data[((my * m.width as i32 + mx) * 3 + c) as usize];
                                    let d = &mut cov
                                        [((py as u32 * w + px as u32) * 3) as usize + c as usize];
                                    *d = (*d + v as f32 / 255.0).min(1.0);
                                }
                            }
                        }
                    },
                );
                x += metrics.advance_width(gid) as f64;
            }
            baseline += 30.0;
        }
    }
    std::fs::write(dir.join("glyphs.txt"), txt).unwrap();
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    ppm.extend(cov.iter().map(|c| (c * 255.0).round() as u8));
    std::fs::write(dir.join("rinch_lcd.ppm"), ppm).unwrap();
}
