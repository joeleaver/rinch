//! The stretch of a selected `<img>`, painted over the image (#3853).

use super::{Brush, line_inline_boxes, line_rows};

/// The highlight of each `<img>` (`InlineLayout::image_boxes`) the read-only
/// selection `a..b` (byte offsets, either order) holds on IFC root `inline`'s
/// lines: `(id, (x, y, width, height))`, layout-local, its border box wide
/// and its line box tall, moved by the relative offset it is drawn at
/// (#1425). The same stretch [`super::selection_rects_for_inline`] gives it.
///
/// Paint draws it over the image, after the image, where the rest of the
/// selection goes under the text ([`super::text_selection_rects_for_inline`]
/// leaves the images out): Chrome 159 tints a selected image, and paints no
/// selection under it. A 10px red `<img>` in `font: 20px/30px` under a
/// `::selection` of rinch's own wash, `rgba(51, 154, 240, 0.392)`, reads
/// `175,60,94` over the image and `175,215,249` above and below it in its
/// column, the wash once over each; under an opaque `::selection` Chrome
/// draws it at 80% (`#00f`: `51,0,204` and `51,51,255`), which rinch's
/// translucent wash never is.
pub(crate) fn selected_image_rects(
    inline: &crate::node::InlineLayout,
    a: usize,
    b: usize,
) -> Vec<(u64, (f32, f32, f32, f32))> {
    let (a, b) = (a.min(b), a.max(b));
    let mut out = Vec::new();
    if inline.image_boxes.is_empty() || a >= b {
        return out;
    }
    let layout: &parley::layout::Layout<Brush> = &inline.layout;
    let mut lines = layout.lines().peekable();
    while let Some(line) = lines.next() {
        let range = line.text_range();
        let (start, end) = (a.max(range.start), b.min(range.end));
        if start >= end {
            continue;
        }
        let (top, bottom) = line_rows(&line, lines.peek());
        for (id, index, x0, x1) in line_inline_boxes(layout, &line) {
            if (start..end).contains(&index) && x1 > x0 && inline.image_boxes.contains(&id) {
                let (dx, dy) = inline.relative_offset_at(index);
                out.push((id, (x0 + dx, top + dy, (x1 - x0).max(1.0), bottom - top)));
            }
        }
    }
    out
}
