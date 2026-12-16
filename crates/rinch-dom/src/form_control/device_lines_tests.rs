//! [`super::break_line_at`] (#3816): a line is committed at the max advance
//! nearest the wrap that ends it where it must, whichever side of the wrap
//! that is, and aligned within the wrap (#3831). [`super::line_places`]
//! (#3831): each device line that starts where its 1x line does stands on
//! it.

use super::{
    FieldLines, break_at_field_lines, field_text_layout, line_places, rebreak, wrap_width,
};
use crate::computed_style::ComputedStyle;
use parley::fontique::{Blob, FontInfoOverride};

const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

/// Narrow words in 2px Inter, each narrower than the reach.
const TEXT: &str = "i l i l i l i l i l i l i l i l i l i l i l i l";

fn layout(max: f32) -> parley::Layout<peniko::Brush> {
    let mut font_cx = parley::FontContext::new();
    font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(INTER)),
        Some(FontInfoOverride {
            family_name: Some("InterT"),
            ..Default::default()
        }),
    );
    let style = ComputedStyle {
        font_size: 2.0,
        font_family: "InterT".into(),
        ..ComputedStyle::default()
    };
    let mut layout_cx = parley::LayoutContext::new();
    style.build_parley_layout(TEXT, 1.0, &mut font_cx, &mut layout_cx, Some(max))
}

fn starts(layout: &parley::Layout<peniko::Brush>) -> Vec<usize> {
    layout.lines().map(|l| l.text_range().start).collect()
}

/// `layout` broken again line by line where `target` breaks, at `wrap`.
fn rebreak_text(
    layout: &mut parley::Layout<peniko::Brush>,
    target: &FieldLines,
    wrap: f32,
) -> bool {
    rebreak(layout, target, TEXT.len(), wrap)
}

/// Lines a little wider and a little narrower than the wrap: each is
/// matched, line for line, from a layout broken at the wrap. The wrap is
/// the first, in quarter px, at which both a px less and a px more break
/// elsewhere.
#[test]
fn a_line_is_broken_where_its_target_breaks_either_side_of_the_wrap() {
    let differs = |wrap: f32, other: f32| starts(&layout(other)) != starts(&layout(wrap));
    let wrap = (40..80)
        .map(|q| q as f32 / 4.0)
        .find(|&w| differs(w, w - 1.0) && differs(w, w + 1.0))
        .expect("a wrap both sides of which break elsewhere");
    for other in [wrap - 1.0, wrap + 1.0] {
        let target = FieldLines::of(&layout(other));
        let want: Vec<usize> = target.lines.iter().map(|l| l.0).collect();
        let mut l = layout(wrap);
        assert!(rebreak_text(&mut l, &target, wrap), "target at {other}");
        assert_eq!(starts(&l), want, "target at {other}, wrap {wrap}");
        assert!(target.agree(&l));
    }
}

/// A target no advance within reach of the wrap gives is not forced: the
/// line, and the rest, are broken at the wrap.
#[test]
fn a_target_out_of_reach_is_left_at_the_wrap() {
    let wrap = 12.0;
    let target = FieldLines::of(&layout(wrap * 3.0));
    let mut l = layout(wrap);
    assert!(!rebreak_text(&mut l, &target, wrap));
    assert_eq!(starts(&l), starts(&layout(wrap)));
}

/// Each line's text, `start..end`: where it starts to where the next does.
fn ranges(starts: &[usize], len: usize) -> Vec<std::ops::Range<usize>> {
    (0..starts.len())
        .map(|i| starts[i]..starts.get(i + 1).copied().unwrap_or(len))
        .collect()
}

/// The #3816 textarea: 15px Inter under `font-size-adjust: 0.55`, as wide
/// as rinch's own width of `Wxe hEn mno` (98.26996px), aligned `align`.
/// Answers the document and the field.
fn textarea_3816(align: &str) -> (crate::RinchDocument, rinch_core::dom::NodeId) {
    use rinch_core::dom::DomTree;
    let mut doc = crate::RinchDocument::new();
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(INTER)),
        Some(FontInfoOverride {
            family_name: Some("InterT"),
            ..Default::default()
        }),
    );
    let body = doc.body();
    doc.set_inner_html(
        body,
        &format!(
            "<textarea id=f style=\"display: block; margin: 0; padding: 0; border: 0; \
             width: 98.26996px; height: 120px; font: 15px InterT; \
             font-size-adjust: 0.55; line-height: 22.5px; text-align: {align}\"></textarea>"
        ),
    );
    doc.resolve_layout(400.0, 300.0);
    let f = doc.query_selector("#f").expect("#f");
    (doc, f)
}

const VALUE_3816: &str = "Wxe hEn mno Eat rst uvz AB HRS";

