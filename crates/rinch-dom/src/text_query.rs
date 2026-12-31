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
mod dom_cursor;
mod edge_caret;
mod hit;
mod inline;
mod lines;
mod own_content;
mod selection;
mod selection_pieces;

pub use caret::{
    caret_box_for_offset_with_affinity, caret_extent_for_offset_layout, caret_position_for_offset,
    caret_position_for_offset_layout, caret_position_for_offset_layout_with_affinity,
    caret_position_for_offset_with_affinity, glyph_bounds_for_offset,
    glyph_bounds_for_offset_layout, inline_box_caret, inline_box_caret_in_inline,
};
pub use dom_cursor::{dom_cursor_to_ifc_offset, ifc_offset_to_dom_cursor};
pub(crate) use edge_caret::edge_caret;
pub use hit::{
    byte_offset_from_position, cluster_range_at_point, glyph_cluster_at_point,
    grapheme_offset_from_position, inline_box_at_point, snap_to_grapheme_boundary,
};
pub use inline::{
    cluster_range_in_inline, glyph_cluster_in_inline, grapheme_offset_in_inline,
    inline_box_in_inline, is_text_leaf, layered_span_boxes, text_leaf_text, unmoved_point,
};
pub use lines::{
    LineOf, VisualLineEdges, caret_on_line, line_box_for_offset, line_index_of, visual_line_edges,
    visual_line_edges_for_node, visual_line_range, visual_line_range_for_node,
};
pub use own_content::{own_content_at, own_content_rects};
pub(crate) use selection::{
    ImageRows, covered_rects_for_inline, field_selection_rects, leaf_content_area,
    selected_image_stretch, selection_rects_for_leaf, selection_rects_with_boxes_for_leaf,
    text_selection_rects_for_inline,
};
pub use selection::{
    selection_rects_for_inline, selection_rects_for_layout, selection_rects_with_boxes,
    selection_rects_with_boxes_for_inline,
};

/// Bounding box for a glyph cluster.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct GlyphBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
