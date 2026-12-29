//! Inline elements' outlines (#2973), drawn round their fragments' border boxes.

use peniko::Fill;
use peniko::kurbo::{Affine, Rect};

use super::backgrounds::span_box_rects;
use super::layered::InlineScope;
use crate::node::{Node, NodeTree, RawNodeId};
use crate::paint::painter::Painter;

/// The inline elements of these lines that draw an outline (#2973), and the
/// inline elements whose fragments join an outline round an ancestor
/// (#3838), each as a span over its bytes with its padding, as its style is
/// now: an outline is drawn round its fragments' border boxes, which are a
/// background's. A focus ring is a restyle, which re-shapes nothing, so these
/// are found at paint rather than recorded with the lines' background spans.
pub(super) struct OutlineSpans {
    /// The outlined elements ([`element_span`]). A split inline (#513, whose
    /// blocks are boxes of their own) is left out, and so is a hidden one,
    /// which draws no outline.
    pub(super) owners: Vec<crate::node::InlineBackgroundSpan>,
    /// The elements of these lines with a paint layer of their own
    /// ([`adds_own_outline_rects`]) that some outlined element holds: each
    /// one's fragments, moved by its relative offset, are part of the
    /// outline round every outlined element it is in (#3838), hidden or not
    /// (Chrome 159 rings a `visibility: hidden` relative span's moved box
    /// as it rings a visible one's, #3851).
    pub(super) layers: Vec<crate::node::InlineBackgroundSpan>,
}

/// Whether inline element `node` has a paint layer of its own, so that the
/// outline of an inline element holding it takes in its fragments (#3838):
/// a `position: relative` or `sticky` one, or a static one that is a
/// stacking context (an `opacity`, a `filter`, a mask). Chrome 159 adds a
/// layered descendant's own outline rects to its ancestor's (Blink's
/// `AddOutlineRectsForDescendant`): its fragments, where it draws them, each
/// its own font's content area grown by its padding and border. A
/// descendant without a layer adds nothing, as its ancestor's fragments are
/// its line boxes: `a<span style="font-size: 40px">b</span>` is ringed round
/// the outer element's own font box, `a<span style="position: relative;
/// font-size: 40px">b</span>` round that and the 40px one's too.
fn adds_own_outline_rects(node: &Node) -> bool {
    node.is_flowed_inline_element()
        && !node.is_split_inline()
        && (super::layered::paints_in_own_entry(node)
            || node.box_position() == crate::computed_style::PositionValue::Sticky)
}

/// [`OutlineSpans`] of these lines. Called only once some inline element has
/// had an outline
/// ([`PaintFeatures::inline_outlines`](crate::PaintFeatures::inline_outlines)).
pub(super) fn inline_outline_spans<'a>(
    get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
    inline_layout: &crate::node::InlineLayout,
) -> OutlineSpans {
    let elements = || {
        inline_layout
            .child_positions
            .iter()
            .filter_map(|&(id, _)| get(id))
            .filter(|n| n.is_element() && n.display_mode == crate::node::DisplayMode::Inline)
    };
    let owners: Vec<crate::node::InlineBackgroundSpan> = elements()
        .filter(|n| {
            !n.is_split_inline()
                && !super::is_hidden(n)
                && crate::ifc::has_outline(&n.computed_style)
        })
        .filter_map(|n| element_span(get, inline_layout, n))
        .collect();
    if owners.is_empty() {
        return OutlineSpans {
            owners,
            layers: Vec::new(),
        };
    }
    let layers = elements()
        .filter(|n| adds_own_outline_rects(n))
        .filter(|n| owners.iter().any(|o| is_inside(get, n.id, o.owner)))
        .filter_map(|n| element_span(get, inline_layout, n))
        .collect();
    OutlineSpans { owners, layers }
}