/// `VALUE_3816` in the #3816 textarea aligned `align`, shaped at 1x and at
/// `scale` and broken again where the 1x lines break: the 1x layout, the
/// device layout and the device wrap.
fn shaped_3816(
    align: &str,
    scale: f32,
) -> (
    parley::Layout<peniko::Brush>,
    parley::Layout<peniko::Brush>,
    f32,
) {
    let (mut doc, f) = textarea_3816(align);
    let node = doc.tree.get(f.0).expect("live");
    let (font_cx, mut layout_cx) = (&mut doc.font_cx, parley::LayoutContext::new());
    let css_layout = field_text_layout(node, VALUE_3816, 1.0, None, font_cx, &mut layout_cx);
    let css = FieldLines::of(&css_layout);
    let mut device = field_text_layout(node, VALUE_3816, scale, None, font_cx, &mut layout_cx);
    assert!(
        !css.agree(&device),
        "control: at {scale} the device layout breaks elsewhere than the 1x one"
    );
    break_at_field_lines(node, &mut device, &css, VALUE_3816, scale);
    let wrap = wrap_width(node, scale).expect("a textarea wraps");
    (css_layout, device, wrap)
}

/// #3816, pinned on the lines themselves: every device line holds the text
/// its 1x line holds, start to end, where the device layout broke a word
/// early at 1.5.
#[test]
fn each_device_line_holds_its_1x_lines_text() {
    let (css, device, _) = shaped_3816("left", 1.5);
    let len = VALUE_3816.len();
    assert_eq!(ranges(&starts(&device), len), ranges(&starts(&css), len));
}

/// #3831. A line re-broken past the wrap (wider than it by the two layouts'
/// drift) is aligned to the wrap as its 1x line is to the column: its
/// content ends at the wrap when right-aligned and is centred in it when
/// centred, as every other line is. parley start-aligned it, as a line
/// wider than its width, off its place by its overflow. The target is
/// broken a px wider than the wrap, so its lines are up to a px wider than
/// the wrap; the #3816 textarea's line overflows by 1.5e-5px.
#[test]
fn a_line_rebroken_past_the_wrap_keeps_its_alignment() {
    let wrap = (40..80)
        .map(|q| q as f32 / 4.0)
        .find(|&w| starts(&layout(w + 1.0)) != starts(&layout(w)))
        .expect("a wrap a px past which breaks elsewhere");
    let target = FieldLines::of(&layout(wrap + 1.0));
    for (align, alignment) in [
        ("right", parley::Alignment::Right),
        ("center", parley::Alignment::Center),
    ] {
        let mut l = layout(wrap);
        assert!(rebreak_text(&mut l, &target, wrap), "{align}");
        l.align(alignment, parley::AlignmentOptions::default());
        let mut widest = 0.0f32;
        for (i, line) in l.lines().enumerate() {
            let m = line.metrics();
            let content = m.advance - m.hanging_advance;
            widest = widest.max(content);
            let (at, want) = match alignment {
                parley::Alignment::Right => (m.offset + content, wrap),
                _ => (m.offset + content / 2.0, wrap / 2.0),
            };
            assert!(
                (at - want).abs() < 1e-3,
                "{align}, line {i}: at {at}, want {want} (offset {}, content {content})",
                m.offset
            );
        }
        assert!(
            widest > wrap + 0.1,
            "control: a line overflows ({widest} at {wrap})"
        );
    }
}

/// #3831. Device lines are matched to 1x lines one by one: a line that
/// starts where its 1x line does stands on it though another line does not,
/// and a line that does not keeps the device layout's own place. Every line
/// used to fall back to the device layout's place when one disagreed.
#[test]
fn a_matched_line_stands_on_its_1x_line_though_another_does_not() {
    let device = layout(4.0);
    let starts = starts(&device);
    assert!(starts.len() >= 3, "control: three lines");
    // 1x lines, at scale 2: the first and third start where the device
    // ones do, the second does not.
    let css = FieldLines {
        height: 100.0,
        lines: vec![
            (starts[0], 10.0, 0.0, 20.0),
            (starts[1] + 1, 30.0, 20.0, 40.0),
            (starts[2], 50.0, 40.0, 60.0),
        ],
    };
    let places = line_places(&device, &css, 2.0);
    let m: Vec<_> = device.lines().map(|l| *l.metrics()).collect();
    assert_eq!(places[0], (20.0 - m[0].baseline as f64, 0.0, 40.0));
    assert_eq!(
        places[1],
        (
            0.0,
            m[1].block_min_coord as f64,
            m[1].block_max_coord as f64
        )
    );
    assert_eq!(places[2], (100.0 - m[2].baseline as f64, 80.0, 120.0));
    // Past the 1x lines, the device layout's own.
    for (i, place) in places.iter().enumerate().skip(3) {
        assert_eq!(place.0, 0.0, "line {i}");
    }
}
