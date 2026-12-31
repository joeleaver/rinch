//! A selection's highlight over an IFC root's lines, where its text and its
//! atomic inlines are drawn.

use super::{Boxes, Brush, line_rows, selection_rects_impl};
use crate::node::InlineLayout;

/// [`selection_rects_for_layout`](super::selection_rects_for_layout) over an IFC root's lines, each piece moved
/// where its text is drawn by the relative inline elements around it (#1425).
/// Of its inline boxes only an `<img>` in the range is highlighted
/// (`Boxes::Text`, #3839):
/// the range is cut at every relative span's edge inside it and each part is
/// moved by the offset its first byte is drawn at. The same rects as
/// [`selection_rects_for_layout`](super::selection_rects_for_layout) when nothing in the IFC is relatively
/// positioned.
pub fn selection_rects_for_inline(
    inline: &InlineLayout,
    a: usize,
    b: usize,
) -> Vec<(f32, f32, f32, f32)> {
    let image = |id: u64| super::images::is_image(inline, id);
    inline_rects(inline, a, b, &image)
}

/// [`selection_rects_for_inline`] with its `<img>`s left out: the wash
/// painted under the text. Each image's stretch is painted over the image,
/// by the image ([`selected_image_stretch`](super::selected_image_stretch), #3853), as Chrome 159 paints it.
pub(crate) fn text_selection_rects_for_inline(
    inline: &InlineLayout,
    a: usize,
    b: usize,
) -> Vec<(f32, f32, f32, f32)> {
    inline_rects(inline, a, b, &|_| false)
}

/// The drawn extent of bytes `a..b` of an IFC root's lines, the boxes among
/// them included, as `(x, y, width, height)` rects, each line box tall and
/// moved by the relative inline elements around it.
pub(crate) fn covered_rects_for_inline(
    inline: &InlineLayout,
    a: usize,
    b: usize,
) -> Vec<(f32, f32, f32, f32)> {
    let mut out = Vec::new();
    for w in span_cuts(inline, a, b).windows(2) {
        let (dx, dy) = inline.relative_offset_at(w[0]);
        out.extend(
            selection_rects_impl(&inline.layout, w[0], w[1], Boxes::Covered, &|byte| {
                inline.content_area_at(byte)
            })
            .into_iter()
            .map(|(x, y, width, height)| (x + dx, y + dy, width, height)),
        );
    }
    out
}

/// [`selection_rects_for_inline`], highlighting the atomic inlines `kept`
/// names.
fn inline_rects(
    inline: &InlineLayout,
    a: usize,
    b: usize,
    kept: &dyn Fn(u64) -> bool,
) -> Vec<(f32, f32, f32, f32)> {
    let (a, b) = (a.min(b), a.max(b));
    let primary = |byte| inline.content_area_at(byte);
    if inline.relative_spans.is_empty() {
        return selection_rects_impl(&inline.layout, a, b, Boxes::Text(kept), &primary);
    }
    // A box moved by its own offset is no part of its line's highlight: it
    // has a column of its own, where it is drawn (#3956).
    let kept_in_line = |id| kept(id) && inline.own_box_offset(id).is_none();
    let boxes = Boxes::Text(&kept_in_line);
    let cuts = span_cuts(inline, a, b);
    let mut out = Vec::new();
    for w in cuts.windows(2) {
        let (dx, dy) = inline.relative_offset_at(w[0]);
        out.extend(
            selection_rects_impl(&inline.layout, w[0], w[1], boxes, &primary)
                .into_iter()
                .map(|(x, y, width, height)| (x + dx, y + dy, width, height)),
        );
    }
    for (id, at) in inline.atomic_inlines() {
        if (a..b).contains(&at)
            && kept(id)
            && let Some(own) = inline.own_box_offset(id)
        {
            let around = inline.relative_offset_at(at);
            out.extend(column(inline, id, around, own, (0.0, 0.0)));
        }
    }
    out
}

