//! `:has()` invalidation: restyling the anchors a change can reach (#3551).
//!
//! A `:has()` rule styles an element (its *anchor*) from what is below it or
//! after it, so a change to a descendant or a later sibling can restyle an
//! element above or before it. Stylo's attribute-and-state invalidator only
//! looks down and right, and a child-list change in rinch only restyles the
//! siblings the parent's selector flags name (`child_list_invalidation.rs`),
//! so neither reaches an anchor. Stylo has the machinery for it,
//! `RelativeSelectorInvalidator`: matching a `:has()` leaves flags on the
//! anchor (`ANCHORS_RELATIVE_SELECTOR*`) and on every element its search
//! visited (`RELATIVE_SELECTOR_SEARCH_DIRECTION_*`), and the invalidator,
//! given a changed element, looks the change up in the stylesheets' relative
//! invalidation maps and walks up and left along those flags to the anchors,
//! marking each one whose selector outside the `:has()` still matches.
//!
//! The host decides when it runs, as Gecko's `RestyleManager` does. Here:
//!
//! - **attribute, class, id and state changes**, from the frame's snapshots,
//!   before Stylo's own invalidator (`process_snapshots`), which marks them
//!   handled: [`RinchDocument::invalidate_relative_for_snapshots`];
//! - **an insertion**, after it, with the search flags the new subtree
//!   inherits from its parent and previous sibling, and the side effect on
//!   the siblings it now separates (`:has(+ .a)`):
//!   [`RinchDocument::note_relative_insertion`];
//! - **a removal**, before the node leaves its parent (the walk up starts at
//!   its parent), with its siblings' side effect:
//!   [`RinchDocument::note_relative_removal`];
//! - **`:nth-child()`, `:first-child` and `:last-child` inside a `:has()`**,
//!   after a child-list change, for the children whose position can have
//!   moved: [`RinchDocument::note_relative_child_list_changed`];
//! - **`:empty` inside a `:has()`**, when an element's emptiness flips:
//!   [`RinchDocument::note_relative_empty_flipped`].
//!
//! The invalidator reports each anchor it handled through a plain function
//! pointer, so the anchors are collected in a thread-local and turned into
//! style roots right after each run ([`RinchDocument::take_relative_anchors`]).
//! Every entry point returns at once in a document no `:has()` rule was ever
//! matched in: the search flags are set only by matching one, and the
//! child-list one, which would otherwise look at every child, first asks the
//! stylist whether any `:has()` reads a position or `:empty` at all. Each
//! element looked at or run through the invalidator counts one
//! `relative_invalidations`, which every perf baseline holds at 0.

use std::cell::RefCell;

use selectors::matching::ElementSelectorFlags;
use style::dom::TElement;
use style::invalidation::element::element_wrapper::ElementSnapshot;
use style::invalidation::element::invalidation_map::TSStateForInvalidation;
use style::invalidation::element::invalidator::{InvalidationResult, SiblingTraversalMap};
use style::invalidation::element::relative_selector::{
    DomMutationOperation, RelativeSelectorInvalidator,
};
use style::values::AtomIdent;
use style::{Atom, LocalName};
use stylo_dom::ElementState;

use crate::RinchDocument;
use crate::node::{DirtyFlags, RawNodeId};
use crate::stylo_impl::RinchNode;

/// An anchor the invalidator handled: its id, and what it invalidated.
struct Anchor {
    id: RawNodeId,
    self_or_descendants: bool,
    siblings: bool,
}

thread_local! {
    /// The anchors [`anchor_invalidated`] reported since the last
    /// [`RinchDocument::take_relative_anchors`].
    static ANCHORS: RefCell<Vec<Anchor>> = const { RefCell::new(Vec::new()) };
}

/// `RelativeSelectorInvalidator::invalidated`: Gecko's
/// `relative_selector_invalidated_at`. The invalidator has already put the
/// restyle hints in place (and the dirty-descendant bits above them); this
/// records the anchor so its style root can be pushed.
fn anchor_invalidated(element: RinchNode<'_>, result: &InvalidationResult) {
    // Recorded even when nothing was invalidated: an anchor under `display:
    // none` gets no descendant invalidation from Stylo, which does not enter
    // such a subtree (`state_and_attributes::should_process_descendants`),
    // and rinch styles it anyway (`EveryDescendant`), so
    // `take_relative_anchors` restyles it whole. Its data is still borrowed
    // by the invalidator here, so that is decided there.
    ANCHORS.with(|a| {
        a.borrow_mut().push(Anchor {
            id: element.id,
            self_or_descendants: result.has_invalidated_self()
                || result.has_invalidated_descendants(),
            siblings: result.has_invalidated_siblings(),
        })
    });
}