/// Inline element `el` as a span over its bytes with its padding, as its
/// style is now, or `None` when it holds no bytes.
///
/// Its bytes are those of its text and the places of its atomic inlines, so
/// a link holding only an `<img>`, an `<svg>` or an inline-block icon is
/// outlined round it (review of #2986). An element holding neither (an
/// empty `<a>`) is left out.
fn element_span<'a>(
    get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
    inline_layout: &crate::node::InlineLayout,
    el: &Node,
) -> Option<crate::node::InlineBackgroundSpan> {
    // Its bytes: those of every text node under it, and the place of every
    // atomic inline under it (an `<img>`, an `<svg>`, an inline-block icon),
    // whose box holds no text (review of #2986).
    let mut range: Option<(usize, usize)> = None;
    let mut take = |a: usize, b: usize| {
        let (x, y) = range.unwrap_or((a, b));
        range = Some((x.min(a), y.max(b)));
    };
    for r in &inline_layout.text_ranges {
        if is_inside(get, r.node_id, el.id) {
            take(r.flat_start, r.flat_end);
        }
    }
    // An evicted layout holds no inline box (`text_residency`), so its
    // glyphs are not needed to say so.
    if inline_layout.layout.inline_box_count() > 0 {
        for b in inline_layout.layout.inline_boxes() {
            if !crate::ifc::is_edge_box(b.id) && is_inside(get, b.id as RawNodeId, el.id) {
                take(b.index, b.index);
            }
        }
    }
    let (start, end) = range?;
    let cs = &el.computed_style;
    Some(crate::node::InlineBackgroundSpan {
        owner: el.id,
        start,
        end,
        color: peniko::Color::TRANSPARENT,
        padding_left: cs.padding_left.to_px(),
        padding_right: cs.padding_right.to_px(),
        padding_top: cs.padding_top.to_px(),
        padding_bottom: cs.padding_bottom.to_px(),
        border_radius: cs.border_radius_top_left.to_px(),
    })
}

/// Whether node `id` is under element `owner` (not `owner` itself).
fn is_inside<'a>(
    get: impl Fn(RawNodeId) -> Option<&'a Node>,
    id: RawNodeId,
    owner: RawNodeId,
) -> bool {
    let mut up = get(id).and_then(|n| n.parent);
    for _ in 0..256 {
        match up {
            Some(p) if p == owner => return true,
            Some(p) => up = get(p).and_then(|n| n.parent),
            None => return false,
        }
    }
    false
}

/// Each outline [`paint_inline_outlines`] draws, as `(owner, fragment border
/// boxes)`, in device px relative to the IFC root's content origin, for the
/// elements `scope` shows: its fragments, each its own font's content area
/// (#3790), the fragments of every element with a paint layer of its own
/// under it, where that element draws them (a `position: relative` one
/// moved by its offset, #3838; [`OutlineSpans::layers`]), and the border box
/// of every atomic inline under it, which may stand above or below that
/// (Chrome 158 outlines the union of the box and the element's own font box,
/// review of #2986, also where the box is alone in the element;
/// [`atomic_border_boxes`]).
///
/// The fragments are found in the glyphs. An evicted layout has none
/// (`text_residency`), and only paint shapes it again, so for one the walks
/// that measure outline ink without painting (the clip proof, damage ink)
/// get [`crate::paint::evicted_ink::outline_reach`] instead: one rect per element that holds
/// every fragment it could have. Paint itself reads a root only through
/// `ensure_drawn`, so it always draws the fragments.
pub(in crate::paint) fn inline_outline_fragments<'a>(
    get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
    inline_layout: &crate::node::InlineLayout,
    scale: f64,
    window: Option<(usize, usize)>,
    mut shows: impl FnMut(RawNodeId) -> bool,
) -> Vec<(RawNodeId, Vec<Rect>)> {
    let spans = inline_outline_spans(get, inline_layout);
    if !spans.owners.is_empty() && !inline_layout.layout.is_resident() {
        return spans
            .owners
            .iter()
            .filter(|span| shows(span.owner))
            .filter_map(|span| {
                let layers = spans
                    .layers
                    .iter()
                    .filter(|l| is_inside(get, l.owner, span.owner));
                let rect = crate::paint::evicted_ink::outline_reach(
                    get,
                    inline_layout,
                    span,
                    layers,
                    scale,
                )?;
                Some((span.owner, vec![rect]))
            })
            .collect();
    }
    let mut out: Vec<(RawNodeId, Vec<Rect>)> = Vec::new();
    span_box_rects(
        get,
        inline_layout,
        &spans.owners,
        false,
        scale,
        window,
        |frag| {
            let owner = frag.span.owner;
            if !shows(owner) {
                return;
            }
            match out.last_mut() {
                Some((o, rects)) if *o == owner => rects.push(frag.rect),
                _ => out.push((owner, vec![frag.rect])),
            }
        },
    );
    if !spans.layers.is_empty() {
        // Each layered element's fragments, where it draws them (#3838),
        // joined to the outline of every outlined element it is in.
        let mut layered: Vec<(RawNodeId, Rect)> = Vec::new();
        span_box_rects(
            get,
            inline_layout,
            &spans.layers,
            false,
            scale,
            window,
            |frag| {
                layered.push((frag.span.owner, frag.rect));
            },
        );
        for (owner, rects) in &mut out {
            rects.extend(
                layered
                    .iter()
                    .filter(|(l, _)| is_inside(get, *l, *owner))
                    .map(|&(_, r)| r),
            );
        }
    }
    if inline_layout.layout.inline_box_count() > 0 {
        for (owner, rects) in &mut out {
            rects.extend(atomic_border_boxes(
                get,
                inline_layout,
                *owner,
                scale,
                window,
            ));
        }
    }
    out
}