/// [`selection_rects_with_boxes`](super::selection_rects_with_boxes) over an IFC root's lines, moved where the
/// text and boxes are drawn (#1425), as [`selection_rects_for_inline`] moves
/// the text: the range is cut at each relative span's edge, and each part is
/// asked with the selected boxes that are drawn at its offset and stand in
/// it (each box once). `get` looks a node up.
pub fn selection_rects_with_boxes_for_inline<'a>(
    inline: &InlineLayout,
    a: usize,
    b: usize,
    selected: &[u64],
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a crate::node::Node> + Copy,
) -> Vec<(f32, f32, f32, f32)> {
    let (a, b) = (a.min(b), a.max(b));
    let primary = |byte| inline.content_area_at(byte);
    if inline.relative_spans.is_empty() {
        return selection_rects_impl(&inline.layout, a, b, Boxes::Selected(selected), &primary);
    }
    let cuts = span_cuts(inline, a, b);
    // Each selected box: where it stands in the text (an atomic inline's
    // byte; `None` for an edge box) and the offset it is drawn at.
    let at: std::collections::HashMap<u64, usize> = inline.atomic_inlines().collect();
    let boxes: Vec<(u64, Option<usize>, (f32, f32))> = selected
        .iter()
        .map(|&id| {
            (
                id,
                at.get(&id).copied(),
                inline.inline_box_relative_offset(id, get),
            )
        })
        .collect();
    let mut taken = vec![false; boxes.len()];
    let mut out = Vec::new();
    for w in cuts.windows(2) {
        let offset = inline.relative_offset_at(w[0]);
        let mine: Vec<u64> = boxes
            .iter()
            .zip(taken.iter_mut())
            .filter_map(|(&(id, at, o), taken)| {
                let here = o == offset
                    && at.is_none_or(|at| w[0] <= at && at <= w[1])
                    && inline.own_box_offset(id).is_none();
                (here && !*taken).then(|| {
                    *taken = true;
                    id
                })
            })
            .collect();
        let (dx, dy) = offset;
        out.extend(
            selection_rects_impl(&inline.layout, w[0], w[1], Boxes::Selected(&mine), &primary)
                .into_iter()
                .map(|(x, y, width, height)| (x + dx, y + dy, width, height)),
        );
    }
    // The boxes drawn at no piece's offset: one moved by its own (#3956), one
    // in a relative element that holds no text, and any when the range holds
    // no byte. Each has a column of its own.
    for (&(id, at, (x, y)), _) in boxes.iter().zip(&taken).filter(|(_, taken)| !**taken) {
        if at.is_some() {
            let own = inline.own_box_offset(id).unwrap_or((0.0, 0.0));
            let margins = get(id).map_or((0.0, 0.0), |n| {
                crate::ifc::atomic_vertical_margins(&n.computed_style)
            });
            let around = (x - own.0, y - own.1);
            out.extend(column(inline, id, around, own, margins));
        }
    }
    out
}

/// The byte range `a..b` (`a <= b`) cut at the edges of the relative spans
/// that hold text, whose pieces are each drawn at one offset: every cut, both
/// ends included, in order.
fn span_cuts(inline: &InlineLayout, a: usize, b: usize) -> Vec<usize> {
    let mut cuts: Vec<usize> = inline
        .relative_spans
        .iter()
        .filter(|s| s.start < s.end)
        .flat_map(|s| [s.start, s.end])
        .filter(|&c| a < c && c < b)
        .collect();
    cuts.push(a);
    cuts.push(b);
    cuts.sort_unstable();
    cuts.dedup();
    cuts
}

/// The highlight `(x, y, width, height)` of selected atomic inline `id`,
/// moved by `around` (the relative inline elements around it, its line with
/// it) and by `own` (its own `position: relative` offset, which leaves the
/// line): as wide as the box, at the box, covering both the line's rows and
/// the box. `margins` are the box's top and bottom ones, which its place in
/// the line includes. Chrome 159: a selected 20px `<img>` at `left: 60px;
/// top: 40px` in a 30px line is a column 60px right of its place, from the
/// line's top to the image's bottom, with a gap where it would have been.
/// `None` when no line holds the box.
fn column(
    inline: &InlineLayout,
    id: u64,
    around: (f32, f32),
    own: (f32, f32),
    margins: (f32, f32),
) -> Option<(f32, f32, f32, f32)> {
    let layout: &parley::layout::Layout<Brush> = &inline.layout;
    let mut lines = layout.lines().peekable();
    while let Some(line) = lines.next() {
        let found = line.items().find_map(|item| match item {
            parley::layout::PositionedLayoutItem::InlineBox(b) if b.id == id => Some(b),
            _ => None,
        });
        if let Some(b) = found {
            let (top, bottom) = line_rows(&line, lines.peek());
            let top = top.min(b.y + margins.0 + own.1);
            let bottom = bottom.max(b.y + b.height - margins.1 + own.1);
            return Some((
                b.x + around.0 + own.0,
                top + around.1,
                b.width,
                bottom - top,
            ));
        }
    }
    None
}