/// The search-direction flags an element inserted after `prev` into
/// `parent` takes on: Gecko's `inherit_relative_selector_search_direction`.
fn inherited_search_direction(
    parent: Option<RinchNode<'_>>,
    prev: Option<RinchNode<'_>>,
) -> ElementSelectorFlags {
    let mut inherited = ElementSelectorFlags::empty();
    if let Some(parent) = parent {
        inherited |= parent.relative_selector_search_direction()
            & ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR;
    }
    if let Some(prev) = prev {
        inherited |= prev.relative_selector_search_direction()
            & ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR_SIBLING;
    }
    inherited
}

impl RinchDocument {
    /// The invalidator for a change of `element`.
    fn relative_invalidator<'a, 'b>(
        &'a self,
        element: RinchNode<'a>,
        snapshots: bool,
        sibling_traversal_map: SiblingTraversalMap<RinchNode<'a>>,
    ) -> RelativeSelectorInvalidator<'a, 'b, RinchNode<'a>>
    where
        'a: 'b,
    {
        self.tree
            .perf
            .bump(crate::perf::Counter::RelativeInvalidations);
        RelativeSelectorInvalidator {
            element,
            quirks_mode: self.stylist.quirks_mode(),
            snapshot_table: snapshots.then_some(&self.snapshots),
            invalidated: anchor_invalidated,
            sibling_traversal_map,
            _marker: std::marker::PhantomData,
        }
    }

    /// Restyle the anchors whose `:has()` an attribute, class, id or state
    /// change of a snapshotted element can have flipped. Runs over every
    /// snapshot before Stylo's own invalidator marks them handled: the
    /// invalidator reads the snapshots to tell what a nested selector matched
    /// before (`:has(.a .b)`, `.a` changed).
    pub(super) fn invalidate_relative_for_snapshots(&mut self, ids: &[RawNodeId]) {
        for &id in ids {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            if !node.has_snapshot {
                continue;
            }
            let element = RinchNode::new(id, &self.tree);
            // An element no `:has()` search ever visited cannot reach an
            // anchor; nor can one whose relative maps are empty (checked by
            // the invalidator per cascade data).
            if element.relative_selector_search_direction().is_empty() {
                continue;
            }
            let Some(snapshot) = self.snapshots.get(&element) else {
                continue;
            };
            let changed_state = snapshot
                .state
                .map_or(ElementState::empty(), |was| was ^ element.state());
            let (old_id, classes, attrs) = if snapshot.has_attrs() {
                let old_id = snapshot.id_changed().then(|| snapshot.id_attr().cloned());
                let classes = if snapshot.class_changed() {
                    changed_classes(element, snapshot)
                } else {
                    Vec::new()
                };
                let (class, id) = (LocalName::from("class"), LocalName::from("id"));
                let attrs: Vec<_> = snapshot
                    .changed_attrs
                    .iter()
                    .filter(|n| **n != class && **n != id)
                    .cloned()
                    .collect();
                (old_id, classes, attrs)
            } else {
                (None, Vec::new(), Vec::new())
            };
            let new_id = element.id().cloned();
            self.relative_invalidator(element, true, SiblingTraversalMap::default())
                .invalidate_relative_selectors_for_this(
                    &self.stylist,
                    |element, scope, data, quirks_mode, collector| {
                        let map = data.relative_selector_invalidation_map();
                        if let Some(old_id) = &old_id {
                            for id in [old_id.as_ref(), new_id.as_ref()].into_iter().flatten() {
                                for dep in map
                                    .id_to_selector
                                    .get(id, quirks_mode)
                                    .into_iter()
                                    .flatten()
                                {
                                    collector.add_dependency(dep, *element, scope);
                                }
                            }
                        }
                        for class in &classes {
                            for dep in map
                                .class_to_selector
                                .get(class, quirks_mode)
                                .into_iter()
                                .flatten()
                            {
                                collector.add_dependency(dep, *element, scope);
                            }
                        }
                        for name in &attrs {
                            for dep in map
                                .other_attribute_affecting_selectors
                                .get(name)
                                .into_iter()
                                .flatten()
                            {
                                collector.add_dependency(dep, *element, scope);
                            }
                        }
                        if !changed_state.is_empty() {
                            map.state_affecting_selectors.lookup_with_additional(
                                *element,
                                quirks_mode,
                                None,
                                &[],
                                ElementState::empty(),
                                |dep| {
                                    if dep.state.intersects(changed_state) {
                                        collector.add_dependency(&dep.dep, *element, scope);
                                    }
                                    true
                                },
                            );
                        }
                    },
                );
        }
        self.take_relative_anchors();
    }

