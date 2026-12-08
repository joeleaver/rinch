//! Node construction for [`RinchDocument`]: the bodies of
//! [`DomTree`](rinch_core::dom::DomTree)'s `create_element`, `create_text` and `create_comment`.

use rinch_core::dom::NodeId;

use crate::node::{DisplayMode, ImageMeasure, Node, NodeContext};

use super::RinchDocument;

impl RinchDocument {
    /// [`DomTree::create_element`](rinch_core::dom::DomTree::create_element): a new, detached element with its Taffy
    /// leaf and the per-tag bookkeeping (style sheets, option and textarea
    /// counts, SVG titles).
    pub(super) fn build_element(&mut self, tag: &str) -> NodeId {
        // #739: fold the tag to its canonical spelling before anything else
        // reads it — `default_display_for_tag`, the `tag == "img"` /
        // `matches!(tag, "style" | …)` checks below, and every later
        // `fold_attribute_name` call all key on the tag the node ends up
        // carrying, not the one the author wrote.
        let tag = crate::attr_name::fold_tag_name(tag);
        let tag = tag.as_ref();
        let id = self.tree.nodes.vacant_key();
        if tag == "title" {
            // An SVG element's tooltip text (#1646).
            self.tree.counts.title_sources += 1;
        }
        if tag == "option" {
            self.tree.counts.option_elements += 1;
        }
        if tag == "style" {
            // Its sheet follows it in and out of the document (#884).
            self.style_elements.push(id);
        }
        if tag == "textarea" {
            self.tree.counts.textarea_elements += 1;
        }
        let mut node = Node::element(id, tag, self.tree.guard.clone());
        // Use CSS-standard defaults based on element type:
        // Block elements (div, p, h1, etc.): flex-column (emulates block stacking)
        // Inline elements (span, a, etc.): flex-row
        let is_block = matches!(node.display_mode, DisplayMode::Block);
        let default_style = taffy::Style {
            display: taffy::Display::Flex,
            flex_direction: if is_block {
                taffy::FlexDirection::Column
            } else {
                taffy::FlexDirection::Row
            },
            flex_wrap: taffy::FlexWrap::NoWrap,
            ..Default::default()
        };
        let replaced = crate::replaced::replaced_context(&node);
        let taffy_id = if let Some(context) = replaced {
            // `<canvas>`, `<video>`, `<iframe>`: sized from their natural or
            // default object size (#1173). The attributes are not set yet,
            // so a canvas starts at its 300x150 default; a later
            // `width`/`height` write re-syncs it through the cascade.
            self.tree
                .taffy
                .new_box(
                    crate::node::LayoutBoxId::node(id),
                    default_style,
                    Some(context),
                )
                .unwrap()
        } else if tag == "img" {
            // Image elements use NodeContext::Image for intrinsic sizing
            let context = NodeContext::Image(Box::new(ImageMeasure::new(id)));
            self.tree
                .taffy
                .new_box(
                    crate::node::LayoutBoxId::node(id),
                    default_style,
                    Some(context),
                )
                .unwrap()
        } else {
            self.tree
                .taffy
                .new_box(
                    crate::node::LayoutBoxId::node(id),
                    default_style,
                    Some(NodeContext::Element(id)),
                )
                .unwrap()
        };
        node.taffy_id = Some(taffy_id);
        self.tree.nodes.insert(node);

        // Hidden elements should not participate in layout
        if matches!(tag, "style" | "script" | "head" | "meta" | "link" | "title") {
            let _ = self.tree.taffy.set_style(
                taffy_id,
                taffy::Style {
                    display: taffy::Display::None,
                    ..Default::default()
                },
            );
        }

        NodeId(id)
    }

    /// [`DomTree::create_text`](rinch_core::dom::DomTree::create_text): a new, detached text node.
    /// It has no Taffy node: the next structural pass gives it a leaf only if
    /// Taffy may lay it out (a flex or grid item's text), and text inside an
    /// inline formatting context never gets one (`text_leaf.rs`).
    pub(super) fn build_text(&mut self, text: &str) -> NodeId {
        let id = self.tree.nodes.vacant_key();
        let node = Node::text(id, text, self.tree.guard.clone());
        self.tree.nodes.insert(node);
        NodeId(id)
    }

    /// [`DomTree::create_comment`](rinch_core::dom::DomTree::create_comment): a new, detached comment node, which gets
    /// no Taffy node.
    pub(super) fn build_comment(&mut self, text: &str) -> NodeId {
        let id = self.tree.nodes.vacant_key();
        let node = Node::comment(id, text, self.tree.guard.clone());
        // Comments do NOT get Taffy nodes
        self.tree.nodes.insert(node);
        NodeId(id)
    }
}
