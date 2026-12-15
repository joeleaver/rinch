//! `:has()` invalidation over every dependency an element has, for the two
//! cases where Stylo's own gathering misses one.
//!
//! **An element arriving or leaving at the front of its siblings** (#3598).
//! Stylo's DOM-mutation invalidator skips a dependency of the mutated element
//! when a sibling can "stand in" for it: under `:has(> .a ~ .b)`, an `.a`
//! removed after another `.a` changes nothing, since the one before it still
//! reaches every `.b` it did. The stand-in is the previous sibling, and when
//! there is none, the **next** one (`OptimizationContext::can_be_ignored`).
//! That fallback is unsound for a sibling combinator: the next sibling is on
//! the far side of the combinator, so it cannot reach what the mutated
//! element did, and it may be the very element the mutated one paired with.
//! Under `div:has(> .x + .y)`, removing the first child of `[.x, .x.y]` took
//! the match away, yet `.x.y` matches `.x` and was taken as the stand-in, so
//! the anchor kept its style; inserting an `.x.y` before an `.x.y` made a
//! match that was skipped the same way. The host cannot turn that one
//! optimization off, so in exactly that position (no previous sibling
//! element, and a next one) it also runs, unoptimized, each dependency the
//! element itself has whose compound a sibling combinator follows: the only
//! ones the stand-in can wrongly skip (a compound an ancestor combinator
//! follows is skipped on purpose, its subtree walked anyway; a rightmost
//! one's stand-in under the same anchor is sound; an indexed one is never
//! skipped). The element's subtree needs nothing more: Stylo never
//! optimizes a descendant's dependencies.
//!
//! **A child whose `:nth-child(… of S)` index a change moved** (#3598).
//! Stylo files `of S` under no tree-structural state, so the position hook
//! (`relative_position.rs`) cannot look it up the way it does a plain
//! `:nth-child()`; it runs each moved child's dependencies whose selector
//! holds an `of S` instead.
//!
//! The gathering is Stylo's own (`collect_all_dependencies_for_element`)
//! without the skip.

use selectors::parser::Component;
use selectors::visitor::SelectorVisitor;
use style::context::QuirksMode;
use style::dom::TElement;
use style::invalidation::element::invalidation_map::Dependency;
use style::invalidation::element::invalidator::SiblingTraversalMap;
use style::selector_parser::SelectorImpl;
use style::stylist::CascadeData;
use stylo_dom::ElementState;

use crate::RinchDocument;
use crate::stylo_impl::RinchNode;

impl RinchDocument {
    /// `element` is arriving or leaving with no previous sibling element and
    /// `next` after it: run every one of its own `:has()` dependencies
    /// through the invalidator, with no stand-in skipped. The caller has
    /// already run Stylo's mutation invalidator and checked that a `:has()`
    /// search visits `element`.
    pub(super) fn invalidate_relative_first_child<'a>(
        &'a self,
        element: RinchNode<'a>,
        next: Option<RinchNode<'a>>,
        map: SiblingTraversalMap<RinchNode<'a>>,
    ) {
        if next.is_some() {
            self.invalidate_relative_own(element, map, before_a_sibling_combinator);
        }
    }

    /// `element`'s `:nth-child(… of S)` index moved: run its `:has()`
    /// dependencies whose selector holds an `of S`.
    pub(super) fn invalidate_relative_nth_of(&self, element: RinchNode<'_>) {
        self.invalidate_relative_own(element, SiblingTraversalMap::default(), holds_nth_of);
    }

    /// Run every `:has()` dependency of `element` that `keep` accepts
    /// through the invalidator, unoptimized. An element with none costs no
    /// invalidator run (and counts no `relative_invalidations`).
    fn invalidate_relative_own<'a>(
        &'a self,
        element: RinchNode<'a>,
        map: SiblingTraversalMap<RinchNode<'a>>,
        keep: fn(&Dependency) -> bool,
    ) {
        let quirks_mode = self.stylist.quirks_mode();
        let mut any = false;
        self.stylist
            .for_each_cascade_data_with_scope(element, |data, _| {
                if !any && data.relative_invalidation_map_attributes().used {
                    each_own_dependency(element, data, quirks_mode, |dep| any |= keep(dep));
                }
            });
        if !any {
            return;
        }
        self.relative_invalidator(element, false, map)
            .invalidate_relative_selectors_for_this(
                &self.stylist,
                |element, scope, data, quirks_mode, collector| {
                    each_own_dependency(*element, data, quirks_mode, |dep| {
                        if keep(dep) {
                            collector.add_dependency(dep, *element, scope);
                        }
                    });
                },
            );
    }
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

/// Whether a sibling combinator (`+`, `~`) follows `dep`'s compound: the
/// dependencies `can_be_ignored` may skip for a next-sibling stand-in.
fn before_a_sibling_combinator(dep: &Dependency) -> bool {
    dep.selector_offset > 0
        && dep
            .selector
            .combinator_at_match_order(dep.selector_offset - 1)
            .is_sibling()
}

/// Whether `dep`'s selector holds a `:nth-child(… of S)` or
/// `:nth-last-child(… of S)`.
fn holds_nth_of(dep: &Dependency) -> bool {
    struct FindNthOf(bool);
    impl SelectorVisitor for FindNthOf {
        type Impl = SelectorImpl;
        fn visit_simple_selector(&mut self, c: &Component<SelectorImpl>) -> bool {
            self.0 |= matches!(c, Component::NthOf(_));
            !self.0
        }
    }
    let mut find = FindNthOf(false);
    dep.selector.visit(&mut find);
    find.0
}
