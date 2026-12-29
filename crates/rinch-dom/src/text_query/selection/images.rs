//! The stretch of a selected `<img>`, painted by the image itself (#3853).

use super::{Brush, line_rows};

/// How far up and down the highlight of the selected `<img>` `img` reaches, on
/// IFC root `inline`'s lines, when one of the byte ranges `selected` (either
/// order) holds it: `(top, bottom)` in CSS px from the top of the image's
/// border box, `height` tall and drawn `y` below the root's content origin.
/// The highlight is as wide as the border box.
///
/// It is the image's own paint, drawn over the picture in the image's
/// transform, `opacity` and filter (`paint::img_element`), where the rest of
/// the selection goes under the text
/// ([`super::text_selection_rects_for_inline`] leaves the images out).
/// Chrome 159, measured (a 10px red `<img>` in `font: 20px/30px` under a
/// `::selection` of rinch's own wash, `rgba(51, 154, 240, 0.392)`): `175,60,94`
/// over the image and `175,215,249` above and below it in its column, the
/// wash once over each; nothing at `opacity: 0`; the whole column moved,
/// scaled and turned by the image's `transform`. An image moved by
/// `position: relative` has the column at its own `x`,
/// covering both the line box, which does not move, and the image where it is
/// drawn — hence a union of the two here. Under an opaque `::selection`
/// Chrome draws the tint at 80% (`#00f`: `51,0,204`), which rinch's
/// translucent wash never is.
pub(crate) fn selected_image_stretch(
    inline: &crate::node::InlineLayout,
    selected: &[(usize, usize)],
    img: u64,
    y: f32,
    height: f32,
) -> Option<(f32, f32)> {
    let layout: &parley::layout::Layout<Brush> = &inline.layout;
    let index = layout.inline_boxes().find(|b| b.id == img)?.index;
    if !selected
        .iter()
        .any(|&(a, b)| (a.min(b)..a.max(b)).contains(&index))
    {
        return None;
    }
    let mut lines = layout.lines().peekable();
    while let Some(line) = lines.next() {
        // Not `line_inline_boxes`, which looks up every box's byte: this is
        // asked once per image.
        if line.items().any(|item| {
            matches!(item, parley::layout::PositionedLayoutItem::InlineBox(b) if b.id == img)
        }) {
            let (top, bottom) = line_rows(&line, lines.peek());
            return Some(((top - y).min(0.0), (bottom - y).max(height)));
        }
    }
    None
}
