//! The highlight of one line as rects: its pieces in visual order, cut where
//! the text's height changes and joined where nothing is between them.

use super::*;

/// A line's highlight rects with neighbours that meet and are of one height
/// joined: the stretches cut around its inline boxes (#3839) are one rect
/// where nothing between them was left out.
pub(super) fn join_line_rects(rects: Vec<(f32, f32, f32, f32)>) -> Vec<(f32, f32, f32, f32)> {
    const EPS: f32 = 0.01;
    let mut out: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(rects.len());
    for r in rects {
        match out.last_mut() {
            Some(last) if (last.0 + last.2 - r.0).abs() < EPS && last.1 == r.1 && last.3 == r.3 => {
                last.2 = r.0 + r.2 - last.0;
            }
            _ => out.push(r),
        }
    }
    out
}

/// `(left, right, content area)`: a stretch of a line whose text has one
/// content area, `None` where it holds no text ([`line_pieces`]).
type Stretch = (f32, f32, Option<(f32, f32)>);

/// The highlight of `l..r` on a line whose box is `top..bottom`, pushed onto
/// `rects` as `(x, y, width, height)`: one rect per stretch whose text has
/// one content area, each reaching that area where it stands out of the line
/// box, neighbours of the same height joined (#3826). `extents` is the
/// line's text ([`crate::ifc::line_text_extents`]). Chrome 159, `font:
/// 20px/10px Inter` holding `aaa` then `yyy` in Space Grotesk, the whole
/// text selected: `-7..17` over `aaa` (Inter's 19 + 5 around the baseline,
/// 12 down), `-8..18` over `yyy` (Space Grotesk's 20 + 6). A stretch holding
/// no text (an `<img>` or a box the editor selected) is the line box; what
/// lies between two pieces of text in one call goes with the text before it
/// (a selection's caller cuts its inline boxes out first, [`super::selection::Boxes`]). At
/// least 1px wide, as a collapsed piece is drawn.
pub(super) fn line_pieces(
    extents: &[(f32, f32, f32, f32)],
    l: f32,
    r: f32,
    top: f32,
    bottom: f32,
    rects: &mut Vec<(f32, f32, f32, f32)>,
) {
    const EPS: f32 = 0.01;
    let mut stretches: Vec<Stretch> = Vec::new();
    let mut start = l;
    let mut area: Option<(f32, f32)> = None;
    for &(x0, x1, t, b) in extents {
        if x1 <= l + EPS || x0 >= r - EPS {
            continue;
        }
        match area {
            None => area = Some((t, b)),
            Some(open) if open != (t, b) => {
                let cut = x0.clamp(start, r);
                stretches.push((start, cut, area));
                (start, area) = (cut, Some((t, b)));
            }
            Some(_) => {}
        }
    }
    stretches.push((start, r, area));
    let mut out: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(stretches.len());
    for (x0, x1, area) in stretches {
        let (t, b) = area.map_or((top, bottom), |(t, b)| (top.min(t), bottom.max(b)));
        match out.last_mut() {
            Some(last) if last.2 == t && last.3 == b => last.1 = x1,
            // A stretch of no width beside another adds nothing.
            Some(_) if x1 <= x0 => {}
            _ => out.push((x0, x1, t, b)),
        }
    }
    rects.extend(
        out.into_iter()
            .map(|(x0, x1, t, b)| (x0, t, (x1 - x0).max(1.0), b - t)),
    );
}

