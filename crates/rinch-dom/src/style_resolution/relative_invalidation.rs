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
//!   handled, or before the next structural edit if that comes first
//!   (`relative_pending.rs`);
//! - **an insertion**, after it, with the search flags the new subtree
//!   inherits from its parent and previous sibling, and the side effect on
//!   the siblings it now separates (`:has(+ .a)`):
//!   [`RinchDocument::note_relative_insertion`];
//! - **a removal**, before the node leaves its parent (the walk up starts at
//!   its parent), with its siblings' side effect:
//!   [`RinchDocument::note_relative_removal`];
//! - **`:nth-child()`, `:first-child` and `:last-child` inside a `:has()`**,
//!   after a child-list change, for the children whose position it moved
//!   (`relative_position.rs`, #3580):
//!   [`RinchDocument::note_relative_child_list_changed`];
//! - **`:empty` inside a `:has()`**, when an element's emptiness flips:
//!   [`RinchDocument::note_relative_empty_flipped`].
//!
//! The invalidator reports each anchor it handled through a plain function
//! pointer, so the anchors are collected in a thread-local and turned into
//! style roots right after each run ([`RinchDocument::take_relative_anchors`]).
//! Every entry point returns at once in a document no `:has()` rule was ever
//! matched in: the search flags are set only by matching one, and the
//! child-list one first asks the stylist which positions any `:has()` reads.
//! Each element looked at or run through the invalidator counts one
//! `relative_invalidations`, which every perf baseline without a `:has()`
//! holds at 0.

use std::cell::RefCell;

use selectors::Element as _;
use selectors::matching::ElementSelectorFlags;
use selectors::parser::{Combinator, Component};
use style::dom::{TElement, TNode};
use style::invalidation::element::invalidation_map::{
    AdditionalRelativeSelectorInvalidationMap, Dependency, DependencyInvalidationKind,
    RelativeDependencyInvalidationKind, TSStateDependency, TSStateForInvalidation,
};
use style::invalidation::element::invalidator::{InvalidationResult, SiblingTraversalMap};
use style::invalidation::element::relative_selector::{
    DomMutationOperation, RelativeSelectorInvalidator,
};
use stylo_dom::ElementState;

use super::relative_adjacency::{each_own_dependency, is_anchor, searches_siblings};
use crate::RinchDocument;
use crate::node::{DirtyFlags, Node, RawNodeId};
use crate::stylo_impl::RinchNode;

/// An anchor the invalidator handled: its id, and what it invalidated.
struct Anchor {
    id: RawNodeId,
    self_or_descendants: bool,
    siblings: bool,
    /// The selector tried on it, if trying it again once the frame's classes
    /// have settled could restyle more (`mid_frame.rs`).
    again: Option<Dependency>,
}

thread_local! {
    /// The anchors [`anchor_invalidated`] reported since the last
    /// [`RinchDocument::take_relative_anchors`].
    static ANCHORS: RefCell<Vec<Anchor>> = const { RefCell::new(Vec::new()) };
}

/// `RelativeSelectorInvalidator::invalidated`: Gecko's
/// `relative_selector_invalidated_at`. The invalidator has already put the
/// restyle hints in place (and the dirty-descendant bits above them); this
/// records the anchor so its style root can be pushed. `rule` is the selector
/// outside the `:has()`, passed on by our fork.
pub(super) fn anchor_invalidated(
    element: RinchNode<'_>,
    rule: &Dependency,
    result: &InvalidationResult,
) {
    // Recorded even when nothing was invalidated: an anchor under `display:
    // none` gets no descendant invalidation from Stylo, which does not enter
    // such a subtree (`state_and_attributes::should_process_descendants`),
    // and rinch styles it anyway (`EveryDescendant`), so
    // `take_relative_anchors` restyles it whole. Its data is still borrowed
    // by the invalidator here, so that is decided there.
    let self_or_descendants = result.has_invalidated_self() || result.has_invalidated_descendants();
    let siblings = result.has_invalidated_siblings();
    // Not matched, or matched by a rule that goes on from the anchor to an
    // element that may not match yet.
    let again = !(self_or_descendants || siblings)
        || element.has_selector_flags(ElementSelectorFlags::ANCHORS_RELATIVE_SELECTOR_NON_SUBJECT);
    ANCHORS.with(|a| {
        a.borrow_mut().push(Anchor {
            id: element.id,
            self_or_descendants,
            siblings,
            again: again.then(|| rule.clone()),
        })
    });
}

