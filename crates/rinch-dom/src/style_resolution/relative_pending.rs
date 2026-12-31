//! `:has()` and an attribute, class, id or state change (#3551), also when a
//! structural edit follows it in the same frame (#4002).
//!
//! Such a change waits in a snapshot for the next resolve, and the anchors it
//! can flip are found by walking up and left from the element. A structural
//! edit made meanwhile takes the way there apart: `.a:has(+ .b)`, the `.b`
//! loses its class, then another element goes between the two, and the walk
//! from the former `.b` no longer comes to the `.a` it styled. So an edit
//! first runs what is waiting, in the tree it was changed in
//! ([`RinchDocument::note_relative_pending`]).
//!
//! Each change is run once: an edit after an edit finds nothing waiting. An
//! element changed again after an edit ran it waits again, and is then run
//! for everything it had or has had this frame, since its snapshot holds only
//! what it was at the start: a class taken off, an element put in and the
//! class put back reads as no change there.

use std::collections::{HashMap, HashSet};

use style::invalidation::element::element_wrapper::ElementSnapshot;
use style::invalidation::element::invalidator::SiblingTraversalMap;
use style::selector_parser::ServoElementSnapshot;
use style::values::AtomIdent;
use style::{Atom, LocalName};
use stylo_dom::ElementState;

use selectors::Element as _;
use style::dom::{TElement, TNode};

use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::stylo_impl::RinchNode;

use super::relative_adjacency::is_anchor;
use super::relative_invalidation::tries_later_siblings;

/// Which of the frame's snapshots a structural edit has already run through
/// the `:has()` invalidator.
#[derive(Default)]
pub(crate) struct RelativePending {
    /// How many of `RinchDocument::snapshot_ids`, from the first.
    done: usize,
    /// Those among them that changed again since.
    again: Vec<RawNodeId>,
    /// What each of them was run for.
    seen: HashMap<RawNodeId, RelativeChange>,
}

/// What changed on an element, for the `:has()` invalidation maps.
struct RelativeChange {
    ids: Vec<Atom>,
    classes: Vec<Atom>,
    attrs: Vec<LocalName>,
    state: ElementState,
    /// It changed again since it was run, and is in `RelativePending::again`.
    waiting: bool,
    /// The anchors it can decide on were restyled for that already
    /// (`RinchDocument::restyle_anchors_changed_again`).
    anchors_restyled: bool,
}

impl RelativeChange {
    fn new() -> Self {
        Self {
            ids: Vec::new(),
            classes: Vec::new(),
            attrs: Vec::new(),
            state: ElementState::empty(),
            waiting: false,
            anchors_restyled: false,
        }
    }

    /// Whether nothing differed when it was run.
    fn is_empty(&self) -> bool {
        self.ids.is_empty()
            && self.classes.is_empty()
            && self.attrs.is_empty()
            && self.state.is_empty()
    }

    /// Add what differs between `element` and its `snapshot`.
    fn add(&mut self, element: RinchNode<'_>, snapshot: &ServoElementSnapshot) {
        fn add<T: PartialEq>(to: &mut Vec<T>, items: impl IntoIterator<Item = T>) {
            for item in items {
                if !to.contains(&item) {
                    to.push(item);
                }
            }
        }
        if let Some(was) = snapshot.state {
            self.state |= was ^ element.state();
        }
        if !snapshot.has_attrs() {
            return;
        }
        if snapshot.id_changed() {
            add(&mut self.ids, snapshot.id_attr().cloned());
            add(&mut self.ids, element.id().cloned());
        }
        if snapshot.class_changed() {
            add(&mut self.classes, changed_classes(element, snapshot));
        }
        // `class` and `id` too: `[class=b]` is filed by the name.
        add(&mut self.attrs, snapshot.changed_attrs.iter().cloned());
    }
}

impl RinchDocument {
    /// The tree is about to change: run the `:has()` invalidation of every
    /// change still waiting for the next resolve, while the elements it
    /// walks are where they were.
    pub(crate) fn note_relative_pending(&mut self) {
        let pending = &mut self.relative_pending;
        if pending.done == self.snapshot_ids.len() && pending.again.is_empty() {
            return;
        }
        let mut ids = std::mem::take(&mut pending.again);
        ids.extend_from_slice(&self.snapshot_ids[pending.done..]);
        pending.done = self.snapshot_ids.len();
        if self.any_relative_map(|map| map.used) {
            self.restyle_anchors_changed_again(&ids);
            self.invalidate_relative_for_snapshots(&ids, true);
        }
    }

    /// `node`, which has a snapshot, is about to change again.
    pub(super) fn note_relative_changed_again(&mut self, node: RawNodeId) {
        let pending = &mut self.relative_pending;
        if let Some(change) = pending.seen.get_mut(&node)
            && !change.waiting
        {
            change.waiting = true;
            pending.again.push(node);
        }
    }

    /// The snapshots of `ids`, the frame's, are about to be processed: run
    /// those no edit has run.
    pub(super) fn take_relative_pending(&mut self, ids: &[RawNodeId]) {
        let mut waiting = std::mem::take(&mut self.relative_pending.again);
        if self.any_relative_map(|map| map.used) {
            self.restyle_anchors_changed_again(&waiting);
            waiting.extend_from_slice(&ids[self.relative_pending.done..]);
            self.invalidate_relative_for_snapshots(&waiting, false);
        }
        self.relative_pending.done = 0;
        self.relative_pending.seen.clear();
    }