/// The visual pieces `(left, right)` of the byte range `[a, b)` on `line`,
/// left to right: each contiguous stretch of clusters whose first byte is in
/// the range, walked in visual order (Parley's `Selection::geometry_with`
/// rule). An inline box is as `highlights(id, index)` says
/// ([`super::selection::Boxes::highlights`]): highlighted, a piece of its own; not, a gap
/// (#3839); `None`, an atomic inline is selected when its index is in the
/// range and an edge box is neither selected nor a gap; a cluster with no advance (a bidi control, a zero-width
/// space) adds no piece. A selected hard break (`<br>`, a preserved `\n`) that
/// is in no cluster of the line is a newline's width (a quarter of ascent +
/// descent) from the caret before it, joined to the piece it touches — what
/// [`selection_rects_for_layout`] gives it on a left-to-right line. In a
/// right-to-left paragraph it is past the line's left end, where the break
/// stands: past an image or an element's padding there (#3983).
pub(super) fn bidi_line_pieces(
    layout: &parley::layout::Layout<Brush>,
    line: &parley::layout::Line<'_, Brush>,
    a: usize,
    b: usize,
    highlights: impl Fn(u64, usize) -> Option<bool>,
    emit: &mut impl FnMut(f32, f32),
) {
    let mut pieces: Vec<(f32, f32)> = Vec::new();
    let mut open: Option<(f32, f32)> = None;
    let mut walked = None;
    for item in line.items() {
        let glyph_run = match item {
            // A run of several styles is as many glyph runs, and walked once.
            parley::layout::PositionedLayoutItem::GlyphRun(g) => {
                if walked.replace(g.run().index()) == Some(g.run().index()) {
                    continue;
                }
                g
            }
            parley::layout::PositionedLayoutItem::InlineBox(bx) => {
                let Some(index) = layout
                    .inline_boxes()
                    .find(|ib| ib.id == bx.id)
                    .map(|ib| ib.index)
                else {
                    continue;
                };
                let (x0, x1) = (bx.x, bx.x + bx.width);
                match highlights(bx.id, index) {
                    // Covered: an inline element's padding (#1426) is neither
                    // selected nor a gap, so a piece open across it runs on
                    // to the next selected cluster, and an atomic inline in
                    // the range runs the piece over it.
                    None if crate::ifc::is_edge_box(bx.id) => {}
                    None if (a..b).contains(&index) => {
                        open = Some(match open {
                            Some((l, _)) => (l, x1),
                            None => (x0, x1),
                        });
                    }
                    // Highlighted: a piece of its own, the line box tall.
                    Some(true) => {
                        pieces.extend(open.take());
                        pieces.push((x0, x1));
                    }
                    // Not highlighted: a gap (#3839).
                    _ => pieces.extend(open.take()),
                }
                continue;
            }
        };
        let mut x = glyph_run.offset();
        for cluster in glyph_run.run().visual_clusters() {
            let x0 = x;
            x += cluster.advance();
            if cluster.advance() == 0.0 {
                continue;
            }
            if (a..b).contains(&cluster.text_range().start) {
                open = Some(match open {
                    Some((l, _)) => (l, x),
                    None => (x0, x),
                });
            } else if let Some(piece) = open.take() {
                pieces.push(piece);
            }
        }
    }
    pieces.extend(open);
    let range = line.text_range();
    if line.break_reason() == parley::layout::BreakReason::Explicit
        && range.end > range.start
        && (a..b).contains(&(range.end - 1))
    {
        let metrics = line.metrics();
        let width = (crate::ifc::line_ascent(metrics) + crate::ifc::line_descent(metrics)) * 0.25;
        let newline = parley::layout::Cluster::from_byte_index(layout, range.end - 1)
            .filter(|c| line.is_rtl() && c.is_hard_line_break());
        if let Some(x) = newline.and_then(|c| crate::float_wrap::cluster_x(&c)) {
            match pieces.iter_mut().find(|(l, _)| (*l - x).abs() < 0.05) {
                Some(piece) => piece.0 = x - width,
                None => pieces.insert(0, (x - width, x)),
            }
        } else {
            let x = crate::float_wrap::caret_box(
                layout,
                &Cursor::from_byte_index(layout, range.end - 1, Affinity::Downstream),
            )
            .x0 as f32;
            match pieces.iter_mut().find(|(l, r)| *l <= x && x <= *r) {
                Some(piece) => piece.1 = piece.1.max(x + width),
                None => pieces.push((x, x + width)),
            }
        }
    }
    for (l, r) in pieces {
        emit(l, r);
    }
}
