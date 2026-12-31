//! Node tree data structures for rinch-dom.
//!
//! The types live in one child module per responsibility, and every public or
//! crate-visible item is re-exported here, so `crate::node::Node` and the other
//! paths are unchanged:
//!
//! | Module | Holds |
//! |---|---|
//! | `payload` | `StyloData`, `DirtyFlags`, `NodeKind`, `ElementData`, `TextData`, `LayoutResult` |
//! | `taffy_context` | `NodeContext` (and its boxed payloads), `TextMeasure`, `dom_node_of` |
//! | `display` | `DisplayMode`, `InlineFlowRole`, the per-tag display defaults |
//! | `inline_spans` | `IfcTextRange` and the background, spelling, decoration, `vertical-align`, relative, ellipsis and out-of-flow spans |
//! | `inline_layout` | `InlineLayout` and its line and painted-text queries |
//! | `inline_shift` | `InlineLayout`'s relative and `vertical-align` shifts |
//! | `inline_measure` | `InlineLayout`'s content widths, `measured_width_of`, `unbroken_min_content` |
//! | `attributes` | `Attributes`, an element's interned attribute pairs |
//! | `node_struct` | the `Node` struct |
//! | `node_ctor` | `Node`'s constructors, attribute writes and the id / selection-mark accessors |
//! | `node_queries` | what kind of box a `Node` is, its tag, its inline-flow role |
//! | `node_box_queries` | stacking, transforms, scrolling, clipping and containing blocks |
//! | `cold` | the out-of-line state few nodes hold (form caches, rare layout) |
//! | `taffy_style` | the `display: contents` and `<body>` Taffy styles |
//! | `ifc_measure` | `IfcRootMeasures`, `IfcMeasure`, `LineBaselines` |
//! | `tree` | the `NodeTree` struct; its field groups each live in a `tree/` child module (`invalidation`, `damage`, `paint_features`, `ifc`, `atomic`, `blocks`, `out_of_flow`, `scroll`, `interaction`, `animations`, `images`, `counts`) |
//! | `tree_core` | `NodeTree::new` and node lookup |
//! | `tree_scroll` | the scroll lock, offsets, smooth-scroll requests |
//! | `tree_dirty` | marking dirty and paint-dirty work, dropping IFC measures |
//! | `tree_paint_dirty` | `NodeTree::consume_paint_dirty` |
//! | `tree_remove` | `NodeTree::remove_subtree` |
//! | `form_state` | `disabled`, `required`, `read-only` and placeholder state |
//! | `painted` | `PaintedState` and device-pixel snapping |

use std::cell::Cell;

mod attr_value;
mod attributes;
mod child_list;
mod cold;
mod display;
mod focus_ring;
mod form_state;
mod ifc_measure;
mod inline_layout;
mod inline_measure;
mod inline_shift;
mod inline_spans;
mod layout_tree;
mod leaf_lines;
mod node_box_queries;
mod node_ctor;
mod node_queries;
mod node_struct;
mod painted;
mod payload;
mod taffy_context;
mod taffy_style;
mod tree;
mod tree_core;
mod tree_dirty;
mod tree_paint_dirty;
mod tree_remove;
mod tree_scroll;

pub use attributes::Attributes;
pub use child_list::ChildList;
pub(crate) use child_list::LastRemoved;
pub use display::{DisplayMode, InlineFlowRole, is_atomic_at_display_inline};
pub(crate) use focus_ring::editable_by_style;
pub use focus_ring::{matches_focus_visible, rings_on_any_focus, rings_unforced};
pub use form_state::{
    click_handler_from, click_is_blocked, click_is_kept_from, effective_tabindex,
    first_legend_child, live_click_handler, node_blocks_click, node_is_disabled,
    node_is_disabled_in_tree, node_is_optional, node_is_placeholder_shown, node_is_read_only,
    node_is_read_write, node_is_required, node_tabindex, tag_is_disableable, tag_is_focusable,
    tag_is_readonly_capable, tag_supports_required,
};
pub use ifc_measure::{IfcMeasure, IfcRootMeasures};
pub use inline_layout::InlineLayout;
pub use inline_spans::{
    EllipsisCut, EllipsisMark, IfcTextRange, InlineBackgroundSpan, InlineDecorationSpan,
    InlineRelativeSpan, InlineVerticalAlignSpan, SpellingMarks,
};
pub(crate) use layout_tree::LayoutBox;
pub(crate) use layout_tree::LeafFacts;
pub use layout_tree::{LayoutBoxId, LayoutBoxKind, LayoutTree, OverrideSource};
pub use leaf_lines::LeafLines;
pub use node_struct::Node;
pub(crate) use painted::PaintedEffects;
pub use painted::{PaintedState, PaintedTransform, ReachApart, SubtreeReach, snap_to_device};
pub use payload::{DirtyFlags, ElementData, LayoutResult, NodeKind, StyloData, TextData};
pub use taffy_context::{
    ContentSizing, FormControlMeasure, ImageMeasure, NodeContext, ReplacedMeasure, TextMeasure,
    dom_node_of,
};
#[cfg(test)]
pub(crate) use tree::DeclarationBlocks;
pub use tree::{
    A11yChanges, Animations, AtomicInlineCaches, BlockStructure, ElementCounts, IfcState,
    Interaction, Invalidation, NodeTree, OutOfFlowState, PaintDamage, PaintFeatures, PendingImages,
    RootScrollStyle, ScrollState, SnapEventKind, SnapEventRecord, SnapRecord,
};
pub use tree_scroll::SmoothScrollRequest;

pub(crate) use ifc_measure::LineBaselines;
pub(crate) use inline_measure::{measured_width_of, unbroken_min_content};
pub(crate) use inline_spans::OutOfFlowMark;
pub(crate) use node_struct::{GeneratedBox, InputLineMetrics};
pub(crate) use painted::unrounded_rect;
pub(crate) use taffy_style::{
    anonymous_box_taffy_style, body_taffy_overrides, display_contents_taffy_style,
    fixed_root_taffy_style, hidden_taffy_style, is_never_rendered_tag, measure_leaf_taffy_style,
    text_leaf_taffy_style,
};

/// A node id inside `rinch-dom`: the packed bits of `rinch_core::dom::NodeId`
/// (slot index in the low 32 bits, generation in the high 32; issue #723).
/// `NodeId(raw)` and `id.0` convert between the two for free. Index the node
/// storage with it ([`crate::node_slab::NodeSlab`]); a table indexed by slot
/// takes [`crate::node_slab::slot_of`].
pub type RawNodeId = u64;

thread_local! {
    /// The epoch of the "later siblings already marked" stamps
    /// (`Node::later_siblings_marked`, #2627). A stamp is trusted only while it
    /// equals this; anything that can take a restyle hint off an element, or
    /// consume what marking it queued, moves it on.
    static SIBLING_MARK_EPOCH: Cell<u64> = const { Cell::new(1) };
}

/// The current epoch of the sibling-mark stamps (#2627).
pub(crate) fn sibling_mark_epoch() -> u64 {
    SIBLING_MARK_EPOCH.with(Cell::get)
}

/// Distrust every sibling-mark stamp (#2627): something may have taken a
/// restyle hint off an element (a cascade, element data dropped or replaced),
/// or consumed what `mark_restyle` queued (the style roots, the dirty nodes).
/// Thread-wide rather than per document, so a second document's resolve only
/// costs this one a full sweep, never a missed restyle.
pub(crate) fn invalidate_sibling_marks() {
    SIBLING_MARK_EPOCH.with(|e| e.set(e.get().wrapping_add(1)));
}
