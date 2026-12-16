//! Attribute writes Stylo's invalidation maps cannot see.
//!
//! [`RinchDocument::note_attribute_change`] snapshots the element for Stylo's
//! invalidator (`invalidation.rs`), then forces the restyles that no selector
//! records a dependency for: attributes rinch reads to answer a pseudo-class,
//! the inline `style`, `dir`, and the attributes an element's measure,
//! presentational hints or list markers read.
//!
//! The element-specific half is decided by [`tag_attribute_mark`] under a
//! shared borrow of the node, and only then applied: the write path never
//! copies the element's tag to release the borrow before marking. That copy
//! was one `String` per changed attribute write (#3461).

use crate::RinchDocument;
use crate::node::{Node, RawNodeId};

/// Attributes whose value rinch reads to answer a pseudo-class (or pseudo
/// state an ancestor passes down), and that Stylo's attribute maps therefore
/// cannot see a dependency on. Each restyles its element, the element's
/// subtree and its later siblings.
///
/// `lang` joins this list for `:lang()` (#681) rather than riding the
/// state-bit mechanism `:required`/`:read-only`/`:placeholder-shown` use
/// (`stylo_impl::element_state`): `:lang()` resolves through the nearest
/// ancestor that carries `lang` (`stylo_impl::resolve_lang`), so a write on
/// an ancestor changes a *descendant's* answer without the descendant's own
/// state moving — exactly the shape `disabled`/`href` are already here for.
const PSEUDO_CLASS_ATTRIBUTES: &[&str] = &["disabled", "href", "lang"];

/// What a write of one attribute on one kind of element must restyle, beyond
/// what Stylo's invalidator finds ([`tag_attribute_mark`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AttributeMark {
    /// The element alone.
    Element,
    /// The element and its subtree.
    Subtree,
    /// Every element child (an `<ol>`'s `start` renumbers its items).
    ElementChildren,
    /// The element and each later element sibling (an `<li>`'s `value`
    /// renumbers the items after it).
    ElementAndLaterSiblings,
}

/// The restyle a write of `name` on element `node` needs for what its
/// element type reads from that attribute, or `None`. Reads the node only,
/// so the caller decides under a shared borrow and marks afterwards.
pub(super) fn tag_attribute_mark(node: &Node, name: &str) -> Option<AttributeMark> {
    use AttributeMark::*;
    let tag = node.tag()?;
    Some(match (tag, name) {
        // A text control's measure reads `rows` and `cols` (a textarea) or
        // `type` and `size` (an input) — #297, #1177, `form_control.rs` —
        // and only a restyle re-reads it: no selector has to depend on
        // them for the write to matter.
        // A textarea's line bounds (#3264) feed its measure the same way.
        ("textarea", "rows" | "cols") => Element,
        ("textarea", n) if rinch_core::dom::line_bounds::is_line_bound_attr(n) => Element,
        ("input", "type" | "size") => Element,
        // A `submit`/`reset`/`button` input's measure is its `value` —
        // its label text (#1195, `button_label_content_width`) — which,
        // like `rows`/`cols`/`size` above, matches no selector either
        // (#1306). Scoped to those three types so an ordinary text
        // field's `value`, rewritten on every keystroke, does not pay a
        // restyle it has no use for: `value` sizes nothing else.
        ("input", "value")
            if node.attributes().get("type").is_some_and(|t| {
                let t = t.trim();
                ["submit", "reset", "button"]
                    .iter()
                    .any(|k| t.eq_ignore_ascii_case(k))
            }) =>
        {
            Element
        }
        // A canvas's natural size is its `width` and `height` (#1173,
        // `replaced.rs`), re-read by the same restyle.
        ("canvas", "width" | "height") => Element,
        // An `<svg>`'s natural ratio is its `viewBox`'s (#1797,
        // `replaced/natural.rs`), re-read by the same restyle.
        ("svg", "viewBox") => Element,
        // The two dimension attributes are presentational hints on these
        // (#684): declarations of the element's own cascade, and a ratio
        // its measure reads (`replaced.rs`).
        (tag, "width" | "height") if crate::replaced::maps_dimension_attributes(tag) => Element,
        (tag, name) if crate::legacy_hints::reaches_cells(tag, name) => Subtree,
        (tag, name) if crate::legacy_hints::maps_attribute(tag, name) => Element,
        // SVG presentation attributes (#3308): hints, which inherit, so
        // the subtree is restyled through the cascade's own inheritance.
        (tag, name) if crate::svg_hints::maps_attribute(tag, name) => Element,
        ("ol", "start") => ElementChildren,
        ("li", "value") => ElementAndLaterSiblings,
        _ => return None,
    })
}

impl RinchDocument {
    /// Record that `name` is about to change on `node`. Call it **before** the
    /// write: the snapshot holds the attributes as they were.
    pub(crate) fn note_attribute_change(&mut self, node: RawNodeId, name: &str) {
        if !self.tree.nodes.get(node).is_some_and(|n| n.is_element()) {
            return;
        }
        self.snapshot_attribute_change(node, name);

        // What Stylo's maps cannot know.
        if PSEUDO_CLASS_ATTRIBUTES.contains(&name) {
            self.mark_restyle(node, true);
            self.mark_later_siblings(node, true);
        } else if name == "style" {
            self.mark_restyle(node, false);
        }
        // `dir` decides whether the element resolves a direction from its
        // text, and whether its text counts for an ancestor's; a text field's
        // `value` is the text its own `dir=auto` reads (#2272).
        if name == "dir" {
            self.mark_restyle(node, false);
            if let Some(parent) = self.tree.nodes[node].parent {
                self.note_dir_auto_content(parent);
            }
        } else if name == "value" {
            self.note_field_value_changed(node);
        }
        match tag_attribute_mark(&self.tree.nodes[node], name) {
            Some(AttributeMark::Element) => self.mark_restyle(node, false),
            Some(AttributeMark::Subtree) => self.mark_restyle(node, true),
            Some(AttributeMark::ElementChildren) => self.mark_element_children(node, false),
            Some(AttributeMark::ElementAndLaterSiblings) => {
                self.mark_restyle(node, false);
                self.mark_later_siblings(node, false);
            }
            None => {}
        }
        let has_generated = self.tree.nodes[node].content_reads_attrs.get()
            || self.tree.nodes[node]
                .children
                .iter()
                .any(|&c| self.tree.nodes[c].is_pseudo_element);
        if has_generated {
            self.mark_restyle(node, false);
        }
    }
}
