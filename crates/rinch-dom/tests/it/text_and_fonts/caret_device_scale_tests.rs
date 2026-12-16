//! A text control's caret painted at device scale 2 and 1.5 (#3784): the
//! caret paint draws, not the 1x rect every other caret test reads.
//!
//! Chrome 159 draws an `<input>`'s caret as its 1x rect scaled: the primary
//! font's ascent above the baseline and its descent below, each rounded to
//! a whole CSS px, then multiplied by the device scale (antialiased where
//! that is a fraction). Measured through Playwright with `deviceScaleFactor`
//! 2 and 1.5, the bundled faces loaded with `@font-face`, a focused
//! `<input>` of `display: block; padding: 0; border: 0` 10px below the
//! page's top, its caret after the `x` of `xy`, screenshotted with
//! `caret: "initial"` and again blurred; the caret is the rows that differ.
//! Rounding at the device scale instead put the caret's top a device px
//! high (20px axis face, `line-height: 40px`, scale 2: 19, where Chrome's is
//! 20) and a 15px Inter caret two device px short (29 + 7 = 36 where
//! Chrome's is 19 × 2 = 38).

use super::caret_primary_font_tests::field;
use rinch_core::dom::DomContent;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

pub(super) const VIEW: (f64, f64) = (200.0, 160.0);

/// The field's top on the page, CSS px.
pub(super) const TOP: f64 = 10.0;

/// The page `field` builds with `style`, its caret shown or not and with the
/// composition `preedit` (empty for none), painted at `scale`: each pixel's
/// luminance over white, and the row width.
fn paint(style: &str, scale: f64, caret: bool, preedit: &str) -> (Vec<u8>, usize) {
    let (mut d, input) = field(
        None,
        &format!("{style}; margin: {TOP}px 0 0 0; color: black; background: white; width: 100px"),
    );
    d.set_attribute(
        input,
        "data-cursor-visible",
        if caret { "true" } else { "false" },
    );
    if !preedit.is_empty() {
        d.set_attribute(input, "data-preedit", preedit);
    }
    paint_doc(&mut d, scale)
}

/// `d` laid out in [`VIEW`] and painted at `scale`: each pixel's luminance
/// over white, and the row width.
pub(super) fn paint_doc(d: &mut rinch_dom::RinchDocument, scale: f64) -> (Vec<u8>, usize) {
    d.resolve_layout(VIEW.0 as f32, VIEW.1 as f32);
    let (w, h) = ((VIEW.0 * scale) as u32, (VIEW.1 * scale) as u32);
    let mut painter = TinySkiaPainter::new(w, h);
    let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &d.tree,
        &mut painter,
        scale,
        (VIEW.0 as f32, VIEW.1 as f32),
        &mut d.font_cx,
        &mut cx,
    );
    // Premultiplied: over white, a channel reads `c + 255 - alpha`.
    let lum = painter
        .pixels()
        .chunks(4)
        .map(|p| (p[0] as u16 + 255 - p[3] as u16).min(255) as u8)
        .collect();
    (lum, w as usize)
}

/// The caret's top and bottom in device px below the field's top: the rows
/// the shown caret darkens, each edge row counted by how much of it the
/// caret covers.
fn caret_rows(style: &str, scale: f64) -> (f64, f64) {
    let (on, w) = paint(style, scale, true, "");
    let (off, _) = paint(style, scale, false, "");
    let cover: Vec<(usize, f64)> = on
        .chunks(w)
        .zip(off.chunks(w))
        .enumerate()
        .filter_map(|(row, (a, b))| {
            let c = a.iter().zip(b).map(|(a, b)| b.abs_diff(*a)).max()?;
            (c > 0).then_some((row, c as f64 / 255.0))
        })
        .collect();
    let (first, top_cover) = *cover.first().expect("a caret is painted");
    let (last, bottom_cover) = *cover.last().expect("a caret is painted");
    let field_top = TOP * scale;
    (
        first as f64 + 1.0 - top_cover - field_top,
        last as f64 + bottom_cover - field_top,
    )
}