    /// `child` was just inserted: restyle the anchors whose `:has()` it can
    /// complete, and those its arrival between two siblings can change
    /// (`:has(+ .a)` on the one before it). Gecko's
    /// `MaybeInvalidateRelativeSelectorForInsertion`.
    pub(crate) fn note_relative_insertion(&mut self, child: RawNodeId) {
        if !self.tree.nodes.get(child).is_some_and(|n| n.is_element()) {
            return;
        }
        let element = RinchNode::new(child, &self.tree);
        let prev = selectors::Element::prev_sibling_element(&element);
        let next = selectors::Element::next_sibling_element(&element);
        let inherited = inherited_search_direction(element.traversal_parent(), prev);
        if inherited.is_empty() {
            return;
        }
        self.sibling_side_effects(element, prev, next);
        self.relative_invalidator(element, false, SiblingTraversalMap::default())
            .invalidate_relative_selectors_for_dom_mutation(
                true,
                &self.stylist,
                inherited,
                DomMutationOperation::Insert,
            );
        self.take_relative_anchors();
    }

    /// `child` is about to leave its parent: restyle the anchors whose
    /// `:has()` it, or anything under it, can be completing, and those the
    /// siblings it separated can change. Runs while `child` is still in the
    /// list, so the walk up starts from its parent; the traversal map gives
    /// the invalidator the sibling links as they will be. Gecko's
    /// `MaybeInvalidateRelativeSelectorForRemoval`.
    pub(crate) fn note_relative_removal(&mut self, child: RawNodeId) {
        if !self.tree.nodes.get(child).is_some_and(|n| n.is_element()) {
            return;
        }
        let element = RinchNode::new(child, &self.tree);
        // In the tree, it was on no `:has()` search path: removing it can
        // flip none.
        if element.relative_selector_search_direction().is_empty() {
            return;
        }
        let prev = selectors::Element::prev_sibling_element(&element);
        let next = selectors::Element::next_sibling_element(&element);
        self.sibling_side_effects(element, prev, next);
        self.relative_invalidator(
            element,
            false,
            SiblingTraversalMap::new(element, prev, next),
        )
        .invalidate_relative_selectors_for_dom_mutation(
            true,
            &self.stylist,
            ElementSelectorFlags::empty(),
            DomMutationOperation::Remove,
        );
        self.take_relative_anchors();
    }