    /// `node`'s snapshot, the `at`th of the frame's, is dropped.
    pub(super) fn forget_relative_pending(&mut self, node: RawNodeId, at: usize) {
        let pending = &mut self.relative_pending;
        if at < pending.done {
            pending.done -= 1;
            pending.seen.remove(&node);
        }
    }

    /// Restyle the `:has()` anchors that an element of `ids` which changed,
    /// saw an edit and changed again can decide on: itself, and those below
    /// it and, where a sibling selector was tried, below its later siblings
    /// (`.r .a:has(…)`).
    ///
    /// An edit asks whether an anchor's selector matches as the tree is then.
    /// An `.a` that is no `.a` while the child its `:has(.b)` found leaves is
    /// passed over, and with its class back it reads as unchanged at the
    /// resolve (#4005). Done once per element and frame, so toggling a list's
    /// class around each of its insertions walks the list once.
    fn restyle_anchors_changed_again(&mut self, ids: &[RawNodeId]) {
        for &id in ids {
            let Some(change) = self.relative_pending.seen.get_mut(&id) else {
                continue;
            };
            if !change.waiting || change.anchors_restyled || change.is_empty() {
                continue;
            }
            change.anchors_restyled = true;
            if !self.tree.nodes.contains(id) {
                continue;
            }
            let mut anchors = Vec::new();
            let element = RinchNode::new(id, &self.tree);
            let siblings_too =
                TElement::traversal_parent(&element).is_some_and(tries_later_siblings);
            let mut at = Some(element);
            while let Some(top) = at {
                anchors.extend(is_anchor(top).then_some(top.id));
                anchors.extend(
                    top.as_node()
                        .dom_descendants()
                        .filter_map(|n| n.as_element())
                        .filter(|e| is_anchor(*e))
                        .map(|e| e.id),
                );
                at = siblings_too.then(|| top.next_sibling_element()).flatten();
            }
            let mut swept = HashSet::new();
            for anchor in anchors {
                // The later siblings of a parent's first anchor hold its
                // others.
                let Some(parent) = self.tree.nodes[anchor].parent else {
                    continue;
                };
                let sweeps = tries_later_siblings(RinchNode::new(parent, &self.tree));
                if !sweeps || swept.insert(parent) {
                    self.restyle_anchors(parent, &[anchor]);
                }
            }
        }
    }

    /// Restyle the anchors whose `:has()` an attribute, class, id or state
    /// change of a snapshotted element can have flipped. Runs over every
    /// snapshot before Stylo's own invalidator marks them handled: the
    /// invalidator reads the snapshots to tell what a nested selector matched
    /// before (`:has(.a .b)`, `.a` changed).
    fn invalidate_relative_for_snapshots(&mut self, ids: &[RawNodeId], keep: bool) {
        for &id in ids {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            if !node.has_snapshot {
                continue;
            }
            let element = RinchNode::new(id, &self.tree);
            // An element no `:has()` search ever visited cannot reach an
            // anchor. An edit still to come can put it on a search's way, so
            // what changed is kept for that (`keep`).
            let unvisited = element.relative_selector_search_direction().is_empty();
            if unvisited && !keep {
                continue;
            }
            let Some(snapshot) = self.snapshots.get(&element) else {
                continue;
            };
            let mut change = self
                .relative_pending
                .seen
                .remove(&id)
                .unwrap_or_else(RelativeChange::new);
            change.waiting = false;
            change.add(element, snapshot);
            if unvisited {
                self.relative_pending.seen.insert(id, change);
                continue;
            }
            self.relative_invalidator(element, true, SiblingTraversalMap::default())
                .invalidate_relative_selectors_for_this(
                    &self.stylist,
                    |element, scope, data, quirks_mode, collector| {
                        let map = data.relative_selector_invalidation_map();
                        for id in &change.ids {
                            for dep in map
                                .id_to_selector
                                .get(id, quirks_mode)
                                .into_iter()
                                .flatten()
                            {
                                collector.add_dependency(dep, *element, scope);
                            }
                        }
                        for class in &change.classes {
                            for dep in map
                                .class_to_selector
                                .get(class, quirks_mode)
                                .into_iter()
                                .flatten()
                            {
                                collector.add_dependency(dep, *element, scope);
                            }
                        }
                        for name in &change.attrs {
                            for dep in map
                                .other_attribute_affecting_selectors
                                .get(name)
                                .into_iter()
                                .flatten()
                            {
                                collector.add_dependency(dep, *element, scope);
                            }
                        }
                        if !change.state.is_empty() {
                            map.state_affecting_selectors.lookup_with_additional(
                                *element,
                                quirks_mode,
                                None,
                                &[],
                                ElementState::empty(),
                                |dep| {
                                    if dep.state.intersects(change.state) {
                                        collector.add_dependency(&dep.dep, *element, scope);
                                    }
                                    true
                                },
                            );
                        }
                    },
                );
            if keep {
                self.relative_pending.seen.insert(id, change);
            }
        }
        self.take_relative_anchors();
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
