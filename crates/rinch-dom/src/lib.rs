#![allow(clippy::collapsible_if)]
// See the identical attribute (and its rationale) in `rinch-core/src/lib.rs`
// (#598, #372): Android's target spec has no native ELF thread-local support,
// so `std::sys::thread_local` erases the const/non-const distinction
// `missing_const_for_thread_local` checks for before the lint ever runs, and it
// fires on this target on statics that are already `const { .. }`.
#![cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]
//! rinch-dom: Custom layout engine for Rinch.
//!
//! Uses a direct Taffy + Parley + Vello pipeline.
//! Implements the [`DomDocument`](rinch_core::dom::DomDocument) trait from rinch-core.

pub mod animation;
pub mod attr_name;
mod calc_layout;
pub mod color_scheme;
pub mod computed_style;
#[doc(hidden)]
pub mod css_audit;
mod dom_impl;
mod field_sizing;
mod float_wrap;
mod floats;
mod font_metrics;
pub mod fonts;
pub mod form_control;
pub mod hit_cache;
pub mod html_parser;
pub mod html_serializer;
mod ifc;
pub mod ifc_scope;
pub mod image_cache;
#[cfg(feature = "color-management")]
pub mod image_color;
mod image_metadata;
pub mod image_minify;
pub mod img_placeholder;
pub mod ink;
pub mod layout;
mod layout_engine;
mod legacy_hints;
mod list_marker;
pub mod node;
pub mod node_slab;
mod out_of_flow;
mod own_declaration;
pub mod paint;
pub mod perf;
pub mod query;
pub mod reduced_motion;
pub mod replaced;
mod scroll_range;
pub mod scroll_snap;
pub mod select;
pub mod shaped_text;
pub mod stacking;
mod style_resolution;
pub mod stylesheet;
pub mod stylo_impl;
mod svg_hints;
pub mod svg_image;
mod svg_sanitize;
pub mod table_layout;
pub mod testing;
mod text_leaf;
pub mod text_query;
pub mod text_residency;
mod transform_box;
pub mod transition;
pub mod visibility;
mod webkit_box;

pub use computed_style::{ComputedStyle, SharedComputedStyle};
pub use dom_impl::{PropertyValue, PropertyValueSource, RinchDocument};
pub use ifc::{HangStats, TreeCheckVerdict};
pub use node::{
    A11yChanges, Animations, AtomicInlineCaches, Attributes, BlockStructure, ChildList,
    ContentSizing, DirtyFlags, DisplayMode, ElementCounts, ElementData, FormControlMeasure,
    IfcState, IfcTextRange, ImageMeasure, InlineFlowRole, InlineLayout, Interaction, Invalidation,
    LayoutBoxId, LayoutBoxKind, LayoutResult, LayoutTree, Node, NodeContext, NodeKind, NodeTree,
    OutOfFlowState, PaintDamage, PaintFeatures, PendingImages, ReplacedMeasure, RootScrollStyle,
    ScrollState, SnapEventKind, SnapEventRecord, SnapRecord, SpellingMarks, TextData, TextMeasure,
    click_handler_from, click_is_blocked, click_is_kept_from, effective_tabindex,
    first_legend_child, live_click_handler, node_blocks_click, node_is_disabled,
    node_is_disabled_in_tree, node_tabindex, tag_is_disableable, tag_is_focusable,
};
pub use style_resolution::{BaseStyle, ComputedStyleSharing, StyloStyleSharing};
