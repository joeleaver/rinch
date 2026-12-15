//! `:has()` reading a position: the children a child-list change moved
//! (#3580).
//!
//! A `:has()` whose argument reads a tree-structural pseudo-class
//! (`li:has(> :first-child)`, `ul:has(> :nth-child(3))`) can flip on a child
//! the change did not touch: a row inserted at the top takes `:first-child`
//! from the row that had it, and moves every later row's `:nth-child()`
//! index. The child-list hook runs the relative-selector invalidator for
//! those children, and only those, as Gecko's
//! `MaybeInvalidateRelativeSelectorNthEdgeDependency` and
//! `…NthDependencyFromSibling` do. With the change at index `at` of the
//! parent's child list (the inserted child itself is the insertion hook's,
//! `note_relative_insertion`):
//!
//! - **`:first-child`** (an edge, `NTH_EDGE_FIRST`): the nearest element after
//!   `at`, and only if no element is before `at` — that is the only element
//!   whose first-ness can have moved;
//! - **`:last-child`** (`NTH_EDGE_LAST`): the nearest element before `at`, if
//!   none is after it;
//! - **an index counted from the start** (`:nth-child()`, `:nth-of-type()`,
//!   `:first-of-type`): every element after `at`;
//! - **an index counted from the end** (`:nth-last-child()`,
//!   `:nth-last-of-type()`, `:last-of-type`): every element before `at`;
//! - **`:only-child`, `:only-of-type`**: both sides.
//!
//! Stylo files every non-edge form under one `NTH` state, so the direction
//! is read off the dependencies' selectors ([`PositionReads`]): a document
//! whose only such `:has()` counts from the start pays nothing to append to
//! a list, and one with only `:first-child` / `:last-child` pays at most one
//! element per change. Before #3580 every child a `:has()` search visited
//! was run through the invalidator on every change, so building a list under
//! any structural `:has()` was quadratic.
//!
//! The direction is read per change, over the `:has()` position
//! dependencies alone (a handful in any real sheet), so nothing is cached
//! that a sheet change would have to clear.

use selectors::matching::ElementSelectorFlags;
use selectors::parser::{Component, NthType, RelativeSelector};
use selectors::visitor::SelectorVisitor;
use style::dom::TElement;
use style::invalidation::element::invalidation_map::{
    TSStateDependency, TSStateDependencyMap, TSStateForInvalidation,
};
use style::selector_parser::SelectorImpl;

use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::stylo_impl::RinchNode;

/// A change to a child list, for
/// [`RinchDocument::note_relative_child_list_changed`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum ChildListChange {
    /// A child was just inserted at this index.
    Inserted(usize),
    /// `replace_node` swapped the element at this index for one of the same
    /// name: no index or type index moved, but an `of S` index can have
    /// (#3598).
    SameNameSwap(usize),
    /// The child at this index was removed (or, from a bulk clear, the run
    /// of children starting there).
    Removed(usize),
}

/// What the `:has()` position dependencies that apply to a parent read:
/// which children a change to its list can have moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PositionReads {
    /// `:first-child`.
    first: bool,
    /// `:last-child`.
    last: bool,
    /// An index counted from the start: the elements after the change.
    from_start: bool,
    /// An index counted from the end: the elements before the change.
    from_end: bool,
}

impl PositionReads {
    fn is_empty(self) -> bool {
        self == Self::default()
    }

    /// Add what every dependency in `map` reads.
    fn add_map(&mut self, map: &TSStateDependencyMap) {
        if map.is_empty() {
            return;
        }
        let buckets = std::iter::once(&map.root)
            .chain(map.id_hash.iter().map(|(_, v)| v))
            .chain(map.class_hash.iter().map(|(_, v)| v))
            .chain(map.local_name_hash.values())
            .chain(map.attribute_hash.values())
            .chain(map.namespace_hash.values())
            .chain(std::iter::once(&map.rare_pseudo_classes))
            .chain(std::iter::once(&map.other));
        for dep in buckets.flatten() {
            self.add(dep);
        }
    }

    fn add(&mut self, dep: &TSStateDependency) {
        self.first |= dep.state.contains(TSStateForInvalidation::NTH_EDGE_FIRST);
        self.last |= dep.state.contains(TSStateForInvalidation::NTH_EDGE_LAST);
        if dep.state.contains(TSStateForInvalidation::NTH) {
            let mut dirs = NthDirections::default();
            dep.dep.selector.visit(&mut dirs);
            // A dependency filed under `NTH` with no index found in its
            // selector cannot be narrowed: both sides.
            let unknown = !dirs.from_start && !dirs.from_end;
            self.from_start |= dirs.from_start || unknown;
            self.from_end |= dirs.from_end || unknown;
        }
    }
}

/// The directions the non-edge index pseudo-classes of a selector count in,
/// nested lists and `:has()` arguments included. Reading the whole selector,
/// not only the compound the dependency names, can only add a direction.
#[derive(Default)]
struct NthDirections {
    from_start: bool,
    from_end: bool,
}

impl SelectorVisitor for NthDirections {
    type Impl = SelectorImpl;

    fn visit_simple_selector(&mut self, c: &Component<SelectorImpl>) -> bool {
        let data = match c {
            Component::Nth(data) => data,
            Component::NthOf(data) => data.nth_data(),
            _ => return true,
        };
        // `:first-child` / `:last-child` are filed under their own edge
        // states, which `PositionReads::add` reads directly.
        if data.is_simple_edge() {
            return true;
        }
        match data.ty {
            NthType::Child | NthType::OfType => self.from_start = true,
            NthType::LastChild | NthType::LastOfType => self.from_end = true,
            NthType::OnlyChild | NthType::OnlyOfType => {
                self.from_start = true;
                self.from_end = true;
            }
        }
        true
    }

