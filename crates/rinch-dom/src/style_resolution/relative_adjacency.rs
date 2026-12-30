//! `:has()` across a `+`: two siblings that became neighbours, or stopped
//! being, because an element between them left or arrived (#4002).
//!
//! `.a:has(+ .b)`, `.a:has(+ .b .c)` and `div:has(> .b + .c)` can flip on a
//! change to neither element of the pair. Every match that runs through the
//! pair crosses a `+` there, so the later element matches the compound right
//! of one. That is what is looked up: each `:has()` dependency of the later
//! element whose compound a `+` precedes. The anchor is then the pair's
//! parent or above, or the earlier element or one before it, and the search
//! flags lead there.
//!
//! Stylo's own hook for this (`DomMutationOperation::SideEffectNextSibling`)
//! takes only the dependencies of a `:has()` that is one compound behind a
//! `+`, so `:has(+ .b ~ .c)`, `:has(+ .b .c)` and `:has(+ :last-child)` kept
//! a style they had lost, or never got it.

use style::context::QuirksMode;
use style::dom::{TElement, TNode};
use style::invalidation::element::invalidation_map::{
    Dependency, DependencyInvalidationKind, RelativeDependencyInvalidationKind,
};
use style::invalidation::element::invalidator::SiblingTraversalMap;
use style::stylist::CascadeData;
use stylo_dom::ElementState;

use selectors::Element;
use selectors::matching::ElementSelectorFlags;
use selectors::parser::Combinator;

use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::stylo_impl::RinchNode;

impl RinchDocument {
    /// `next` became, or stopped being, the element right after `prev`: run
    /// `next`'s `:has()` dependencies behind a `+` through the invalidator,
    /// with the two as neighbours. Answers the elements among `prev` and
    /// those before it to restyle outright, with the invalidator's own
    /// anchors left for `take_relative_anchors`.
    pub(super) fn relative_adjacency<'a>(
        &'a self,
        prev: RinchNode<'a>,
        next: RinchNode<'a>,
        after_next: Option<RinchNode<'a>>,
    ) -> Vec<RawNodeId> {
        let quirks_mode = self.stylist.quirks_mode();
        // An anchor whose argument ends below the siblings (`+ .b .c`):
        // Stylo walks up to it from the `.c`, and `next` is the `.b`.
        let (mut at_prev, mut before) = (false, false);
        let mut any = false;
        self.stylist
            .for_each_cascade_data_with_scope(next, |data, _| {
                if !data.relative_invalidation_map_attributes().used {
                    return;
                }
                each_own_dependency(next, data, quirks_mode, |dep| {
                    match behind_next_sibling(dep) {
                        Some(RelativeDependencyInvalidationKind::AncestorPrevSibling) => {
                            at_prev = true;
                            any = true;
                        }
                        Some(RelativeDependencyInvalidationKind::AncestorEarlierSibling) => {
                            before = true;
                            any = true;
                        }
                        Some(_) => any = true,
                        None => {}
                    }
                });
            });
        if !any {
            return Vec::new();
        }
        self.relative_invalidator(
            next,
            false,
            SiblingTraversalMap::new(next, Some(prev), after_next),
        )
        .invalidate_relative_selectors_for_this(
            &self.stylist,
            |element, scope, data, quirks_mode, collector| {
                each_own_dependency(*element, data, quirks_mode, |dep| {
                    if behind_next_sibling(dep).is_some() {
                        collector.add_dependency(dep, *element, scope);
                    }
                });
            },
        );
        anchors_from(prev, at_prev, before)
    }

    /// The anchors among `prev` and those before it that something below
    /// `top`, the element after it, can complete, if `top` ends such a
    /// `:has()` argument itself.
    pub(super) fn anchors_before_subtree(
        &self,
        prev: RinchNode<'_>,
        top: RinchNode<'_>,
    ) -> Vec<RawNodeId> {
        let own = self.ancestor_sibling_kinds(top);
        let (mut at_prev, mut before) = (false, false);
        if own != (false, false) {
            for node in top.as_node().dom_descendants() {
                if let Some(e) = node.as_element() {
                    let below = self.ancestor_sibling_kinds(e);
                    at_prev |= own.0 && below.0;
                    before |= own.1 && below.1;
                    if (at_prev, before) == own {
                        break;
                    }
                }
            }
        }
        anchors_from(prev, at_prev, before)
    }

    /// Whether `element` can end a `:has()` argument that goes down from the
    /// anchor's next sibling (`+ .b .c`), and from any later one (`~ .b .c`).
    fn ancestor_sibling_kinds(&self, element: RinchNode<'_>) -> (bool, bool) {
        let (mut next, mut later) = (false, false);
        self.stylist
            .for_each_cascade_data_with_scope(element, |data, _| {
                if !data.relative_invalidation_map_attributes().used {
                    return;
                }
                each_own_dependency(element, data, self.stylist.quirks_mode(), |dep| {
                    match dep.invalidation_kind() {
                        DependencyInvalidationKind::Relative(
                            RelativeDependencyInvalidationKind::AncestorPrevSibling,
                        ) => next = true,
                        DependencyInvalidationKind::Relative(
                            RelativeDependencyInvalidationKind::AncestorEarlierSibling,
                        ) => later = true,
                        _ => {}
                    }
                });
            });
        (next, later)
    }
}

