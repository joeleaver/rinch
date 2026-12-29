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
    let rows = inline.image_rows.get_or_init(|| image_rows(inline));
    let at = rows.binary_search_by_key(&img, |r| r.id).ok()?;
    let ImageRows {
        index, top, bottom, ..
    } = rows[at];
    selected
        .iter()
        .any(|&(a, b)| (a.min(b)..a.max(b)).contains(&index))
        .then(|| ((top - y).min(0.0), (bottom - y).max(height)))
}

/// Whether inline box `id` of `inline`'s lines is an `<img>`.
pub(super) fn is_image(inline: &crate::node::InlineLayout, id: u64) -> bool {
    !inline.image_boxes.is_empty()
        && inline
            .image_rows
            .get_or_init(|| image_rows(inline))
            .binary_search_by_key(&id, |r| r.id)
            .is_ok()
}

/// Where an `<img>` stands in an IFC root's lines.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ImageRows {
    /// The image's node id.
    id: u64,
    /// Its flat byte offset in the text.
    index: usize,
    /// The rows of its line ([`line_rows`]), from the root's content origin.
    top: f32,
    bottom: f32,
}

/// Every `<img>` of `inline`'s lines, sorted by id, in one walk of them: a
/// walk per image was quadratic in the images of a paragraph.
fn image_rows(inline: &crate::node::InlineLayout) -> Box<[ImageRows]> {
    let layout: &parley::layout::Layout<Brush> = &inline.layout;
    let mut images = inline.image_boxes.clone();
    images.sort_unstable();
    let index: std::collections::HashMap<u64, usize> =
        layout.inline_boxes().map(|b| (b.id, b.index)).collect();
    let mut rows = Vec::with_capacity(images.len());
    let mut lines = layout.lines().peekable();
    while let Some(line) = lines.next() {
        let (top, bottom) = line_rows(&line, lines.peek());
        for item in line.items() {
            if let parley::layout::PositionedLayoutItem::InlineBox(b) = item
                && images.binary_search(&b.id).is_ok()
                && let Some(&index) = index.get(&b.id)
            {
                rows.push(ImageRows {
                    id: b.id,
                    index,
                    top,
                    bottom,
                });
            }
        }
    }
    rows.sort_unstable_by_key(|r| r.id);
    rows.into()
}