impl RinchDocument {
    /// The search-direction flags an element inserted after `prev` into
    /// `parent` takes on: Gecko's `inherit_relative_selector_search_direction`.
    fn inherited_search_direction(
        &self,
        parent: Option<RinchNode<'_>>,
        prev: Option<RinchNode<'_>>,
    ) -> ElementSelectorFlags {
        let from_parent = parent.map_or(ElementSelectorFlags::empty(), |parent| {
            parent.relative_selector_search_direction()
                & ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR
        });
        from_parent | prev.map_or(ElementSelectorFlags::empty(), |prev| self.search_past(prev))
    }

    /// The flags a `:has()` search that went to, or on from, `prev` leaves on
    /// the element after it. A search among siblings can go down into each
    /// one it comes to (`:has(+ .b .c)`), and `prev`, being where it started,
    /// need not say so: only its sibling flag is set. With that one alone, an
    /// element inserted later inside the new one was on no search path
    /// (#4002). Where no `:has()` looks below, the sibling flag stays alone,
    /// so building a row's content costs nothing.
    fn search_past(&self, prev: RinchNode<'_>) -> ElementSelectorFlags {
        let flags = prev.relative_selector_search_direction()
            & ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR_SIBLING;
        if searches_siblings(prev) && self.any_relative_map(|map| map.needs_ancestors_traversal) {
            ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR_SIBLING
        } else {
            flags
        }
    }

    /// Whether `test` holds for the `:has()` map of any stylesheet origin.
    pub(super) fn any_relative_map(
        &self,
        test: impl Fn(&AdditionalRelativeSelectorInvalidationMap) -> bool,
    ) -> bool {
        self.stylist
            .iter_origins()
            .any(|(data, _)| test(data.relative_invalidation_map_attributes()))
    }

