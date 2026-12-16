//! [`super::break_line_at`] (#3816): a line is committed at the max advance
//! nearest the wrap that ends it where it must, whichever side of the wrap
//! that is.

use super::{FieldLines, break_line_at};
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
fn rebreak(layout: &mut parley::Layout<peniko::Brush>, target: &FieldLines, wrap: f32) -> bool {
    let mut breaker = layout.break_lines();
    let mut all = true;
    for i in 0..target.lines.len() {
        if !break_line_at(&mut breaker, target.end_of(i, TEXT.len()), wrap) {
            all = false;
            break;
        }
    }
    breaker.break_remaining(wrap);
    all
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
        assert!(rebreak(&mut l, &target, wrap), "target at {other}");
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
    assert!(!rebreak(&mut l, &target, wrap));
    assert_eq!(starts(&l), starts(&layout(wrap)));
}