/// The border box of each atomic inline under `owner` (an `<img>`, an
/// `<svg>`, an inline-block) on the lines `window` covers, snapped as a
/// fragment is, in device px relative to the IFC root's content origin. The
/// line's box is the atomic's margin box on the block axis and its border
/// box on the inline axis (`ifc::atomic_vertical_margins`, #1405), moved by
/// the relative inline elements around it as `write_inline_positions` moves
/// the box itself.
fn atomic_border_boxes<'a>(
    get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
    inline_layout: &crate::node::InlineLayout,
    owner: RawNodeId,
    scale: f64,
    window: Option<(usize, usize)>,
) -> Vec<Rect> {
    let snap = |v: f64| crate::paint::pixel_snap::snap_edge(v * scale);
    // Each atomic's byte (where it stands in the text), by its id: a
    // positioned box does not carry it.
    let bytes: std::collections::HashMap<u64, usize> = inline_layout
        .layout
        .inline_boxes()
        .filter(|b| !crate::ifc::is_edge_box(b.id) && is_inside(get, b.id as RawNodeId, owner))
        .map(|b| (b.id, b.index))
        .collect();
    let mut out = Vec::new();
    if bytes.is_empty() {
        return out;
    }
    for line in inline_layout.layout.lines() {
        for item in line.items() {
            let parley::layout::PositionedLayoutItem::InlineBox(b) = item else {
                continue;
            };
            let Some(&byte) = bytes.get(&b.id) else {
                continue;
            };
            if !super::layered::touches(window, byte, byte) {
                continue;
            }
            let Some(node) = get(b.id as RawNodeId) else {
                continue;
            };
            let (top, bottom) = crate::ifc::atomic_vertical_margins(&node.computed_style);
            // Moved where it is drawn: by its own offset (#3956) and that of
            // every relative inline element around it, its own nearest one
            // included, not only `owner`'s (#3829; Chrome 159 rings an inline-block in a
            // `left: 20px; top: 30px` span inside a `top: 10px` one 40px
            // below where the line put it).
            let (dx, dy) = inline_layout.inline_box_relative_offset(b.id, get);
            let (x0, y0) = ((b.x + dx) as f64, (b.y + top + dy) as f64);
            let (x1, y1) = (x0 + b.width as f64, (b.y + b.height - bottom + dy) as f64);
            out.push(Rect::new(snap(x0), snap(y0), snap(x1), snap(y1.max(y0))));
        }
    }
    out
}

/// The outlines of the inline elements of these lines (#2973), round their
/// fragments as Chrome 158 draws them: a fragment whose outline meets no
/// other's is outlined on its own, as a box is (any style); fragments whose
/// outlines meet — lines close enough that the bands touch or overlap — are
/// outlined as one shape, the band round the union of the fragments grown by
/// `outline-offset`, with the gaps between them inside it
/// ([`outline_union_ring`]). Drawn after the lines' text and boxes.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_inline_outlines(
    tree: &NodeTree,
    painter: &mut dyn Painter,
    scale: f64,
    parent_x: f64,
    parent_y: f64,
    inline_layout: &crate::node::InlineLayout,
    css_transform: Affine,
    scope: InlineScope<'_>,
) {
    let get = |id| tree.get(id);
    let outlines = inline_outline_fragments(get, inline_layout, scale, scope.window(), |id| {
        scope.shows(tree, id)
    });
    let transform = css_transform * Affine::translate((parent_x, parent_y));
    for (owner, rects) in outlines {
        let Some(node) = tree.get(owner) else {
            continue;
        };
        let cs = &node.computed_style;
        let Some(color) = cs.outline_color else {
            continue;
        };
        let reach = (cs.outline_offset + cs.outline_width) as f64 * scale;
        for group in outline_groups(&rects, reach) {
            if let [r] = group.as_slice() {
                crate::paint::borders::paint_outline(
                    painter,
                    node,
                    scale,
                    r.x0,
                    r.y0,
                    r.width(),
                    r.height(),
                    crate::paint::radii::BorderRadii::ZERO,
                    transform,
                );
            } else if let Some(ring) = outline_union_ring(
                &group,
                cs.outline_offset as f64 * scale,
                cs.outline_width as f64 * scale,
            ) {
                painter.fill_color(Fill::NonZero, transform, color, &ring.into());
            }
        }
    }
}

