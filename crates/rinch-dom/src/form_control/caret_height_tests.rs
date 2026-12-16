//! A text control caret's height: its primary font's content area, without
//! the font's line gap, rounded at 1x and scaled (#3731, #3784).

use super::field_caret_height;
use crate::RinchDocument;
use crate::computed_style::NormalLine;
use rinch_core::dom::DomTree;

/// An `<input>` of `font_size` px whose primary font is `line` (per em):
/// its normal line and its caret's height at each of `scales`.
fn caret_heights(font_size: f32, line: NormalLine, scales: &[f32]) -> (f32, Vec<f32>) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_inner_html(
        body,
        &format!("<input id=i style='font-size: {font_size}px'>"),
    );
    let i = doc.query_selector("#i").expect("#i").0;
    let node = doc.tree.get_mut(i).expect("live");
    let mut style = (*node.computed_style).clone();
    style.normal_line = Some(line);
    node.computed_style = style.into();
    let node = doc.tree.get(i).expect("live");
    (
        node.computed_style.normal_line_px(),
        scales
            .iter()
            .map(|&s| field_caret_height(node, s))
            .collect(),
    )
}

/// Chrome 159 draws a 20px Liberation Serif caret 22px tall beside a line
/// of text 23 tall (hhea 1825 and 443 with a line gap of 87, of 2048: an
/// ascent of 17.82 → 18, a descent of 4.33 → 4 and a gap of 0.85 → 1): the
/// caret is the ascent and the descent, not the gap. Measured with the
/// host's face; no bundled face has a line gap.
#[test]
fn a_fonts_line_gap_is_no_part_of_its_caret() {
    let serif = NormalLine {
        ascent: 1825.0 / 2048.0,
        descent: 443.0 / 2048.0,
        line_gap: 87.0 / 2048.0,
    };
    let (line, carets) = caret_heights(20.0, serif, &[1.0]);
    assert_eq!((line, carets), (23.0, vec![22.0]));
}

/// The caret's height is its 1x height scaled, as Chrome draws it: a 15px
/// Inter caret (14.53 + 3.62 → 15 + 4) is 38 device px at scale 2 and 28.5
/// at 1.5, where rounding each at the device scale gives 29 + 7 and 22 + 5.
/// A 1x height scaled (`normal_line_px() * scale`, before #3784) agrees
/// here: this guards the rounding against moving to the device scale, the
/// line-gap test above against the old height.
#[test]
fn a_carets_height_is_rounded_at_1x_and_scaled() {
    let inter = NormalLine {
        // Inter's hhea, of 2048 units.
        ascent: 1984.0 / 2048.0,
        descent: 494.0 / 2048.0,
        line_gap: 0.0,
    };
    let (_, carets) = caret_heights(15.0, inter, &[1.0, 1.5, 2.0]);
    assert_eq!(carets, vec![19.0, 28.5, 38.0]);
}
