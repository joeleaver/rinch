//! Where a caret is drawn, and the bounds of the glyph cluster at an offset:
//! in a node's text, and in a Parley layout.

use super::lines::caret_line_index;
use super::*;

/// Get the caret position for a byte offset in a specific node.
///
/// This is a wrapper that looks up the text layout for the given node
/// and calls the layout-based function.
///
/// # Arguments
/// * `doc` - The RinchDocument containing the node
/// * `node_id` - The node ID to query
/// * `byte_offset` - The UTF-8 byte offset in the text
///
/// # Returns
/// Some((x, y)) if the node has text layout, None otherwise
pub fn caret_position_for_offset(
    doc: &crate::dom_impl::RinchDocument,
    node_id: u64,
    byte_offset: usize,
) -> Option<(f32, f32)> {
    caret_position_for_offset_with_affinity(doc, node_id, byte_offset, CaretAffinity::Downstream)
}

/// [`caret_position_for_offset`] for a caret with `affinity` at a soft wrap
/// (#301): `Upstream` there is the end of the upper line.
pub fn caret_position_for_offset_with_affinity(
    doc: &crate::dom_impl::RinchDocument,
    node_id: u64,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<(f32, f32)> {
    // Its glyphs, shaped again if they were evicted.
    crate::text_residency::ensure_shaped(&doc.tree, node_id);
    let node = doc.tree.nodes.get(node_id)?;
    let at = |layout: &parley::layout::Layout<Brush>| {
        caret_position_for_offset_layout_with_affinity(layout, byte_offset, affinity)
    };

    // Check inline layout first (IFC root). `glyph_offset_at` is the same
    // lookup `paint::text::draw_text` moves glyphs by, so a caret inside a
    // relative span (#1425) lands where its glyph is drawn. A caret inside a
    // `<sub>`/`<sup>` is topped at its line, which grows to hold the moved
    // glyph (#1357).
    if let Some(ref inline_layout) = node.text_layout {
        let (x, y) = at(&inline_layout.layout);
        let (dx, dy) = inline_layout.glyph_offset_at(byte_offset);
        return Some((x + dx, y + dy));
    }

    // Check cached standalone text layout
    if let Some(ref layout) = node.cached_text_parley {
        return Some(at(layout));
    }

    // For block elements with a single text child (non-IFC case),
    // check the first text child's cached layout
    for &child_id in &node.children {
        if let Some(child) = doc.tree.nodes.get_live(child_id)
            && let Some(ref layout) = child.cached_text_parley
        {
            return Some(at(layout));
        }
    }

    None
}

/// The caret a text editor draws at `byte_offset` with `affinity`, as `(x,
/// top, height)` in the node's text coordinates: at
/// [`caret_position_for_offset_with_affinity`]'s x, over the content area of
/// the text beside it, moved as that text's glyphs are. Where no text is
/// beside it, the caret's line top, as tall as [`glyph_bounds_for_offset`]
/// there.
///
/// The content area is the **primary** font's of the element the text is
/// in (#3780): its ascent above the baseline parley placed the text's run
/// on, to its descent below, each rounded (`ComputedStyle::
/// normal_ascent_px`, `normal_descent_px`). Chrome 159 draws it so beside a glyph a fallback
/// face drew: in a 20px `<div>` of `"Rinch Axis Test", Inter`, `xy` (the
/// face has no `y`, so the `y` is Inter's) has its caret 3px below the line
/// top and 20 tall at every offset, where the `y` run's own font put it at
/// 0, 24 tall. Text with no element's metrics read (a pseudo-element's)
/// takes its run's font ([`caret_extent_for_offset_layout`]).
pub fn caret_box_for_offset_with_affinity(
    doc: &crate::dom_impl::RinchDocument,
    node_id: u64,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<(f32, f32, f32)> {
    let (x, y) = caret_position_for_offset_with_affinity(doc, node_id, byte_offset, affinity)?;
    let nodes = &doc.tree.nodes;
    let node = nodes.get(node_id)?;
    // The primary font of the element `text` (a text node or a `<br>`) is in.
    let primary_of = |text: RawNodeId, is_br: bool| {
        let text = nodes.get(text)?;
        let element = if is_br {
            text
        } else {
            nodes.get(text.parent?)?
        };
        element.computed_style.content_area_px()
    };
    let extent = match (&node.text_layout, &node.cached_text_parley) {
        // Moved as the glyphs it is measured from are (#1425): the text
        // before the caret, which a relative span may hold when the text
        // after it is not in it, or the reverse.
        (Some(inline), _) => {
            let primary = |byte: usize| {
                let range = inline
                    .text_ranges
                    .iter()
                    .find(|r| (r.flat_start..r.flat_end).contains(&byte))?;
                primary_of(range.node_id, range.is_br)
            };
            caret_extent_and_source(&inline.layout, byte_offset, affinity, &primary)
                .map(|(top, h, source)| (top + inline.glyph_offset_at(source).1, h))
        }
        // A text leaf's own layout: a text node's is its parent's text.
        (None, Some(layout)) => {
            let style = if node.is_text() {
                node.parent.and_then(|p| nodes.get(p))
            } else {
                Some(node)
            };
            let primary = |_: usize| style.and_then(|n| n.computed_style.content_area_px());
            caret_extent_and_source(layout, byte_offset, affinity, &primary)
                .map(|(top, h, _)| (top, h))
        }
        (None, None) => node.children.iter().find_map(|&child| {
            let layout = nodes.get_live(child)?.cached_text_parley.as_ref()?;
            let primary = |_: usize| node.computed_style.content_area_px();
            Some(
                caret_extent_and_source(layout, byte_offset, affinity, &primary)
                    .map(|(top, h, _)| (top, h)),
            )
        })?,
    };
    Some(match extent {
        Some((top, height)) => (x, top, height),
        None => {
            let height =
                glyph_bounds_for_offset(doc, node_id, byte_offset).map_or(18.0, |g| g.height);
            (x, y, height)
        }
    })
}

/// Get the glyph bounds for a byte offset in a specific node.
///
/// This is a wrapper that looks up the text layout for the given node
/// and calls the layout-based function.
///
/// # Arguments
/// * `doc` - The RinchDocument containing the node
/// * `node_id` - The node ID to query
/// * `byte_offset` - The UTF-8 byte offset in the text
///
/// # Returns
/// Some(GlyphBounds) if the node has text layout and offset is valid, None otherwise
pub fn glyph_bounds_for_offset(
    doc: &crate::dom_impl::RinchDocument,
    node_id: u64,
    byte_offset: usize,
) -> Option<GlyphBounds> {
    // Its glyphs, shaped again if they were evicted.
    crate::text_residency::ensure_shaped(&doc.tree, node_id);
    let node = doc.tree.nodes.get(node_id)?;

    // Check inline layout first (IFC root). A glyph `vertical-align` moved
    // (#724) is bounded by its own content area where parley drew it
    // (#1357), not by its line moved by the shift: the line already grew to
    // hold it, so that counted the shift twice.
    if let Some(ref inline_layout) = node.text_layout {
        let mut bounds = glyph_bounds_for_offset_layout(&inline_layout.layout, byte_offset)?;
        if inline_layout.vertical_align_shift_at(byte_offset) != 0.0 {
            let layout = &inline_layout.layout;
            let cursor = Cursor::from_byte_index(layout, byte_offset, Affinity::Downstream);
            let [upstream, downstream] = cursor.visual_clusters(layout);
            if let Some(cluster) = downstream.or(upstream)
                && let Some((top, bottom)) = crate::ifc::span_content_box(
                    layout,
                    &cluster.line(),
                    cluster.text_range().start,
                )
            {
                bounds.y = top;
                bounds.height = bottom - top;
            }
        }
        let (dx, dy) = inline_layout.glyph_offset_at(byte_offset);
        bounds.x += dx;
        bounds.y += dy;
        return Some(bounds);
    }

    // Check cached standalone text layout
    if let Some(ref layout) = node.cached_text_parley {
        return glyph_bounds_for_offset_layout(layout, byte_offset);
    }

    // For block elements with a single text child (non-IFC case),
    // check the first text child's cached layout
    for &child_id in &node.children {
        if let Some(child) = doc.tree.nodes.get_live(child_id)
            && let Some(ref layout) = child.cached_text_parley
        {
            return glyph_bounds_for_offset_layout(layout, byte_offset);
        }
    }

    None
}

/// Get the (x, y) position for a caret at the given byte offset in a layout.
///
/// Returns coordinates relative to the layout origin, where:
/// - x is the horizontal offset from the left edge
/// - y is the top of the line containing the offset
///
/// # Arguments
/// * `layout` - The Parley text layout
/// * `byte_offset` - The UTF-8 byte offset in the text
///
/// # Returns
/// A tuple (x, y) representing the caret position
pub fn caret_position_for_offset_layout(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
) -> (f32, f32) {
    caret_position_for_offset_layout_with_affinity(layout, byte_offset, CaretAffinity::Downstream)
}

/// [`caret_position_for_offset_layout`] for a caret with `affinity` at a soft
/// wrap (#301): Parley's own `Cursor` affinity, whose geometry puts an
/// `Upstream` caret at a soft line break at the end of the upper line.
pub fn caret_position_for_offset_layout_with_affinity(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> (f32, f32) {
    // The top of the line it is drawn on ([`crate::ifc::line_top`]). parley
    // 0.12's `Cursor::geometry` tops a caret at the line's content area,
    // which holds the strut — the block's own font, however small the text
    // at the caret — so a 16px run in a 32px block put it 8px above its line.
    let top = caret_line_index(layout, byte_offset, affinity)
        .and_then(|i| layout.get(i))
        .map(|line| crate::ifc::line_top(&line));
    if let Some(x) = line_boundary_caret(layout, byte_offset, affinity).and_then(boundary_x) {
        return (x, top.unwrap_or(0.0));
    }
    let affinity = match affinity {
        CaretAffinity::Downstream => Affinity::Downstream,
        CaretAffinity::Upstream => Affinity::Upstream,
    };
    let cursor = Cursor::from_byte_index(layout, byte_offset, affinity);
    let geom = crate::float_wrap::caret_box(layout, &cursor);
    (geom.x0 as f32, top.unwrap_or(geom.y0 as f32))
}

/// The vertical extent of the caret a text editor draws at `byte_offset`
/// with `affinity`, as `(top, height)` in `layout`'s coordinates: the content
/// area of the text it stands beside (`crate::ifc::span_content_box`: its
/// font's rounded ascent above the baseline its run was placed on, to its
/// rounded descent below), as Chrome draws a caret. On the caret's line
/// that is the text before it, as Chrome draws a caret at the end of a text
/// node, else the text after it (a line's start). On a line holding only a
/// hard break (an empty line of preformatted text) it is the break's font
/// around the line's baseline. `None` when the line holds no text at all
/// (an inline box alone on it).
pub fn caret_extent_for_offset_layout(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<(f32, f32)> {
    caret_extent_and_source(layout, byte_offset, affinity, &|_| None).map(|(top, h, _)| (top, h))
}

/// [`caret_extent_for_offset_layout`], with the layout byte of the text the
/// extent is measured from: what moves the caret with that text's glyphs (a
/// relative span, #1425). `primary` gives the rounded `(ascent, descent)` of
/// the primary font of the element holding a layout byte, which the caret
/// covers around its text's baseline in place of the run's font (#3780);
/// `None` takes the run's.
fn caret_extent_and_source(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
    affinity: CaretAffinity,
    primary: &dyn Fn(usize) -> Option<(f32, f32)>,
) -> Option<(f32, f32, usize)> {
    let index = caret_line_index(layout, byte_offset, affinity)?;
    let line = layout.get(index)?;
    // Only a cluster on the caret's own line: at a wrap, the text before
    // the caret is on the line above.
    let on_line =
        |byte: usize| cluster_holding(layout, byte).filter(|c| c.path().line_index() == index);
    let text = |byte: usize| on_line(byte).filter(|c| !c.is_hard_line_break());
    if let Some(cluster) = byte_offset
        .checked_sub(1)
        .and_then(text)
        .or_else(|| text(byte_offset))
    {
        let start = cluster.text_range().start;
        let (top, bottom) = match primary(start) {
            Some((ascent, descent)) => {
                let baseline = crate::ifc::span_baseline(layout, &line, start)?;
                (baseline - ascent, baseline + descent)
            }
            None => crate::ifc::span_content_box(layout, &line, start)?,
        };
        return Some((top, bottom - top, start));
    }
    // An empty line: the break's font around the line's baseline, as the
    // lines of text around it have theirs.
    let brk = on_line(byte_offset)?;
    let start = brk.text_range().start;
    let run = brk.run();
    let (ascent, descent) = primary(start).unwrap_or_else(|| {
        let m = run.font_metrics();
        (m.ascent.round(), m.descent.round())
    });
    let baseline = line.metrics().baseline;
    Some((baseline - ascent, ascent + descent, start))
}

/// The caret's x at `byte` with `affinity`, as
/// [`caret_position_for_offset_layout_with_affinity`] draws it: Parley's
/// `Cursor` geometry, but for a caret at a line boundary
/// ([`line_boundary_caret`]) the edge of the cluster on its side.
pub(super) fn caret_x(
    layout: &parley::layout::Layout<Brush>,
    byte: usize,
    affinity: Affinity,
) -> f32 {
    let ours = match affinity {
        Affinity::Downstream => CaretAffinity::Downstream,
        Affinity::Upstream => CaretAffinity::Upstream,
    };
    line_boundary_caret(layout, byte, ours)
        .and_then(boundary_x)
        .unwrap_or_else(|| {
            crate::float_wrap::caret_box(layout, &Cursor::from_byte_index(layout, byte, affinity))
                .x0 as f32
        })
}

/// The cluster holding `byte`, found line by line. Parley's own lookup
/// (`Cluster::from_byte_index`) binary-searches the lines by their byte
/// ranges, which a line holding nothing but an inline box (an image alone
/// on its line) leaves out of order, and its `Cursor` takes the line's end
/// from its last *item*, which an inline box at the line's edge (an image,
/// a padded element's edge box) is.
fn cluster_holding(
    layout: &parley::layout::Layout<Brush>,
    byte: usize,
) -> Option<parley::layout::Cluster<'_, Brush>> {
    layout
        .lines()
        .filter(|line| line.text_range().contains(&byte))
        .flat_map(|line| line.runs().collect::<Vec<_>>())
        .find(|run| run.text_range().contains(&byte))?
        .clusters()
        .find(|c| c.text_range().contains(&byte))
}

/// The cluster a caret at `byte` is drawn against when `byte` is where one
/// line of left-to-right text ends and the next begins, and whether on its
/// trailing edge: the end of the upper line (`Upstream`, the last cluster
/// before `byte`'s trailing edge) or the start of the lower one
/// (`Downstream`, the leading edge of the cluster at `byte`). After a hard
/// break both are the lower line's start, which Parley already answers
/// (`None`), as it does anywhere that is not a line boundary.
///
/// An inline box has no bytes, so at a line boundary next to one Parley's
/// caret took the wrong line (#1711, #1903): beside a line that ends with a
/// padded element's closing edge box, the downstream caret at the next
/// line's first character was drawn at that line's end, because the line's
/// last item is the box and not the cluster before `byte`; and before an
/// image alone on its line, the upstream caret at the end of the text
/// before it was drawn at the start of the text after it.
pub(super) fn line_boundary_caret(
    layout: &parley::layout::Layout<Brush>,
    byte: usize,
    affinity: CaretAffinity,
) -> Option<(parley::layout::Cluster<'_, Brush>, bool)> {
    let at = cluster_holding(layout, byte)?;
    let before = cluster_holding(layout, byte.checked_sub(1)?)?;
    if before.path().line_index() == at.path().line_index()
        || before.is_rtl()
        || at.is_rtl()
        || before.is_hard_line_break()
    {
        return None;
    }
    Some(match affinity {
        CaretAffinity::Upstream => (before, true),
        CaretAffinity::Downstream => (at, false),
    })
}

/// The x of [`line_boundary_caret`]'s answer: the cluster's left edge
/// (left-to-right text only), past its advance on its trailing edge.
fn boundary_x((cluster, trailing): (parley::layout::Cluster<'_, Brush>, bool)) -> Option<f32> {
    let x = crate::float_wrap::cluster_x(&cluster)?;
    Some(if trailing { x + cluster.advance() } else { x })
}

/// Get the bounding box for the glyph cluster containing the given byte offset in a layout.
///
/// Returns None if the offset is out of bounds or layout is empty.
///
/// # Arguments
/// * `layout` - The Parley text layout
/// * `byte_offset` - The UTF-8 byte offset in the text
///
/// # Returns
/// An optional `GlyphBounds` representing the cluster's bounding box
pub fn glyph_bounds_for_offset_layout(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
) -> Option<GlyphBounds> {
    // Use downstream cursor to get geometry of the cluster at this offset
    let cursor = Cursor::from_byte_index(layout, byte_offset, Affinity::Downstream);
    let [upstream, downstream] = cursor.visual_clusters(layout);

    // Try to get the downstream (right) cluster first, then upstream
    let cluster = downstream.or(upstream)?;

    let line = cluster.line();
    // The line box's top, as the caret has it (`Cursor::geometry`) — the
    // content area's, under a line-height smaller than it — not
    // `baseline - ascent`, which is one half-leading lower (#1008).
    let line_y = crate::ifc::line_top(&line);

    // Use the cluster's advance for width
    let advance = cluster.advance();

    // The cluster's own left edge. Not the caret at `byte_offset`: an inline
    // box has no bytes, so the box and the text after it share that byte,
    // and the caret there is drawn before the box (#1104), where the
    // character after it is not (#2575). Right-to-left text keeps the
    // caret's x.
    let x = cluster_holding(layout, byte_offset)
        .filter(|c| !c.is_rtl())
        .and_then(|c| crate::float_wrap::cluster_x(&c))
        .unwrap_or_else(|| crate::float_wrap::caret_box(layout, &cursor).x0 as f32);

    Some(GlyphBounds {
        x,
        y: line_y,
        width: advance,
        height: crate::ifc::line_bottom(&line) - crate::ifc::line_top(&line),
    })
}

/// The caret beside the inline box `box_id` in `layout`, as `(x, y, height)`
/// layout-local: on the box's left edge, or its right edge when `after`, at the
/// top of the box's line and one line high — the line box a text caret on that
/// line is drawn in ([`glyph_bounds_for_offset_layout`]). `None` when no line
/// holds the box.
///
/// An inline box occupies no bytes of the layout's text, so no byte offset can
/// say which side of it a caret is on (#1104). "After" is the box's logical
/// end: its right edge in left-to-right text, its left edge in a
/// right-to-left run (#1835): the side the box's own resolved bidi level
/// (`PositionedInlineBox::is_rtl`, the level its line was reordered by) puts
/// what follows it on, so the caret and the drawn box cannot disagree (#2542).
pub fn inline_box_caret(
    layout: &parley::layout::Layout<Brush>,
    box_id: u64,
    after: bool,
) -> Option<(f32, f32, f32)> {
    for line in layout.lines() {
        for item in line.items() {
            if let parley::layout::PositionedLayoutItem::InlineBox(b) = item
                && b.id == box_id
            {
                let right = after != b.is_rtl();
                let x = if right { b.x + b.width } else { b.x };
                return Some((
                    x,
                    crate::ifc::line_top(&line),
                    crate::ifc::line_bottom(&line) - crate::ifc::line_top(&line),
                ));
            }
        }
    }
    None
}

/// [`inline_box_caret`] at the start of inline element `element`, or at its
/// `end`, `ltr` by its own `direction`: beside the edge box that stands there.
///
/// An element's edge boxes are on its physical sides (#3870), so where its
/// text runs against its `direction` its end is at the box of its *start*
/// edge: a left-to-right link in Hebrew text ends at its left edge, where the
/// next character typed is drawn. The box's bidi level says which way the
/// line runs there ([`parley::InlineEdges`]). `None` where that side has no
/// box on the line.
pub(crate) fn edge_caret(
    layout: &parley::layout::Layout<Brush>,
    element: u64,
    end: bool,
    after: bool,
    ltr: bool,
) -> Option<(f32, f32, f32)> {
    let find = |line: &parley::layout::Line<'_, Brush>, end: bool| {
        let id = crate::ifc::edge_box_id(element, end);
        line.items().find_map(|item| match item {
            parley::layout::PositionedLayoutItem::InlineBox(b) if b.id == id => Some(b),
            _ => None,
        })
    };
    layout.lines().find_map(|line| {
        let own = find(&line, end)?;
        let rtl = own.is_rtl();
        let there = if rtl == ltr { find(&line, !end)? } else { own };
        let x = if after != rtl {
            there.x + there.width
        } else {
            there.x
        };
        let top = crate::ifc::line_top(&line);
        Some((x, top, crate::ifc::line_bottom(&line) - top))
    })
}
