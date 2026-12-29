//! #3842: the text control and selection edges left by #3840's review.
//!
//! - A text control cuts what its lines can draw at its padding box whether
//!   or not a caret or a selection is up: the clip is read from the text.
//! - Under positive leading a line's highlight ends at its own line box's
//!   bottom, a piece holding text and a lone `<img>`'s alike, where the next
//!   line's text stands out above that line's box.
//! - A text control's selection rect is placed on the line it came from,
//!   not on the line its midpoint stands in.
//! - #3854: a text control's caret is drawn on the line its byte names.
//!
//! Every expected value is Chrome 159's (Linux, headless, through
//! Playwright), Inter loaded with `@font-face` as `InterT`, each element
//! absolutely placed at (20, 20), rows read off a screenshot (device rows at 1.25x and 2x, through a
//! context's `deviceScaleFactor`).

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

const W: u32 = 200;
const H: u32 = 140;
/// Where each case's `<div>` stands.
const ORIGIN: i32 = 20;

/// A document holding `<div style="{div}">{body}</div>` at (20, 20), laid
/// out, and the div.
fn scene(div: &str, body: &str) -> (RinchDocument, NodeId) {
    let mut d = RinchDocument::new();
    for (bytes, family) in [(AXIS, "AxisFace"), (INTER, "InterT")] {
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

/// The rows `(first, past the last)` from the div's top where any column
/// of `px` holds a pixel `hit` finds.
fn rows(px: &[[u8; 4]], hit: impl Fn([u8; 4]) -> bool) -> Option<(i32, i32)> {
    let row_hit = |y: u32| (0..W).any(|x| hit(px[(y * W + x) as usize]));
    let first = (0..H).find(|&y| row_hit(y))?;
    let last = (0..H).rev().find(|&y| row_hit(y))?;
    Some((first as i32 - ORIGIN, last as i32 + 1 - ORIGIN))
}

/// The rows of column `x` (from the div's left) that `hit` finds.
fn column_rows(px: &[[u8; 4]], x: i32, hit: impl Fn([u8; 4]) -> bool) -> Option<(i32, i32)> {
    let at = |y: u32| hit(px[(y * W + (x + ORIGIN) as u32) as usize]);
    let first = (0..H).find(|&y| at(y))?;
    let last = (0..H).rev().find(|&y| at(y))?;
    Some((first as i32 - ORIGIN, last as i32 + 1 - ORIGIN))
}

/// Focus text control `f` with `a..b` selected, or blur it.
fn set_focus(d: &mut RinchDocument, f: NodeId, sel: Option<(usize, usize)>) {
    match sel {
        Some((a, b)) => {
            for (k, v) in [
                ("data-focused", "true".to_string()),
                ("data-cursor-visible", "false".to_string()),
                ("data-selection-start", a.to_string()),
                ("data-cursor-pos", b.to_string()),
            ] {
                d.set_attribute(f, k, &v);
            }
        }
        None => d.set_attribute(f, "data-focused", "false"),
    }
    d.resolve_layout(W as f32, H as f32);
}

/// A 10px-tall text control at `font: 20px/10px` holding `Ågjy` in red,
/// whose glyphs stand out of its padding box above and below, is cut at
/// that box focused, selected or neither: Chrome 159 draws rows 0..10 in
/// each case. A `<textarea>` was cut only once its caret or selection stood
/// out (`reaches_out`), so unfocused its `Å` and `gjy` were drawn whole.
#[test]
fn a_text_controls_glyphs_are_cut_whatever_its_selection() {
    for tag in ["textarea", "input"] {
        let style = "font: 20px/10px InterT; border: 0; padding: 0; display: block; \
                     width: 150px; height: 10px; background: #fff; color: #f00";
        let html = match tag {
            "textarea" => format!("<textarea id=f style=\"{style}\">Ågjy</textarea>"),
            _ => format!("<input id=f value=\"Ågjy\" style=\"{style}\">"),
        };
        let (mut d, _) = scene("", &html);
        let f = NodeId(rinch_dom::testing::query_selector(&d.tree, "#f")[0]);
        let red = |p: [u8; 4]| p[0] > 120 && p[1] < 120 && p[2] < 120;
        for sel in [None, Some((0, 0)), Some((0, 3))] {
            set_focus(&mut d, f, sel);
            let got = rows(&paint(&mut d), red);
            assert!(
                got.is_some_and(|(t, b)| t >= 0 && b <= 10 && b - t >= 9),
                "{tag} {sel:?}: glyph rows {got:?}, Chrome 0..10"
            );
        }
    }
}

/// A two-line `<textarea>` at a `line-height` of a pixel or two with both
/// lines selected: each line's rect is its primary font's content area
/// around its own baseline, the second a little below the first. Column 5's
/// rows from the content box's top, the union of the two, in Chrome 159:
/// Inter's 19 + 5 at `1px`, `-12..13`; the Rinch Axis Test face's 16 + 4 at
/// `0.5px`, `1px` and `1.5px`, `-10..11`, `-10..11`, `-10..12`. Where a
/// rect's line was found from its midpoint, the second line's midpoint fell
/// in the first line at the face's sizes, its rect was put there, and the
/// union lost its last rows (`-10..10`).
#[test]
fn a_text_controls_selection_rect_stays_on_its_line() {
    let cases = [
        ("InterT", "1px", (-12, 13)),
        ("AxisFace, InterT", "0.5px", (-10, 11)),
        ("AxisFace, InterT", "1px", (-10, 11)),
        ("AxisFace, InterT", "1.5px", (-10, 12)),
    ];
    let mut bad = Vec::new();
    for (font, lh, want) in cases {
        let style = format!(
            "font: 20px/{lh} {font}; border: 0; padding: 30px 0; display: block; \
             width: 150px; height: 20px; background: #fff; color: transparent"
        );
        let (mut d, _) = scene(
            "",
            &format!("<textarea id=f style=\"{style}\">aaa\nbbb</textarea>"),
        );
        let f = NodeId(rinch_dom::testing::query_selector(&d.tree, "#f")[0]);
        set_focus(&mut d, f, Some((0, 7)));
        let got = column_rows(&paint(&mut d), 5, |p| p[..3].iter().any(|&c| c < 240))
            .map(|(t, b)| (t - 30, b - 30));
        if got != Some(want) {
            bad.push(format!("{font} {lh}: {got:?}, Chrome {want:?}"));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// Under positive leading (`20px/30px`) a line ends its highlight at its own
/// line box's bottom, though the next line's 40px `Y` stands out 10px above
/// that line's box: Chrome 159 paints line 0's text and `<img>` over rows
/// 0..30 and the `Y` over 20..69, both over the 10 rows between. Line 0
/// ended at 20, where the next line's text begins.
#[test]
fn a_line_ends_at_its_own_box_where_the_next_lines_text_stands_out() {
    let img = "<img style='width: 10px; height: 10px'>";
    let y = "<span style='font-size: 40px'>Y</span>";
    for body in [format!("aaa{img}<br>{y}"), format!("{img}<br>{y}")] {
        let (d, root) = scene("font: 20px/30px InterT", &body);
        let len = d
            .tree
            .get(root.0)
            .unwrap()
            .text_layout
            .as_ref()
            .unwrap()
            .text_content
            .len();
        let got: Vec<(i32, i32)> = d
            .query_selection_rects(root.0, 0, len)
            .iter()
            .map(|&(_, t, _, h)| (t.round() as i32, (t + h).round() as i32))
            .collect();
        let (line0, line1): (Vec<_>, Vec<_>) = got.iter().copied().partition(|r| r.0 < 20);
        assert!(
            !line0.is_empty() && line0.iter().all(|&r| r == (0, 30)),
            "{body}: {got:?}"
        );
        assert_eq!(line1, [(20, 69)], "{body}: {got:?}");
    }
}

/// #3854: a text control's caret is drawn on the line its byte and affinity
/// name, read as an index, not found from where it stands: neither its
/// midpoint (paint moved it with the line holding that) nor its line's top
/// (`field_caret_position` took the first line whose top equalled it) names
/// the line once a `line-height` of a few pixels makes the lines' boxes
/// overlap. Chrome 159 (only the caret drawn: the text filled transparent),
/// a textarea in 20px `"Rinch Axis Test", Inter` (`b` is Inter's), the
/// caret's device rows. Each row of the table was wrong before: by the
/// midpoint (`aaa\nbbb` after `bbb` at 1.25x and 0.5px gave 51..75, `bbb\naaa`
/// at its start at 2x 81..120) or by the top (after `bbb` at 3px, 51..76 and
/// 82..121, line 0's). Every caret of both texts at 0.5, 1, 1.5, 2 and 3px,
/// at 1.25x and 2x, matches Chrome.
#[test]
fn a_text_controls_caret_stays_on_its_line() {
    let cases = [
        (1.25, "aaa\nbbb", 7, "0.5px", (51, 76)),
        (1.25, "aaa\nbbb", 7, "3px", (55, 79)),
        (2.0, "aaa\nbbb", 7, "3px", (88, 127)),
        (2.0, "bbb\naaa", 0, "0.5px", (80, 119)),
        (2.0, "bbb\naaa", 3, "0.5px", (80, 119)),
        (2.0, "aaa\nbbb", 3, "0.5px", (80, 119)),
    ];
    let mut bad = Vec::new();
    for (scale, text, at, lh, want) in cases {
        let got = caret_rows(scale, text, lh, at, None);
        if got != Some(want) {
            bad.push(format!(
                "{scale}x {text:?} @{at} {lh}: {got:?}, Chrome {want:?}"
            ));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// #3854: a composition's underline is drawn on the line of the caret at
/// its first byte, ending on that caret's last device row (#3784), read from the
/// byte as the caret's line is: each of these was a row off, or on line 0,
/// before. The rows are Chrome 159's caret's on that line
/// ([`a_text_controls_caret_stays_on_its_line`]); Chrome draws a composition
/// it is sent through DevTools as a highlight, not an underline.
#[test]
fn a_composition_underline_stays_on_its_caret_line() {
    let cases = [
        (1.25, "aaa\nbbb", 7, "0.5px", 76),
        (1.25, "aaa\nbbb", 7, "3px", 79),
        (2.0, "aaa\nbbb", 7, "3px", 127),
        (2.0, "bbb\naaa", 0, "0.5px", 119),
    ];
    let mut bad = Vec::new();
    for (scale, text, at, lh, want) in cases {
        let got = caret_rows(scale, text, lh, at, Some("bb"));
        // `scale` device px thick, ending on that row.
        if got.map(|r| r.1) != Some(want) {
            bad.push(format!(
                "{scale}x {text:?} @{at} {lh}: {got:?}, to end on row {want}"
            ));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The device rows `(first, last)` at `scale` of what a focused textarea in
/// 20px/`lh` `"Rinch Axis Test", Inter` holding `text`, its text filled
/// transparent, draws in black left of where a scrollbar could stand: its
/// caret at `at`, or, composing `preedit` there, only that composition's
/// underline (the caret hidden).
fn caret_rows(
    scale: f64,
    text: &str,
    lh: &str,
    at: usize,
    preedit: Option<&str>,
) -> Option<(i32, i32)> {
    let style = format!(
        "font: 20px/{lh} AxisFace, InterT; border: 0; padding: 30px 0; display: block; \
         width: 150px; height: 20px; background: #fff; color: #000; \
         -webkit-text-fill-color: transparent"
    );
    let (mut d, _) = scene(
        "",
        &format!("<textarea id=f style=\"{style}\">{text}</textarea>"),
    );
    let f = NodeId(rinch_dom::testing::query_selector(&d.tree, "#f")[0]);
    set_focus(&mut d, f, Some((at, at)));
    let shown = if preedit.is_some() { "false" } else { "true" };
    d.set_attribute(f, "data-cursor-visible", shown);
    if let Some(p) = preedit {
        d.set_attribute(f, "data-preedit", p);
    }
    d.resolve_layout(W as f32, H as f32);
    let (w, h) = ((W as f64 * scale) as u32, (H as f64 * scale) as u32);
    let mut painter = TinySkiaPainter::new(w, h);
    painter.fill_white();
    let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &d.tree,
        &mut painter,
        scale,
        (W as f32, H as f32),
        &mut d.font_cx,
        &mut cx,
    );
    let px = painter.pixels().as_chunks::<4>().0.to_vec();
    let row_hit = |y: u32| (0..(130.0 * scale) as u32).any(|x| px[(y * w + x) as usize][0] < 240);
    let first = (0..h).find(|&y| row_hit(y))?;
    let last = (0..h).rev().find(|&y| row_hit(y))?;
    Some((first as i32, last as i32))
}
