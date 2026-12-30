//! Containing-block helpers for IFC leaves: definite leaf heights, the containing block's height,
//! and relative inset offsets.

#[cfg(doc)]
use crate::node::Node;
use crate::node::{LayoutBoxId, LayoutBoxKind, LeafFacts, NodeContext, RawNodeId};

/// Whether a leaf's height is **definite** for a percentage of it (CSS 2.1
/// §10.5, CSS Sizing 3 §2.1), as Taffy lays the leaf out with `inputs`
/// (#2427): whether its parent handed it a height and called that height
/// definite (`known_dimensions_are_definite`). That is the test Taffy's
/// block and flex algorithms make before resolving a child's percentage
/// height against a box, so the answer is layout's, not a mirror of its
/// rules. Every parent hands a leaf the height its style resolves to — a
/// length, a percentage of a definite parent, an `aspect-ratio` of the
/// width it is given — and a flex, grid or absolute parent hands it the
/// height it lays it out at, definite for a stretched flex or grid item, a column
/// item's flexed height in a definite column, or an absolute
/// box's inset-given height, and not for a content-sized item.
pub(crate) fn leaf_height_is_definite(inputs: &taffy::LayoutInput) -> bool {
    inputs.known_dimensions.height.is_some() && inputs.known_dimensions_are_definite.height
}

/// Record, at an IFC root's final layout, whether its containing block's
/// content height is definite ([`Node::containing_block_height_definite`],
/// read by [`crate::RinchDocument::resolve_relative_spans`]). An anonymous
/// block box stands in for its parent, whose percentage basis is the
/// `parent_size` Taffy hands the box: `Some` exactly when that height is
/// definite. Any other root is its own containing block — and when what is
/// measured is the root's #466 measure leaf (a root holding an out-of-flow
/// box), not the root, the leaf is a block child of the root, and its
/// `parent_size` is the root's content box, as an anonymous box's is.
pub(crate) fn note_containing_block_height(
    nodes: &crate::node_slab::NodeSlab,
    measured: taffy::NodeId,
    context: Option<&crate::node::NodeContext>,
    inputs: &taffy::LayoutInput,
) {
    let Some(crate::node::NodeContext::InlineRoot(root_id)) = context else {
        return;
    };
    if inputs.run_mode != taffy::RunMode::PerformLayout {
        return;
    }
    let Some(root) = nodes.get_live(*root_id) else {
        return;
    };
    let definite = if (root.is_anonymous_block_box && root.parent.is_some())
        || crate::node::LayoutBoxId::of_view_node(measured)
            != crate::node::LayoutBoxId::node(*root_id)
    {
        inputs.parent_size.height.is_some()
    } else {
        leaf_height_is_definite(inputs)
    };
    root.containing_block_height_definite.set(definite);
}

/// The offset a `position: relative` element's insets `o` move it by
/// (CSS 2.1 §9.4.3), against a containing block `width` wide and, when that
/// is definite, `height` tall: a percentage `top`/`bottom` of an indefinite
/// height computes to `auto` (§9.3.2). `top` wins over `bottom`, and `left`
/// over `right` when `ltr` (`right` otherwise).
pub(crate) fn relative_inset_offset(
    o: &crate::computed_style::ComputedStyle,
    width: f32,
    height: Option<f32>,
    ltr: bool,
) -> (f32, f32) {
    use crate::computed_style::LengthPercentageAutoValue as L;
    let vertical = |v: L| match (v, height) {
        (L::Percent(_) | L::Calc { .. }, None) => None,
        (v, h) => v.resolve(h.unwrap_or(0.0)),
    };
    let dx = match (o.left.resolve(width), o.right.resolve(width)) {
        (Some(l), Some(r)) => {
            if ltr {
                l
            } else {
                -r
            }
        }
        (Some(l), None) => l,
        (None, Some(r)) => -r,
        (None, None) => 0.0,
    };
    let dy = vertical(o.top)
        .or_else(|| vertical(o.bottom).map(|b| -b))
        .unwrap_or(0.0);
    (dx, dy)
}

/// What the layout tree asks of an IFC ([`LeafFacts`]), answered from the
/// document's nodes.
pub(crate) struct IfcLeaves<'a>(pub(crate) &'a crate::node_slab::NodeSlab);

impl LeafFacts for IfcLeaves<'_> {
    /// A measure leaf (an IFC root's, beside its out-of-flow children) places
    /// the floats before it: they are the floats in its root's content,
    /// placed at their lines (`float_wrap`).
    fn places_floats(&self, leaf: taffy::NodeId, context: Option<&NodeContext>) -> bool {
        crate::float_wrap::is_measure_leaf(leaf, context)
    }

    fn atomic_inlines(&self, root: LayoutBoxId) -> Vec<taffy::NodeId> {
        let LayoutBoxKind::Node(root) = root.kind() else {
            return Vec::new();
        };
        let mut boxes = Vec::new();
        let mut parents: Vec<RawNodeId> = vec![root];
        while let Some(parent) = parents.pop() {
            let Some(parent) = self.0.get_live(parent) else {
                continue;
            };
            for &child in parent.ifc_children() {
                let Some(node) = self.0.get_live(child) else {
                    continue;
                };
                if node.ifc_root != Some(root) {
                    continue;
                }
                if node.display_mode.is_atomic_inline() {
                    boxes.push(LayoutBoxId::node(child).view_node());
                } else {
                    parents.push(child);
                }
            }
        }
        boxes
    }
}
