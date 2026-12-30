//! Inline Formatting Context (IFC): Parley-based inline layout for text and inline elements.

use std::collections::HashMap;

use peniko::Brush;

use crate::RinchDocument;
use crate::computed_style::VerticalAlignValue;
use crate::float_wrap::FloatBands;
use crate::node::RawNodeId;
use crate::node::{
    DisplayMode, InlineFlowRole, InlineLayout, LayoutResult, Node, NodeContext, NodeKind,
};

mod anon_box_create;
mod anon_boxes;
mod atomic_measure;
mod atomic_root;
mod atomic_sizing;
mod baselines;
mod bidi;
mod build_inline_layout;
mod chrome_breaks;
mod containing_block;
mod css_lines;
mod edge_boxes;
mod ellipsis;
mod hanging;
mod ifc_text;
mod ifc_text_replay;
mod in_flow;
mod inline_block_measure;
mod inline_edges;
mod inline_marking;
mod inline_positions;
mod inline_spans;
mod inline_style;
mod leaf_shape;
mod line_break;
mod line_metrics;
mod logical_units;
mod min_content;
mod overflow_breaks;
mod paint_layouts;
mod paint_style;
mod percentage_resolve;
mod percentages;
mod seams;
mod setup;
mod signatures;
mod split_inlines;
mod substitutes;
mod tab_stops;
mod taffy_tree_check;
mod text_predicates;
mod tree_check;
mod vertical_align;
mod walk_inline;
mod width_keep;
mod wrap_queries;

pub(crate) use self::anon_boxes::*;
pub(crate) use self::atomic_sizing::*;
pub(crate) use self::baselines::*;
pub(crate) use self::bidi::*;
pub(crate) use self::chrome_breaks::*;
pub(crate) use self::containing_block::*;
use self::css_lines::*;
pub use self::edge_boxes::*;
pub use self::hanging::*;
pub(crate) use self::ifc_text::*;
pub(crate) use self::ifc_text_replay::*;
use self::inline_edges::InlineEdgeList;
pub(crate) use self::leaf_shape::*;
use self::line_break::*;
pub(crate) use self::line_metrics::*;
pub(crate) use self::logical_units::*;
use self::overflow_breaks::*;
pub(crate) use self::paint_style::*;
pub(crate) use self::seams::*;
pub(crate) use self::substitutes::*;
pub(crate) use self::tab_stops::*;
pub(crate) use self::text_predicates::*;
pub(crate) use self::width_keep::*;

/// What the post-layout tree-check sweep may fail on, and what it may not.
///
/// See [`RinchDocument::tree_check_verdict`], which is the only thing that
/// builds one.
#[derive(Debug, Default, Clone)]
pub struct TreeCheckVerdict {
    /// Violations the sweep fails on: every Taffy-tree line and every DOM-tree
    /// line. There is no waived arm any more — see `tree_check_verdict` for the
    /// one it had while #513 and then #591 were open, and for how to bring one
    /// back if a future open defect needs it.
    pub fatal: Vec<String>,
}