    fn visit_relative_selector_list(&mut self, list: &[RelativeSelector<SelectorImpl>]) -> bool {
        list.iter().all(|r| r.selector.visit(self))
    }
}

impl RinchDocument {
    /// `parent`'s child list changed: restyle the anchors of a `:has()`
    /// that reads a position (`:nth-child()`, `:nth-last-child()`,
    /// `:first-child`, `:last-child`, their `-of-type` forms, `:only-*`) on
    /// a child whose position the change moved (the module doc says which).
    /// The same for `:nth-child(… of S)`, which the maps do not file, on a
    /// parent matching flagged for one. A parent with no such `:has()`
    /// applying costs one look at the stylist's maps.
    pub(crate) fn note_relative_child_list_changed(
        &mut self,
        parent: RawNodeId,
        change: ChildListChange,
    ) {
        let Some(p) = self.tree.nodes.get_live(parent) else {
            return;
        };
        if !p.is_element() {
            return;
        }
        let mut reads = PositionReads::default();
        let swap = matches!(change, ChildListChange::SameNameSwap(_));
        // `:nth-child(… of S)` is filed under no state, so the maps cannot
        // say a `:has()` reads it; matching one flags the parent (#3598).
        // The flag is set by an `of S` in any rule, so it counts only where
        // some `:has()` applies at all.
        let flags = *p.selector_flags.borrow();
        let mut nth_of = false;
        let may_read_nth_of = flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_NTH_OF);
        if !swap || may_read_nth_of {
            self.stylist
                .any_applicable_rule_data(RinchNode::new(parent, &self.tree), |data| {
                    let map = data.relative_invalidation_map_attributes();
                    nth_of |= may_read_nth_of && map.used;
                    if !swap {
                        reads.add_map(&map.ts_state_to_selector);
                    }
                    false
                });
        }
        if reads.is_empty() && !nth_of {
            return;
        }
        let (before_end, after_start) = match change {
            ChildListChange::Inserted(at) | ChildListChange::SameNameSwap(at) => (at, at + 1),
            ChildListChange::Removed(at) => (at, at),
        };
        let targets = self.moved_positions(parent, before_end, after_start, reads);
        for (id, state) in targets {
            self.invalidate_relative_tree_structural(id, state);
        }
        if nth_of {
            // Every element after the change can have moved in an `S`, and
            // with an `nth-last` form (`HAS_SLOW_SELECTOR`) every one before.
            let reads = PositionReads {
                from_start: true,
                from_end: flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR),
                ..PositionReads::default()
            };
            let targets = self.moved_positions(parent, before_end, after_start, reads);
            for (id, _) in targets {
                self.invalidate_relative_nth_of(RinchNode::new(id, &self.tree));
            }
        }
        self.take_relative_anchors();
    }

    /// The children of `parent` whose position, as `reads` reads it, a change
    /// between `children[..before_end]` and `children[after_start..]` moved,
    /// each with the states to look its dependencies up by. Only children a
    /// `:has()` search visited are answered: no other can reach an anchor.
    /// Each child looked at counts one `relative_invalidations`.
    fn moved_positions(
        &self,
        parent: RawNodeId,
        before_end: usize,
        after_start: usize,
        reads: PositionReads,
    ) -> Vec<(RawNodeId, TSStateForInvalidation)> {
        let children = &self.tree.nodes[parent].children;
        let before = &children[..before_end.min(children.len())];
        let after = &children[after_start.min(children.len())..];
        let mut looked = 0u64;
        let mut is_element = |c: RawNodeId| {
            looked += 1;
            let n = &self.tree.nodes[c];
            n.is_element() && !n.is_pseudo_element
        };
        let mut targets: Vec<(RawNodeId, TSStateForInvalidation)> = Vec::new();
        let add = |targets: &mut Vec<_>, c: RawNodeId, state| {
            if RinchNode::new(c, &self.tree)
                .relative_selector_search_direction()
                .is_empty()
            {
                return;
            }
            match targets.iter_mut().find(|(id, _)| *id == c) {
                Some((_, s)) => *s |= state,
                None => targets.push((c, state)),
            }
        };
        if reads.from_start {
            for &c in after {
                if is_element(c) {
                    add(&mut targets, c, TSStateForInvalidation::NTH);
                }
            }
        }
        if reads.from_end {
            for &c in before {
                if is_element(c) {
                    add(&mut targets, c, TSStateForInvalidation::NTH);
                }
            }
        }
        // The edges: an element's first-ness moves only if nothing is before
        // the change, its last-ness only if nothing is after it. The nearest
        // element on the side asked about is found first, so an append under
        // `:first-child` looks at nothing.
        if reads.first
            && let Some(&next) = after.iter().find(|&&c| is_element(c))
            && !before.iter().rev().any(|&c| is_element(c))
        {
            add(&mut targets, next, TSStateForInvalidation::NTH_EDGE_FIRST);
        }
        if reads.last
            && let Some(&prev) = before.iter().rev().find(|&&c| is_element(c))
            && !after.iter().any(|&c| is_element(c))
        {
            add(&mut targets, prev, TSStateForInvalidation::NTH_EDGE_LAST);
        }
        self.tree
            .perf
            .add(crate::perf::Counter::RelativeInvalidations, looked);
        targets
    }
}
