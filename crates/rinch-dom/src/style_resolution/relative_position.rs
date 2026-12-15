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
//!
//! **`:nth-child(… of S)` and `:nth-last-child(… of S)`** are filed under no
//! state, so the maps cannot say a `:has()` reads one, and the parent's
//! selector flags are set by an `of S` (and a counting-from-the-end form) in
//! any rule. Which directions an `of S` inside some `:has()` argument counts
//! in is therefore read once per stylist rebuild ([`NthOfInHas`], #3605): a
//! page whose `:has()` rules hold no `of S` walks no children for one,
//! whatever its ordinary rules use, and one whose only such `:has()` counts
//! from the start walks no children before an append, even beside a plain
//! `:nth-last-child()`.

use selectors::matching::ElementSelectorFlags;
use selectors::parser::{Component, NthType, RelativeSelector};
use selectors::visitor::SelectorVisitor;
use style::dom::TElement;
use style::invalidation::element::invalidation_map::{
    Dependency, TSStateDependency, TSStateDependencyMap, TSStateForInvalidation,
};
use style::selector_map::SelectorMap;
use style::selector_parser::SelectorImpl;
use style::stylist::{CascadeData, Stylist};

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
        for dep in selector_map_entries(map) {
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

/// Every entry of a Stylo selector map, in no particular order.
fn selector_map_entries<T>(map: &SelectorMap<T>) -> impl Iterator<Item = &T> {
    std::iter::once(&map.root)
        .chain(map.id_hash.iter().map(|(_, v)| v))
        .chain(map.class_hash.iter().map(|(_, v)| v))
        .chain(map.local_name_hash.values())
        .chain(map.attribute_hash.values())
        .chain(map.namespace_hash.values())
        .chain(std::iter::once(&map.rare_pseudo_classes))
        .chain(std::iter::once(&map.other))
        .flatten()
}

/// The directions the `:nth-child(… of S)` / `:nth-last-child(… of S)` inside
/// some `:has()` argument count in, over every origin's rules (#3605). Read
/// once per stylist rebuild ([`Self::of_stylist`]) into
/// [`RinchDocument::nth_of_in_has`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NthOfInHas {
    /// An `of S` index counted from the start: the elements after a change.
    from_start: bool,
    /// An `of S` index counted from the end: the elements before a change.
    from_end: bool,
}

impl NthOfInHas {
    /// Both directions: what is assumed before the first rebuild has been
    /// read.
    pub(crate) const ALL: Self = Self {
        from_start: true,
        from_end: true,
    };

    /// Read off every `:has()` dependency of `stylist`'s cascade data. Every
    /// compound of a `:has()` argument is filed in one of these maps with the
    /// whole argument as its selector (Stylo's
    /// `RelativeSelectorDependencyCollector`: a compound with nothing to key
    /// it by goes to `type_to_selector` or `any_to_selector`), so visiting the
    /// selectors finds each `of S` an argument holds. The one exception is a
    /// compound holding `:scope`, filed with the scope dependencies; inside a
    /// `:has()` argument that compound can never match (no element there is
    /// the scope root), so there is no `of S` index for it to miss.
    pub(crate) fn of_stylist(stylist: &Stylist) -> Self {
        let mut dirs = NthDirections {
            of_s_only: true,
            ..NthDirections::default()
        };
        for (data, _) in stylist.iter_origins() {
            for dep in relative_dependencies(data) {
                dep.selector.visit(&mut dirs);
                if dirs.from_start && dirs.from_end {
                    return Self::ALL;
                }
            }
        }
        Self {
            from_start: dirs.from_start,
            from_end: dirs.from_end,
        }
    }

    fn is_empty(self) -> bool {
        !self.from_start && !self.from_end
    }
}

/// Every dependency Stylo filed for the `:has()` arguments of `data`'s rules.
fn relative_dependencies(data: &CascadeData) -> impl Iterator<Item = &Dependency> {
    let map = data.relative_selector_invalidation_map();
    let more = data.relative_invalidation_map_attributes();
    let in_vecs = map
        .class_to_selector
        .iter()
        .map(|(_, v)| v)
        .chain(map.id_to_selector.iter().map(|(_, v)| v))
        .chain(map.other_attribute_affecting_selectors.values())
        .chain(map.custom_state_affecting_selectors.values())
        .chain(more.type_to_selector.values())
        .chain(std::iter::once(&more.any_to_selector))
        .flatten();
    in_vecs
        .chain(selector_map_entries(&map.state_affecting_selectors).map(|d| &d.dep))
        .chain(map.document_state_selectors.iter().map(|d| &d.dependency))
        .chain(selector_map_entries(&more.ts_state_to_selector).map(|d| &d.dep))
}

/// The directions the non-edge index pseudo-classes of a selector count in,
/// nested lists and `:has()` arguments included. Reading the whole selector,
/// not only the compound the dependency names, can only add a direction.
#[derive(Default)]
struct NthDirections {
    from_start: bool,
    from_end: bool,
    /// Only `:nth-child(… of S)` / `:nth-last-child(… of S)` count
    /// ([`NthOfInHas`]).
    of_s_only: bool,
}

impl SelectorVisitor for NthDirections {
    type Impl = SelectorImpl;

    fn visit_simple_selector(&mut self, c: &Component<SelectorImpl>) -> bool {
        let data = match c {
            // `:first-child` / `:last-child` are filed under their own edge
            // states, which `PositionReads::add` reads directly.
            Component::Nth(data) if !self.of_s_only && !data.is_simple_edge() => data,
            // An `of S` form counts whatever its An+B. `NthSelectorData::
            // is_simple_edge` reads only An+B, so `:nth-last-child(1 of .x)`
            // answers true, yet it is no edge: Stylo files it under no state
            // and matches it by its index among `S` (#3611).
            Component::NthOf(data) => data.nth_data(),
            _ => return true,
        };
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
        // some `:has()` argument holds one (`nth_of_in_has`, #3605) and some
        // `:has()` applies to the parent at all.
        let flags = *p.selector_flags.borrow();
        let mut nth_of = false;
        let in_has = self.nth_of_in_has;
        let may_read_nth_of =
            !in_has.is_empty() && flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_NTH_OF);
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
            // Every element after the change can have moved in an `S` a
            // `:has()` counts from the start, and every one before in one it
            // counts from the end, if such a form was matched here at all
            // (`HAS_SLOW_SELECTOR`, which a plain `:nth-last-child()` sets
            // too).
            let reads = PositionReads {
                from_start: in_has.from_start,
                from_end: in_has.from_end
                    && flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR),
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