/// The anchors of a sibling search: `prev`, if `at_prev`, and with `before`
/// those before it too.
fn anchors_from(prev: RinchNode<'_>, at_prev: bool, before: bool) -> Vec<RawNodeId> {
    let mut anchors = Vec::new();
    let mut at = (at_prev || before).then_some(prev);
    while let Some(e) = at {
        if !searches_siblings(e) {
            break;
        }
        if is_anchor(e) {
            anchors.push(e.id);
        }
        at = before.then(|| e.prev_sibling_element()).flatten();
    }
    anchors
}

/// Whether a `:has()` was ever tried with `element` as its anchor.
pub(super) fn is_anchor(element: RinchNode<'_>) -> bool {
    element.node().selector_flags.borrow().intersects(
        ElementSelectorFlags::ANCHORS_RELATIVE_SELECTOR
            | ElementSelectorFlags::ANCHORS_RELATIVE_SELECTOR_NON_SUBJECT,
    )
}

/// Whether a `:has()` search went to, or on from, `element` among its
/// siblings.
pub(super) fn searches_siblings(element: RinchNode<'_>) -> bool {
    element
        .relative_selector_search_direction()
        .contains(ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_SIBLING)
}

/// How `dep` leads to its anchor, if a `+` stands before its compound: one
/// inside the `:has()` argument, or the one the argument starts with.
fn behind_next_sibling(dep: &Dependency) -> Option<RelativeDependencyInvalidationKind> {
    let DependencyInvalidationKind::Relative(kind) = dep.invalidation_kind() else {
        return None;
    };
    let mut compound = dep.selector.iter_from(dep.selector_offset);
    while compound.next().is_some() {}
    (compound.next_sequence() == Some(Combinator::NextSibling)).then_some(kind)
}

/// Each `:has()` dependency `data` files `element` under: by its id,
/// classes, custom states, attribute names, state, tree-structural state,
/// type, and the universal ones. Stylo's
/// `collect_all_dependencies_for_element`, with no dependency skipped.
fn each_own_dependency<'a>(
    element: RinchNode<'_>,
    data: &'a CascadeData,
    quirks_mode: QuirksMode,
    mut f: impl FnMut(&'a Dependency),
) {
    let map = data.relative_selector_invalidation_map();
    let extra = data.relative_invalidation_map_attributes();
    if let Some(id) = element.id() {
        map.id_to_selector
            .get(id, quirks_mode)
            .into_iter()
            .flatten()
            .for_each(&mut f);
    }
    element.each_class(|class| {
        map.class_to_selector
            .get(class, quirks_mode)
            .into_iter()
            .flatten()
            .for_each(&mut f);
    });
    element.each_custom_state(|state| {
        map.custom_state_affecting_selectors
            .get(state)
            .into_iter()
            .flatten()
            .for_each(&mut f);
    });
    element.each_attr_name(|name| {
        map.other_attribute_affecting_selectors
            .get(name)
            .into_iter()
            .flatten()
            .for_each(&mut f);
    });
    let state = element.state();
    map.state_affecting_selectors.lookup_with_additional(
        element,
        quirks_mode,
        None,
        &[],
        ElementState::empty(),
        |dep| {
            if dep.state.intersects(state) {
                f(&dep.dep);
            }
            true
        },
    );
    extra.ts_state_to_selector.lookup_with_additional(
        element,
        quirks_mode,
        None,
        &[],
        ElementState::empty(),
        |dep| {
            f(&dep.dep);
            true
        },
    );
    extra
        .type_to_selector
        .get(element.local_name())
        .into_iter()
        .flatten()
        .for_each(&mut f);
    extra.any_to_selector.iter().for_each(f);
}