/// `rects` split into the groups whose outlines meet: two fragments are in
/// one group when their boxes grown by `reach` (the outline's offset and
/// width) touch or overlap, directly or through others.
fn outline_groups(rects: &[Rect], reach: f64) -> Vec<Vec<Rect>> {
    let grown: Vec<Rect> = rects.iter().map(|r| r.inflate(reach, reach)).collect();
    let meet = |a: &Rect, b: &Rect| a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1;
    let mut group: Vec<usize> = (0..rects.len()).collect();
    fn find(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for i in 0..rects.len() {
        for j in i + 1..rects.len() {
            if meet(&grown[i], &grown[j]) {
                let (a, b) = (find(&mut group, i), find(&mut group, j));
                group[a] = b;
            }
        }
    }
    let mut out: Vec<(usize, Vec<Rect>)> = Vec::new();
    for (i, r) in rects.iter().enumerate() {
        let g = find(&mut group, i);
        match out.iter_mut().find(|(k, _)| *k == g) {
            Some((_, v)) => v.push(*r),
            None => out.push((g, vec![*r])),
        }
    }
    out.into_iter().map(|(_, v)| v).collect()
}

/// The band an outline `width` wide draws round fragments `rects` grown by
/// `offset`, taken as one shape (#2973): the union `O` of the rects grown by
/// `offset + width`, less `O` shrunk by `width` — so a gap between two
/// fragments that the outer union closes is inside the shape and drawn
/// over by nothing, as Chrome 158 draws two lines' fragments whose outlines
/// meet (one band round both, none between them). As rectangles on the grid
/// of the shapes' edges, one path. `None` when it is empty.
fn outline_union_ring(rects: &[Rect], offset: f64, width: f64) -> Option<peniko::kurbo::BezPath> {
    use peniko::kurbo::{BezPath, Shape};
    const EPS: f64 = 1e-6;
    let outer: Vec<Rect> = rects
        .iter()
        .map(|r| r.inflate(offset + width, offset + width))
        .filter(|r| r.width() > 0.0 && r.height() > 0.0)
        .collect();
    if outer.is_empty() || width <= 0.0 {
        return None;
    }
    let sorted = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < EPS);
        v
    };
    // The grid of `O`'s own edges, and whether each of its cells is in `O`.
    let ox = sorted(outer.iter().flat_map(|r| [r.x0, r.x1]).collect());
    let oy = sorted(outer.iter().flat_map(|r| [r.y0, r.y1]).collect());
    let in_outer = |x: f64, y: f64| {
        outer
            .iter()
            .any(|r| x > r.x0 && x < r.x1 && y > r.y0 && y < r.y1)
    };
    let o_cell: Vec<Vec<bool>> = (0..oy.len().saturating_sub(1))
        .map(|j| {
            (0..ox.len().saturating_sub(1))
                .map(|i| in_outer((ox[i] + ox[i + 1]) / 2.0, (oy[j] + oy[j + 1]) / 2.0))
                .collect()
        })
        .collect();
    // Whether the square `width` round a point is inside `O`: every cell of
    // `O`'s grid that the square overlaps is in `O`.
    let square_inside = |x: f64, y: f64| {
        let (x0, x1, y0, y1) = (x - width, x + width, y - width, y + width);
        if x0 < ox[0] - EPS || x1 > ox[ox.len() - 1] + EPS {
            return false;
        }
        if y0 < oy[0] - EPS || y1 > oy[oy.len() - 1] + EPS {
            return false;
        }
        for j in 0..oy.len() - 1 {
            if oy[j + 1] <= y0 + EPS || oy[j] >= y1 - EPS {
                continue;
            }
            for i in 0..ox.len() - 1 {
                if ox[i + 1] <= x0 + EPS || ox[i] >= x1 - EPS {
                    continue;
                }
                if !o_cell[j][i] {
                    return false;
                }
            }
        }
        true
    };
    // The ring's grid: `O`'s edges and the same moved in by `width`, where
    // the shrunk shape's edges are.
    let gx = sorted(ox.iter().flat_map(|&x| [x, x - width, x + width]).collect());
    let gy = sorted(oy.iter().flat_map(|&y| [y, y - width, y + width]).collect());
    let mut path = BezPath::new();
    for j in 0..gy.len().saturating_sub(1) {
        let my = (gy[j] + gy[j + 1]) / 2.0;
        let mut run: Option<f64> = None;
        for i in 0..gx.len() {
            let ring = i + 1 < gx.len() && {
                let mx = (gx[i] + gx[i + 1]) / 2.0;
                in_outer(mx, my) && !square_inside(mx, my)
            };
            match (ring, run) {
                (true, None) => run = Some(gx[i]),
                (false, Some(x0)) => {
                    path.extend(Rect::new(x0, gy[j], gx[i], gy[j + 1]).path_elements(0.1));
                    run = None;
                }
                _ => {}
            }
        }
    }
    (!path.elements().is_empty()).then_some(path)
}
