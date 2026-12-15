//! `:nth-child(… of S)` and `:nth-last-child(… of S)`: a change of one
//! child's membership in `S` moves its siblings' indices (#3551).
//!
//! Stylo's invalidator files the selectors inside `of S` like those inside
//! `:is()`, against the changed element itself, so it restyles that element
//! and nothing beside it. A class added to the second `<li>` of five also
//! moves the `of .x` index of the third, fourth and fifth, which no
//! dependency names. The host restyles them, as Gecko's
//! `RestyleManager::RestyleSiblingsForNthOf` does: when the parent's selector
//! flags say an `of S` selector was matched among its children
//! (`HAS_SLOW_SELECTOR_NTH_OF`) and the stylist says the change can affect
//! some `S` (`might_have_nth_of_*_dependency`), every later sibling is
//! restyled with its subtree (`li:nth-child(odd of .x) span`), and every
//! sibling when a selector counting from the end was matched there
//! (`HAS_SLOW_SELECTOR`).
//!
//! It runs from `process_snapshots`, which holds the change's "before" (the
//! snapshot) and its "after" (the element), the same snapshot the attribute
//! skip (#3527) takes only for an attribute some rule names: one inside
//! `of S` is named in the stylist's attribute dependencies.

use selectors::matching::ElementSelectorFlags;
use style::Atom;
use style::dom::TElement;
use style::invalidation::element::element_wrapper::ElementSnapshot;
use style::selector_parser::ServoElementSnapshot;
use stylo_dom::ElementState;

use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::stylo_impl::RinchNode;

impl RinchDocument {
    /// Where the siblings of a snapshotted element `id` must be restyled
    /// from because an `of S` selector can count it differently now: its
    /// parent and the first child index to restyle. `None` when no `of S`
    /// was matched among its siblings, or the change touches no `S`.
    pub(super) fn nth_of_siblings_to_restyle(
        &self,
        id: RawNodeId,
        snapshot: &ServoElementSnapshot,
    ) -> Option<(RawNodeId, usize)> {
        let parent = self.tree.nodes.get(id)?.parent?;
        let flags = *self.tree.nodes[parent].selector_flags.borrow();
        if !flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_NTH_OF) {
            return None;
        }
        let element = RinchNode::new(id, &self.tree);
        let changed_state = snapshot
            .state
            .map_or(ElementState::empty(), |was| was ^ element.state());
        let mut ids: Vec<Atom> = Vec::new();
        let mut classes: Vec<Atom> = Vec::new();
        if snapshot.has_attrs() {
            if snapshot.id_changed() {
                ids.extend(snapshot.id_attr().cloned());
                ids.extend(element.id().cloned());
            }
            if snapshot.class_changed() {
                classes = super::relative_invalidation::changed_classes(element, snapshot);
            }
        }
        let affects_some_s = self.stylist.any_applicable_rule_data(element, |data| {
            (!changed_state.is_empty() && data.has_nth_of_state_dependency(changed_state))
                || ids.iter().any(|i| data.might_have_nth_of_id_dependency(i))
                || classes
                    .iter()
                    .any(|c| data.might_have_nth_of_class_dependency(c))
                || snapshot
                    .changed_attrs
                    .iter()
                    .any(|n| data.might_have_nth_of_attribute_dependency(n))
        });
        if !affects_some_s {
            return None;
        }
        let from = if flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR) {
            0
        } else {
            self.child_index(parent, id) + 1
        };
        Some((parent, from))
    }
}