    /// The invalidator for a change of `element`.
    pub(super) fn relative_invalidator<'a, 'b>(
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

    /// `child` was just inserted: restyle the anchors whose `:has()` it can
    /// complete, and those its arrival between two siblings can change
    /// (`:has(+ .a)` on the one before it). `at` is its index in its
    /// parent's child list. Gecko's
    /// `MaybeInvalidateRelativeSelectorForInsertion`.
    pub(crate) fn note_relative_insertion(&mut self, child: RawNodeId, at: usize) {
        if !self.tree.nodes.get(child).is_some_and(|n| n.is_element()) {
            return;
        }
        let element = RinchNode::new(child, &self.tree);
        let (is_anchor, inherited) = {
            let prev = element.prev_sibling_element_at(at);
            (
                is_anchor(element) && searches_siblings(element),
                self.inherited_search_direction(TElement::traversal_parent(&element), prev),
            )
        };
        // An anchor itself, of a `:has()` that reads its later siblings:
        // they are others now. A browser styles an inserted element from
        // scratch; one moved within its parent keeps its style here (#914).
        if is_anchor {
            self.mark_restyle(child, true);
        }
        if inherited.is_empty() {
            return;
        }
        self.sibling_side_effects(child, at);
        let element = RinchNode::new(child, &self.tree);
        self.relative_invalidator(element, false, SiblingTraversalMap::default())
            .invalidate_relative_selectors_for_dom_mutation(
                true,
                &self.stylist,
                inherited,
                DomMutationOperation::Insert,
            );
        self.relative_without_shortcuts(element, SiblingTraversalMap::default());
        self.take_relative_anchors();
    }

    /// `child` is about to leave its parent: restyle the anchors whose
    /// `:has()` it, or anything under it, can be completing, and those the
    /// siblings it separated can change. `at` is its index in its parent's
    /// child list, which the caller has: looked up here, taking out every row
    /// of a list searched it for each (#3995). Runs while `child` is still in
    /// the list, so the walk up starts from its parent; the traversal map gives
    /// the invalidator the sibling links as they will be. Gecko's
    /// `MaybeInvalidateRelativeSelectorForRemoval`.
    pub(crate) fn note_relative_removal(&mut self, child: RawNodeId, at: usize) {
        if !self.tree.nodes.get(child).is_some_and(|n| n.is_element()) {
            return;
        }
        self.note_relative_pending();
        let element = RinchNode::new(child, &self.tree);
        // In the tree, it was on no `:has()` search path: removing it can
        // flip none.
        if element.relative_selector_search_direction().is_empty() {
            return;
        }
        self.sibling_side_effects(child, at);
        let element = RinchNode::new(child, &self.tree);
        let prev = element.prev_sibling_element_at(at);
        let next = element.next_sibling_element_at(at);
        match (prev, next) {
            (Some(prev), Some(next)) => self.search_goes_on(prev, next),
            (None, Some(next)) => search_goes_on_to_first(element, next),
            _ => {}
        }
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
        self.relative_without_shortcuts(element, SiblingTraversalMap::new(element, prev, next));
        self.take_relative_anchors();
    }

    /// The side effect of `child`, at `at` in its parent's list, arriving
    /// between or leaving from between two siblings: a `:has(+ …)` chain
    /// through them changed. Each is run with the other as its neighbour,
    /// though `child` stands between them in the list now.
    fn sibling_side_effects(&mut self, child: RawNodeId, at: usize) {
        let element = RinchNode::new(child, &self.tree);
        let (Some(prev), Some(next)) = (
            element.prev_sibling_element_at(at),
            element.next_sibling_element_at(at),
        ) else {
            return;
        };
        // Their own indices, found from `at`: a search of the list for each
        // would make every change cost the list's length.
        let parent = element.node().parent.expect("in a child list");
        let list = &self.tree.nodes[parent].children;
        let before = |id| (0..at).rev().find(|&i| list[i] == id);
        let after = |id| (at + 1..list.len()).find(|&i| list[i] == id);
        let before_prev = before(prev.id).and_then(|i| prev.prev_sibling_element_at(i));
        let after_next = after(next.id).and_then(|i| next.next_sibling_element_at(i));
        self.relative_invalidator(
            prev,
            false,
            SiblingTraversalMap::new(prev, before_prev, Some(next)),
        )
        .invalidate_relative_selectors_for_dom_mutation(
            false,
            &self.stylist,
            ElementSelectorFlags::empty(),
            DomMutationOperation::SideEffectPrevSibling,
        );
        let anchors = self.relative_adjacency(prev, next, after_next);
        self.take_relative_anchors();
        self.restyle_anchors(parent, &anchors);
    }

    /// `top` arrived or is leaving with its subtree: run the `:has()`
    /// dependencies Stylo's shortcuts for such a change lose (#4002).
    ///
    /// - An element below `top` that can end the same argument as `top`
    ///   itself: `.b.c` around a `.b.c`, for `.a:has(.b .c)`, or `.c` around
    ///   a `.b.c`, for `.a:has(.b.c)`. Stylo folds the two into `top`'s
    ///   (`insert_invalidation`), then judges the pair by `top` alone: `top`
    ///   has no `.b` above it, or is none itself, so neither counts.
    /// - `top` itself, in a chain of siblings (`+ .b ~ .c`). Stylo lets the
    ///   sibling before it stand in for it if that one matches the same part,
    ///   though the anchor can be one it does not serve (`can_be_ignored`).
    ///
    /// Here each is run for itself, with no shortcut. `siblings` are `top`'s
    /// after the change. An argument of one class, id, type or attribute name
    /// needs neither: `top` matches it whenever it is filed under it. Run
    /// before [`Self::take_relative_anchors`].
    fn relative_without_shortcuts<'a>(
        &'a self,
        top: RinchNode<'a>,
        siblings: SiblingTraversalMap<RinchNode<'a>>,
    ) {
        let quirks_mode = self.stylist.quirks_mode();
        let mut ends: Vec<*const Dependency> = Vec::new();
        let mut chained: Vec<*const Dependency> = Vec::new();
        self.stylist
            .for_each_cascade_data_with_scope(top, |data, _| {
                if !data.relative_invalidation_map_attributes().used {
                    return;
                }
                each_own_dependency(top, data, quirks_mode, |dep| {
                    let argument = Argument::of(dep);
                    if dep.selector_offset == 0 && argument.can_end_below(dep) {
                        ends.push(dep);
                    }
                    if argument.sibling_chain {
                        chained.push(dep);
                    }
                });
            });
        if top.first_element_child().is_none() {
            ends.clear();
        }
        if ends.is_empty() && chained.is_empty() {
            return;
        }
        self.relative_invalidator(top, false, siblings)
            .invalidate_relative_selectors_for_this(
                &self.stylist,
                |top, scope, data, quirks_mode, collector| {
                    let mut add = |element: RinchNode<'a>, wanted: &[*const Dependency]| {
                        each_own_dependency(element, data, quirks_mode, |dep| {
                            if wanted.contains(&std::ptr::from_ref(dep)) {
                                collector.add_dependency(dep, element, scope);
                            }
                        });
                    };
                    if !chained.is_empty() {
                        add(*top, &chained);
                    }
                    if !ends.is_empty() {
                        for node in top.as_node().dom_descendants() {
                            if let Some(below) = node.as_element() {
                                add(below, &ends);
                            }
                        }
                    }
                },
            );
    }

    /// Whether Stylo's bloom filter may reject a `:has()`: none that it could
    /// reject looks among the anchor's siblings
    /// (`RinchNode::add_element_unique_hashes`). It rejects by an id, class,
    /// attribute name, type or namespace of the last compound, so by one the
    /// maps read here hold. A `:has()` that looks at the next sibling alone
    /// (`+ .b`) is never tried against it.
    pub(super) fn has_filter_allowed(&self) -> bool {
        self.stylist.iter_origins().all(|(data, _)| {
            let extra = data.relative_invalidation_map_attributes();
            if !extra.used {
                return true;
            }
            let map = data.relative_selector_invalidation_map();
            let ids = map.id_to_selector.iter().flat_map(|(_, deps)| deps);
            let classes = map.class_to_selector.iter().flat_map(|(_, deps)| deps);
            !ids.chain(classes)
                .chain(map.other_attribute_affecting_selectors.values().flatten())
                .chain(extra.type_to_selector.values().flatten())
                .chain(&extra.any_to_selector)
                .any(searches_among_siblings)
        })
    }

    /// Restyle `anchors`, children of `parent`, and what a rule reaches from
    /// them.
    fn restyle_anchors(&mut self, parent: RawNodeId, anchors: &[RawNodeId]) {
        for &anchor in anchors {
            self.mark_restyle(anchor, true);
            if tries_later_siblings(RinchNode::new(parent, &self.tree)) {
                self.mark_later_siblings(anchor, true);
            }
        }
    }

    /// The element between `prev` and `next` is leaving: a `:has()` search
    /// that stopped at it (`+`, or a match) would go on to `next` now, so
    /// `next` carries the flags such a search leaves, as an inserted element
    /// does. Without them a second change in the same frame, `next` leaving
    /// too, was taken for one no search could see.
    fn search_goes_on(&self, prev: RinchNode<'_>, next: RinchNode<'_>) {
        if !searches_siblings(prev) {
            return;
        }
        let flags = self.search_past(prev);
        if next.relative_selector_search_direction().contains(flags) {
            return;
        }
        next.apply_selector_flags(flags);
        if flags.contains(ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR) {
            for node in next.as_node().dom_descendants() {
                if let Some(e) = node.as_element() {
                    e.apply_selector_flags(flags);
                }
            }
        }
    }

    /// `element`'s `:empty` flipped: restyle the anchors of a `:has()` that
    /// reads it. Gecko's `MaybeInvalidateRelativeSelectorForEmptyDependency`.
    /// Every flip comes through `note_empty_flipped`, the child-list changes
    /// and the text edits alike.
    pub(crate) fn note_relative_empty_flipped(&mut self, element: RawNodeId) {
        // A text edit comes with nothing run yet; for a child-list change
        // this finds nothing waiting.
        self.note_relative_pending();
        if RinchNode::new(element, &self.tree)
            .relative_selector_search_direction()
            .is_empty()
        {
            return;
        }
        self.invalidate_relative_tree_structural(element, TSStateForInvalidation::EMPTY, |_| true);
        self.take_relative_anchors();
    }

    /// Run the invalidator for the `:has()` dependencies on `state`, a
    /// tree-structural pseudo-class of `id`, that `keep` accepts.
    pub(super) fn invalidate_relative_tree_structural(
        &self,
        id: RawNodeId,
        state: TSStateForInvalidation,
        keep: impl Fn(&TSStateDependency) -> bool,
    ) {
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
                                if dep.state.intersects(state) && keep(dep) {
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
    pub(super) fn take_relative_anchors(&mut self) {
        let anchors = ANCHORS.with(|a| std::mem::take(&mut *a.borrow_mut()));
        // An edit with changes waiting: some may be undone before the resolve.
        // (The resolve itself takes the list first.)
        let mid_frame = !self.snapshot_ids.is_empty();
        for anchor in anchors {
            if mid_frame && let Some(rule) = anchor.again {
                self.mid_frame.pass_over(anchor.id, rule);
            }
            let Some(node) = self.tree.nodes.get(anchor.id) else {
                continue;
            };
            if is_hidden(node) {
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
            self.restyle_hidden_reached_from(anchor.id);
        }
    }

    /// A rule that goes on from the anchor `id` (`body:has(.a) .b`) can reach
    /// an element under a `display: none` one, below the anchor or its later
    /// siblings. Stylo's invalidator does not enter those, and rinch keeps
    /// them styled, so each is restyled whole (#4002).
    fn restyle_hidden_reached_from(&mut self, id: RawNodeId) {
        let nodes = &self.tree.nodes;
        let node = &nodes[id];
        if !node
            .selector_flags
            .borrow()
            .contains(ElementSelectorFlags::ANCHORS_RELATIVE_SELECTOR_NON_SUBJECT)
        {
            return;
        }
        let mut stack = node.children.to_vec();
        if let Some(parent) = node.parent.and_then(|p| nodes.get(p))
            && parent
                .selector_flags
                .borrow()
                .contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS)
        {
            stack.extend(parent.children.iter().rev().take_while(|&&c| c != id));
        }
        let mut hidden = Vec::new();
        while let Some(id) = stack.pop() {
            let Some(node) = nodes.get(id).filter(|n| n.is_element()) else {
                continue;
            };
            if is_hidden(node) {
                hidden.push(id);
            } else {
                stack.extend(node.children.iter().copied());
            }
        }
        for id in hidden {
            self.mark_restyle(id, true);
        }
    }
}

/// Whether a sibling selector was tried on a child of `parent`.
pub(super) fn tries_later_siblings(parent: RinchNode<'_>) -> bool {
    parent
        .node()
        .selector_flags
        .borrow()
        .contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS)
}

