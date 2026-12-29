//! The insets in an element's Stylo style, for the write that moves a box
//! without a cascade (`dom_impl::inline_style`'s inset fast path).
//!
//! A Stylo style outlives the write: every sync of a node that is not
//! cascaded again (a resize, a containing block that starts or stops being
//! one) converts it once more, and a child's cascade inherits from it. So the
//! fast path writes the insets here too, and there is no old value to bring
//! back (#3961).

use servo_arc::Arc as ServoArc;
use style::computed_value_flags::ComputedValueFlags;
use style::properties::{ComputedValues, LonghandId};
use style::values::computed::{Zoom, position::Inset};

use crate::RinchDocument;
use crate::node::RawNodeId;

/// The value of the physical inset longhand `side` in `style`.
fn inset_of(style: &ComputedValues, side: LonghandId) -> &Inset {
    let position = style.get_position();
    match side {
        LonghandId::Left => &position.left,
        LonghandId::Top => &position.top,
        LonghandId::Right => &position.right,
        LonghandId::Bottom => &position.bottom,
        _ => unreachable!("not a physical inset: {side:?}"),
    }
}

impl RinchDocument {
    /// The `zoom` of `node_id` and its ancestors together, which its cascade
    /// multiplies lengths by. `None` for a node without a style.
    pub(crate) fn cascaded_zoom(&self, node_id: RawNodeId) -> Option<Zoom> {
        let data = self.tree.nodes[node_id].stylo_element_data.borrow();
        let style = data.as_ref()?.styles.get_primary()?;
        Some(style.effective_zoom)
    }

    /// Whether a child of `node_id`, a generated box included, may take one
    /// of `sides` from it (`left: inherit`): then a new value there is the
    /// child's too, and only a cascade hands it down.
    ///
    /// Stylo's flag says that a child inherits *some* property that is not
    /// inherited by itself, which `box-sizing: inherit` does too; the child
    /// that inherits the inset also holds the value `node_id` has now.
    pub(crate) fn a_child_may_inherit_an_inset(
        &self,
        node_id: RawNodeId,
        sides: impl Iterator<Item = LonghandId> + Clone,
    ) -> bool {
        let node = &self.tree.nodes[node_id];
        let data = node.stylo_element_data.borrow();
        let Some(own) = data.as_ref().and_then(|d| d.styles.get_primary()) else {
            return false;
        };
        node.children.iter().any(|&child| {
            let Some(child) = self.tree.nodes.get(child) else {
                return false;
            };
            let data = child.stylo_element_data.borrow();
            data.as_ref()
                .and_then(|d| d.styles.get_primary())
                .is_some_and(|style| {
                    style
                        .flags
                        .contains(ComputedValueFlags::INHERITS_RESET_STYLE)
                        && sides
                            .clone()
                            .any(|side| inset_of(style, side) == inset_of(own, side))
                })
        })
    }

    /// Write `insets` into `node_id`'s Stylo style. The first write after a
    /// cascade copies a style that is shared (`cascade_sharing`, equal
    /// siblings); the ones after it, the steps of a drag, write in place.
    ///
    /// A node without a style is cascaded before anything reads one.
    pub(crate) fn write_cascaded_insets(
        &mut self,
        node_id: RawNodeId,
        insets: impl Iterator<Item = (LonghandId, Inset)>,
    ) {
        let mut data = self.tree.nodes[node_id].stylo_element_data.borrow_mut();
        let Some(style) = data.as_mut().and_then(|d| d.styles.primary.as_mut()) else {
            return;
        };
        let position = ServoArc::make_mut(style).mutate_position();
        for (side, value) in insets {
            match side {
                LonghandId::Left => position.left = value,
                LonghandId::Top => position.top = value,
                LonghandId::Right => position.right = value,
                LonghandId::Bottom => position.bottom = value,
                _ => unreachable!("not a physical inset: {side:?}"),
            }
        }
    }
}
