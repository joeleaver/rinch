//! Text position query utilities for Parley layouts.
//!
//! This module provides utilities for converting between byte offsets and
//! screen coordinates in text layouts, as well as querying glyph bounds.

use crate::node::RawNodeId;
use parley::Cursor;
use parley::layout::Affinity;
use peniko::Brush;
use rinch_core::dom::CaretAffinity;

mod caret;
mod hit;
mod lines;
mod selection;

pub use caret::*;
pub use hit::*;
pub use lines::*;
pub use selection::*;

/// Bounding box for a glyph cluster.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct GlyphBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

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

/// Find the byte offset closest to the given (x, y) position.
///
/// This is the inverse of `caret_position_for_offset_layout`. It finds which
/// character position is closest to the given screen coordinates.
///
/// # Arguments
/// * `layout` - The Parley text layout
/// * `x` - The horizontal coordinate
/// * `y` - The vertical coordinate
///
/// # Returns
/// The byte offset of the character closest to the position
pub fn byte_offset_from_position(layout: &parley::layout::Layout<Brush>, x: f32, y: f32) -> usize {
    Cursor::from_point(layout, x, y).index()
}

/// [`byte_offset_from_position`] for a caret: the answer is a grapheme
/// boundary of `text`, the text `layout` was built from (#1684). Parley
/// splits a glyph that draws several characters — an emoji ZWJ sequence, a
/// flag, a keycap, `❤️` — into one caret stop per character, so a click on the
/// glyph's middle would put the caret inside the cluster; it goes to whichever
/// of the cluster's two edges is nearer `x` instead.
pub fn grapheme_offset_from_position(
    layout: &parley::layout::Layout<Brush>,
    text: &str,
    x: f32,
    y: f32,
) -> usize {
    let offset = byte_offset_from_position(layout, x, y);
    snap_to_grapheme_boundary(layout, text, offset, x)
}

/// `offset` if it is a grapheme boundary of `text`, else whichever edge of
/// the cluster around it has its caret nearer `x` in `layout` (#1684).
pub fn snap_to_grapheme_boundary(
    layout: &parley::layout::Layout<Brush>,
    text: &str,
    offset: usize,
    x: f32,
) -> usize {
    if offset > text.len() || rinch_words::is_grapheme_boundary(text, offset) {
        return offset;
    }
    let before = rinch_words::prev_grapheme_boundary(text, offset);
    let after = rinch_words::next_grapheme_boundary(text, offset);
    let (bx, _) = caret_position_for_offset_layout(layout, before);
    let (ax, _) =
        caret_position_for_offset_layout_with_affinity(layout, after, CaretAffinity::Upstream);
    if (x - bx).abs() <= (x - ax).abs() {
        before
    } else {
        after
    }
}

/// Convert an IFC flat byte offset to a DOM cursor `(node_id, offset_within_node)`.
///
/// Searches `ranges` for the range containing `ifc_offset`.  When `ifc_offset`
/// falls exactly on a boundary between two ranges the **earlier** range is
/// preferred (cursor at end-of-node rather than start-of-next).
///
/// When `allow_br` is false, `<br>` ranges are deflected to the adjacent
/// text range (end of previous text, or start of next text).
/// When `allow_br` is true, `<br>` ranges are returned directly — use this
/// for vertical cursor movement where blank lines should be valid targets.
///
/// Returns `None` if `ranges` is empty.
pub fn ifc_offset_to_dom_cursor(
    ranges: &[crate::node::IfcTextRange],
    ifc_offset: usize,
    allow_br: bool,
) -> Option<(RawNodeId, usize)> {
    if ranges.is_empty() {
        return None;
    }

    // Try to find a range that contains the offset (inclusive start, exclusive end).
    // For boundary cases (offset == flat_end of one range == flat_start of the next),
    // prefer the earlier range so the cursor stays at "end of previous node".
    for (i, r) in ranges.iter().enumerate() {
        if ifc_offset >= r.flat_start && ifc_offset < r.flat_end {
            // Deflect <br> cursor to adjacent text (unless allow_br is set)
            if r.is_br && !allow_br {
                // Prefer end of previous text range
                for prev in ranges[..i].iter().rev() {
                    if !prev.is_br {
                        let local = prev.dom_text_len + prev.node_offset;
                        return Some((prev.node_id, local));
                    }
                }
                // No previous text — try start of next text range
                for next in &ranges[i + 1..] {
                    if !next.is_br {
                        return Some((next.node_id, next.node_offset));
                    }
                }
                // All ranges are <br> — return it as last resort
            }
            // A collapsed run or an expanded tab puts the flat and DOM
            // offsets out of step; the range's `offset_map` says where.
            let local = r.dom_for_flat(ifc_offset - r.flat_start);
            return Some((r.node_id, local + r.node_offset));
        }
    }

    // In a gap between two ranges: flat bytes no text node owns, an
    // element's bidi controls (#2588) or a `<wbr>`'s character. The cursor
    // stays at the end of the text before the gap, or failing that goes to
    // the start of the text after it — not to the paragraph's end.
    if ranges.iter().any(|r| r.flat_start > ifc_offset) {
        let usable = |r: &&crate::node::IfcTextRange| allow_br || !r.is_br;
        if let Some(prev) = ranges
            .iter()
            .filter(|r| r.flat_end <= ifc_offset)
            .rfind(usable)
        {
            return Some((prev.node_id, prev.dom_text_len + prev.node_offset));
        }
        if let Some(next) = ranges
            .iter()
            .filter(|r| r.flat_start > ifc_offset)
            .find(usable)
        {
            return Some((next.node_id, next.node_offset));
        }
    }

    // Offset is at or past the end — prefer last non-br range (unless allow_br)
    for r in ranges.iter().rev() {
        if allow_br || !r.is_br {
            let local = r.dom_text_len + r.node_offset;
            return Some((r.node_id, local));
        }
    }
    let last = ranges.last().unwrap();
    let local = last.dom_text_len + last.node_offset;
    Some((last.node_id, local))
}

/// Convert a DOM cursor `(node_id, offset_within_node)` to an IFC flat byte offset.
///
/// Returns `None` if no range maps the given `node_id`.
pub fn dom_cursor_to_ifc_offset(
    ranges: &[crate::node::IfcTextRange],
    node_id: RawNodeId,
    node_offset: usize,
) -> Option<usize> {
    for r in ranges {
        if r.node_id == node_id {
            let local = node_offset.saturating_sub(r.node_offset);
            return Some(r.flat_start + r.flat_for_dom(local));
        }
    }
    None
}