/// `first`, the first element of its parent, is leaving, and `next` is the
/// first then. A search below an ancestor that stopped at `first`, a match,
/// would stop at `next` now if that one matches as well, and Stylo then
/// leaves the anchor alone (`can_be_ignored`): no search is made that would
/// flag `next`. Unflagged, its own removal was taken for one no search could
/// see, and the anchor kept a style nothing completed any more (#4005). What
/// is below `next` needs no flag: the search stops above it.
fn search_goes_on_to_first(first: RinchNode<'_>, next: RinchNode<'_>) {
    let flags = first.relative_selector_search_direction()
        & ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR;
    if !next.relative_selector_search_direction().contains(flags) {
        next.apply_selector_flags(flags);
    }
}

/// The shape of a `:has()` argument.
#[derive(Default)]
struct Argument {
    /// How many compounds it has: 2 in `+ .b .c`.
    compounds: usize,
    /// Whether two of them are joined as siblings, as in `.b + .c`.
    sibling_chain: bool,
    /// Whether the last compound is one part that every element filed under
    /// it matches: `.b`, `#b`, `p`, `[b]` or `*`.
    plain_end: bool,
}

impl Argument {
    /// The argument `dep` is a part of, or nothing for one of a selector
    /// nested in an argument.
    fn of(dep: &Dependency) -> Self {
        let mut argument = Self::default();
        if !matches!(
            dep.invalidation_kind(),
            DependencyInvalidationKind::Relative(_)
        ) {
            return argument;
        }
        let mut end = dep.selector.iter();
        argument.plain_end = matches!(
            (end.next(), end.next()),
            (
                Some(
                    Component::Class(_)
                        | Component::ID(_)
                        | Component::LocalName(_)
                        | Component::AttributeInNoNamespaceExists { .. }
                        | Component::ExplicitUniversalType
                ),
                None
            )
        );
        // From the last compound to the anchor, whose combinator is the one
        // the argument starts with.
        let mut compounds = dep.selector.iter();
        let mut before = None;
        loop {
            while compounds.next().is_some() {}
            let Some(combinator) = compounds.next_sequence() else {
                return argument;
            };
            argument.compounds += 1;
            argument.sibling_chain |= before.is_some_and(|c: Combinator| c.is_sibling());
            before = Some(combinator);
        }
    }

