//! Style resolution: Stylo CSS cascade, Taffy sync, hover, and theme operations.
//!
//! Every module adds methods to [`RinchDocument`]:
//!
//! - `author_sheets`: author and theme stylesheets, reduced motion, bare `:focus`;
//! - `device`: the viewport, the device pixel ratio and registered fonts;
//! - `sheets`: stylesheets that change after the document was styled (#884);
//! - `resolve`, `pseudo`: the Stylo cascade, and `::before`/`::after`/markers;
//! - `invalidation`: which elements a DOM change restyles;
//! - `state_tracking`: hover, focus and active state changes;
//! - `recompute`: whole-document and whole-subtree recomputes;
//! - `taffy_sync`: applying computed styles to the Taffy tree;
//! - `taffy_style`: building a node's Taffy style, and re-syncs outside a cascade;
//! - `being_rendered`: whether an element is being rendered, for transitions
//!   and animations;
//! - `animated_cascade`, `style_sharing`: cascading with animation samples, and
//!   sharing equal computed styles;
//! - `cascade_element`, `cascade_sharing`: cascading one element, and sharing
//!   one Stylo style between elements whose cascades had the same inputs;
//! - `unused_styles`: freeing the styles, rule nodes and declaration blocks
//!   no element holds any more, each frame.

mod animated_cascade;
mod attribute_invalidation;
mod author_sheets;
mod being_rendered;
mod cascade_element;
mod cascade_sharing;
mod cascaded_insets;
mod child_cascade;
mod child_list_invalidation;
mod component_sheets;
mod device;
mod invalidation;
mod layer_order;
mod list_markers;
mod media_font;
pub(crate) mod mid_frame;
mod normal_line;
mod nth_of_invalidation;
mod pseudo;
mod recompute;
mod relative_adjacency;
mod relative_invalidation;
pub(crate) mod relative_pending;
mod relative_position;
mod resolve;
mod sheets;
mod state_tracking;
mod style_check;
mod style_parents;
mod style_sharing;
mod stylo_sharing_stats;
pub(crate) mod taffy_base;
mod taffy_style;
mod taffy_sync;
mod unused_styles;

pub use animated_cascade::BaseStyle;
pub(crate) use animated_cascade::BeforeChange;
pub(crate) use author_sheets::SheetSource;
pub(crate) use cascade_sharing::CascadeSharingCache;
pub(crate) use child_list_invalidation::Insertion;
pub(crate) use component_sheets::ComponentSheetState;
pub(crate) use layer_order::LayerPath;
pub(crate) use relative_position::ChildListChange;
pub(crate) use sheets::StyleElementSheet;
pub use style_sharing::ComputedStyleSharing;
pub(crate) use style_sharing::StyleSharingCache;
pub use stylo_sharing_stats::StyloStyleSharing;

use rinch_core::dom::NodeId;

use crate::RinchDocument;
use crate::layout;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Load CSS into the document's stylesheet.
    ///
    /// Parses the CSS string and adds it after every sheet loaded before it.
    /// It may be called at any time: after the document has been styled, the
    /// next `resolve_styles` restyles the elements its rules can reach and no
    /// others (#884; see `style_resolution/sheets.rs`).
    pub fn load_css(&mut self, css: &str) {
        self.load_stylo_css(css);
    }

    /// Create a DOM node from a parsed HTML node (recursive).
    pub(crate) fn create_node_from_parsed(
        &mut self,
        parsed: &crate::html_parser::ParsedNode,
    ) -> NodeId {
        use crate::html_parser::ParsedNode;
        use rinch_core::dom::{DomContent, DomTree};

        match parsed {
            ParsedNode::Element {
                tag,
                attrs,
                children,
            } => {
                let node_id = self.create_element(tag);

                // Set attributes
                for (name, value) in attrs {
                    self.set_attribute(node_id, name, value);
                }
                // A parsed `value` is the default value, set with no value
                // setter: it leaves the caret at the start, as Chrome 155's
                // parser does (issue #1678; `set_attribute` puts it at the
                // end for a script's write).
                self.tree.interaction.text_selections.remove(&node_id.0);

                // Recursively create and append children
                for child in children {
                    let child_id = self.create_node_from_parsed(child);
                    self.append_child(node_id, child_id);
                }

                node_id
            }
            ParsedNode::Text(text) => self.create_text(text),
        }
    }

    /// If the given node is a `<style>` element, its text may have changed:
    /// its sheet is brought up to date at the next style resolve (#884,
    /// `sheets.rs`).
    pub(crate) fn maybe_load_style_css(&mut self, node_id: RawNodeId) {
        self.note_style_text_changed(node_id);
    }

    /// Get the default display type for a node based on its tag.
    pub(crate) fn default_display_for_node(&self, node_id: RawNodeId) -> layout::DefaultDisplay {
        if self.tree.nodes[node_id].display_mode.is_inline_level() {
            layout::DefaultDisplay::Inline
        } else {
            layout::DefaultDisplay::Block
        }
    }
}