/// The rows in device px below the field's top where columns `x0..x1` (CSS
/// px) are dark, in the painting of `preedit` with the caret hidden: the
/// ink there.
fn dark_rows(style: &str, scale: f64, preedit: &str, (x0, x1): (f64, f64)) -> Vec<i64> {
    let (lum, w) = paint(style, scale, false, preedit);
    let field_top = (TOP * scale) as i64;
    lum.chunks(w)
        .enumerate()
        .filter(|(_, row)| {
            row[(x0 * scale) as usize..(x1 * scale) as usize]
                .iter()
                .any(|&l| l < 128)
        })
        .map(|(row, _)| row as i64 - field_top)
        .collect()
}

const AXIS_40: &str = "font-family: AxisFace, InterT; font-size: 20px; line-height: 40px";
const INTER_15: &str = "font-family: InterT; font-size: 15px";

/// At scale 2 the caret is Chrome's 1x rect doubled, beside a fallback glyph
/// (the `y`, Inter's, has a taller ascent than the axis face's 16px) as on a
/// line of one face: the axis face's `x` box stands on the baseline at
/// device row 52 and the caret from 20 to 60 (Chrome: 20..60, the `x` 32..52;
/// 26 − 16 and 26 + 4 at 1x), and a 15px Inter caret is 0..38 (19 × 2).
#[test]
fn a_fields_caret_at_scale_2_is_its_1x_rect_doubled() {
    let x = dark_rows(AXIS_40, 2.0, "", (1.0, 9.0));
    assert_eq!((x.first(), x.last()), (Some(&32), Some(&51)), "the x's box");
    assert_eq!(caret_rows(AXIS_40, 2.0), (20.0, 60.0), "{AXIS_40}");
    assert_eq!(caret_rows(INTER_15, 2.0), (0.0, 38.0), "{INTER_15}");
}

/// At scale 2 a field's line stands where its 1x line does, doubled (#3789),
/// even where the line is taller than the field: 20px `"Rinch Axis Test",
/// Inter` at `normal` holds a 24px line (Inter's `y`) in a 20px field.
/// Chrome puts the baseline on device row 34 (17 × 2) and the caret's top
/// on 2; centring the device-scale line put the baseline on 35 and the
/// caret's top half a device px lower. And a 15px Space Grotesk caret is
/// 0..38 (Chrome's), where it started half a device px above the field.
#[test]
fn a_fields_line_at_scale_2_is_its_1x_line_doubled() {
    const AXIS: &str = "font-family: AxisFace, InterT; font-size: 20px";
    let x = dark_rows(AXIS, 2.0, "", (1.0, 7.0));
    assert_eq!(x.last(), Some(&33), "the x's box ends on the baseline");
    assert_eq!(caret_rows(AXIS, 2.0).0, 2.0, "{AXIS}");
    const GROTESK: &str = "font-family: Grotesk; font-size: 15px";
    assert_eq!(caret_rows(GROTESK, 2.0), (0.0, 38.0), "{GROTESK}");
}

/// At scale 1.5 the caret is the 1x rect times 1.5: 15..45 beside the axis
/// face's `x` (on device row 39, as in Chrome), and a 15px Inter caret 28.5
/// device px tall, its last row half covered (Chrome: 0..28.5). Its top and
/// bottom move with the baseline together.
#[test]
fn a_fields_caret_at_scale_1_5_is_its_1x_rect_scaled() {
    let x = dark_rows(AXIS_40, 1.5, "", (1.0, 9.0));
    assert_eq!((x.first(), x.last()), (Some(&24), Some(&38)), "the x's box");
    assert_eq!(caret_rows(AXIS_40, 1.5), (15.0, 45.0), "{AXIS_40}");
    let (top, bottom) = caret_rows(INTER_15, 1.5);
    assert!(
        (bottom - top - 28.5).abs() < 0.02,
        "{INTER_15}: {top}..{bottom}"
    );
}

/// A composition's underline is the caret's last device px, scale px tall:
/// rows 36 and 37 under a 15px Inter preedit at scale 2, whose caret ends at
/// 38. Columns 9..20 hold only the preedit `xx` (the value's `x` ends at
/// 7.6 and its `y` starts at 22.8) and its underline, and an `x` has no ink
/// below the baseline (row 30).
#[test]
fn a_compositions_underline_at_scale_2_is_the_carets_last_px() {
    let ink = dark_rows(INTER_15, 2.0, "xx", (9.0, 20.0));
    let below: Vec<i64> = ink.into_iter().filter(|&row| row >= 30).collect();
    assert_eq!(below, vec![36, 37], "{INTER_15}");
}