    /// The side effect of `element` arriving between, or leaving from
    /// between, `prev` and `next`: a `:has(+ …)` chain through them changed.
    fn sibling_side_effects<'a>(
        &'a self,
        element: RinchNode<'a>,
        prev: Option<RinchNode<'a>>,
        next: Option<RinchNode<'a>>,
    ) {
        for (sibling, operation) in [
            (prev, DomMutationOperation::SideEffectPrevSibling),
            (next, DomMutationOperation::SideEffectNextSibling),
        ] {
            let Some(sibling) = sibling else {
                continue;
            };
            self.relative_invalidator(
                sibling,
                false,
                SiblingTraversalMap::new(element, prev, next),
            )
            .invalidate_relative_selectors_for_dom_mutation(
                false,
                &self.stylist,
                ElementSelectorFlags::empty(),
                operation,
            );
        }
    }

    /// `parent`'s child list changed: restyle the anchors of a `:has()`
    /// that reads a position (`:nth-child()`, `:nth-last-child()`,
    /// `:first-child`, `:last-child`) on any of its children. Gecko's
    /// `MaybeInvalidateRelativeSelectorNthEdgeDependency` and
    /// `…NthDependencyFromSibling`, without their narrowing to the children
    /// whose position moved: every child a `:has()` search visited is looked
    /// up. That walk is skipped unless some `:has()` reads a tree-structural
    /// pseudo-class, so a list built in a document without one costs one
    /// stylist lookup per change, not a walk of its children.
    pub(crate) fn note_relative_child_list_changed(&mut self, parent: RawNodeId) {
        let Some(p) = self.tree.nodes.get_live(parent) else {
            return;
        };
        if !p.is_element() {
            return;
        }
        let reads_structure =
            self.stylist
                .any_applicable_rule_data(RinchNode::new(parent, &self.tree), |data| {
                    !data
                        .relative_invalidation_map_attributes()
                        .ts_state_to_selector
                        .is_empty()
                });
        if !reads_structure {
            return;
        }
        self.tree.perf.add(
            crate::perf::Counter::RelativeInvalidations,
            p.children.len() as u64,
        );
        let searched: Vec<RawNodeId> = p
            .children
            .iter()
            .copied()
            .filter(|&c| {
                let n = &self.tree.nodes[c];
                n.is_element()
                    && !n.is_pseudo_element
                    && !RinchNode::new(c, &self.tree)
                        .relative_selector_search_direction()
                        .is_empty()
            })
            .collect();
        for c in searched {
            self.invalidate_relative_tree_structural(
                c,
                TSStateForInvalidation::NTH
                    | TSStateForInvalidation::NTH_EDGE_FIRST
                    | TSStateForInvalidation::NTH_EDGE_LAST,
            );
        }
        self.take_relative_anchors();
    }

    /// `element`'s `:empty` flipped: restyle the anchors of a `:has()` that
    /// reads it. Gecko's `MaybeInvalidateRelativeSelectorForEmptyDependency`.
    /// Every flip comes through `note_empty_flipped`, the child-list changes
    /// and the text edits alike.
    pub(crate) fn note_relative_empty_flipped(&mut self, element: RawNodeId) {
        if RinchNode::new(element, &self.tree)
            .relative_selector_search_direction()
            .is_empty()
        {
            return;
        }
        self.invalidate_relative_tree_structural(element, TSStateForInvalidation::EMPTY);
        self.take_relative_anchors();
    }

    /// Run the invalidator for the `:has()` dependencies on `state`, a
    /// tree-structural pseudo-class of `id`.
    fn invalidate_relative_tree_structural(&self, id: RawNodeId, state: TSStateForInvalidation) {
        let element = RinchNode::new(id, &self.tree);
        self.relative_invalidator(element, false, SiblingTraversalMap::default())
            .invalidate_relative_selectors_for_this(
                &self.stylist,
                |element, scope, data, quirks_mode, collector| {
                    data.relative_invalidation_map_attributes()
                        .ts_state_to_selector
                        .lookup_with_additional(
                            *element,
                            quirks_mode,
                            None,
                            &[],
                            ElementState::empty(),
                            |dep| {
                                if dep.state.intersects(state) {
                                    collector.add_dependency(&dep.dep, *element, scope);
                                }
                                true
                            },
                        );
                },
            );
    }

    /// Turn the anchors the invalidator reported into style roots, the way
    /// `process_snapshots` turns its own results into them.
    fn take_relative_anchors(&mut self) {
        let anchors = ANCHORS.with(|a| std::mem::take(&mut *a.borrow_mut()));
        for anchor in anchors {
            let Some(node) = self.tree.nodes.get(anchor.id) else {
                continue;
            };
            let hidden = node
                .stylo_element_data
                .borrow()
                .as_ref()
                .is_some_and(|d| d.styles.is_display_none());
            if hidden {
                self.mark_restyle(anchor.id, true);
            } else if anchor.self_or_descendants {
                self.tree.invalidation.style_roots.push(anchor.id);
                self.tree.invalidation.styles_dirty = true;
                self.push_dirty_flags(anchor.id, DirtyFlags::STYLE | DirtyFlags::PAINT);
            }
            if anchor.siblings
                && let Some(p) = self.tree.nodes[anchor.id].parent
            {
                self.tree.nodes[p].style_dirty_descendants.set(true);
                self.tree.invalidation.style_roots.push(p);
                self.tree.invalidation.styles_dirty = true;
            }
        }
    }
}

/// The classes in exactly one of `element`'s current class list and the one
/// its snapshot holds.
pub(super) fn changed_classes(
    element: RinchNode<'_>,
    snapshot: &style::selector_parser::ServoElementSnapshot,
) -> Vec<Atom> {
    let mut old: Vec<Atom> = Vec::new();
    snapshot.each_class(|c: &AtomIdent| old.push(c.0.clone()));
    let mut new: Vec<Atom> = Vec::new();
    element.each_class(|c| new.push(c.0.clone()));
    let mut changed: Vec<Atom> = old.iter().filter(|c| !new.contains(c)).cloned().collect();
    changed.extend(new.iter().filter(|c| !old.contains(c)).cloned());
    changed
}