    /// Whether an element below the top of a subtree can complete this
    /// argument, ending it as `dep` does, where the top, filed under `dep`
    /// too, does not. Not where the argument's end is a child or a sibling of
    /// the anchor (`> .b.c`): that is the top alone.
    fn can_end_below(&self, dep: &Dependency) -> bool {
        use RelativeDependencyInvalidationKind as Kind;
        matches!(
            dep.invalidation_kind(),
            DependencyInvalidationKind::Relative(
                Kind::Ancestors | Kind::AncestorPrevSibling | Kind::AncestorEarlierSibling
            )
        ) && !(self.compounds == 1 && self.plain_end)
    }
}

/// Whether `dep` is of a `:has()` argument that looks at the anchor's later
/// siblings, or below one of them: itself, or as part of a selector nested in
/// the argument (`~ :is(.b)`).
fn searches_among_siblings(dep: &Dependency) -> bool {
    use RelativeDependencyInvalidationKind as Kind;
    match dep.invalidation_kind() {
        DependencyInvalidationKind::Relative(kind) => matches!(
            kind,
            Kind::EarlierSibling | Kind::AncestorPrevSibling | Kind::AncestorEarlierSibling
        ),
        _ => dep
            .next
            .as_ref()
            .is_some_and(|next| next.slice().iter().any(searches_among_siblings)),
    }
}

/// Whether `node` was last styled `display: none`.
fn is_hidden(node: &Node) -> bool {
    node.stylo_element_data
        .borrow()
        .as_ref()
        .is_some_and(|d| d.styles.is_display_none())
}
