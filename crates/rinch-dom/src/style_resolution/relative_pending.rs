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
//! class put back reads as no change there. What the edits decided meanwhile
//! about anchors whose own selector reads that class is `mid_frame.rs`'s.

use std::collections::HashMap;

use style::context::QuirksMode;
use style::invalidation::element::element_wrapper::ElementSnapshot;
use style::invalidation::element::invalidation_map::{
    Dependency, DependencyInvalidationKind, NormalDependencyInvalidationKind,
};
use style::invalidation::element::invalidator::SiblingTraversalMap;
use style::selector_parser::ServoElementSnapshot;
use style::stylist::CascadeData;
use style::values::AtomIdent;
use style::{Atom, LocalName};
use stylo_dom::ElementState;

use style::dom::TElement;

use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::stylo_impl::RinchNode;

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
    /// Whether some `:has()` reads what is above or before its anchor
    /// (`RinchDocument::has_reads_outside`), as of the last resolve. A rule
    /// that came since was tried on nothing yet.
    pub(super) reads_outside: bool,
}

/// What changed on an element, for the `:has()` invalidation maps.
struct RelativeChange {
    ids: Vec<Atom>,
    classes: Vec<Atom>,
    attrs: Vec<LocalName>,
    state: ElementState,
    /// It changed again since it was run, and is in `RelativePending::again`.
    waiting: bool,
}

impl RelativeChange {
    fn new() -> Self {
        Self {
            ids: Vec::new(),
            classes: Vec::new(),
            attrs: Vec::new(),
            state: ElementState::empty(),
            waiting: false,
        }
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

    /// Call `f` for each dependency in `data`'s `:has()` maps that `element`,
    /// which changed so, can be of.
    fn each_dependency<'a>(
        &self,
        element: RinchNode<'_>,
        data: &'a CascadeData,
        quirks_mode: QuirksMode,
        mut f: impl FnMut(&'a Dependency),
    ) {
        let map = data.relative_selector_invalidation_map();
        let ids = self.ids.iter();
        ids.filter_map(|id| map.id_to_selector.get(id, quirks_mode))
            .flatten()
            .for_each(&mut f);
        let classes = self.classes.iter();
        classes
            .filter_map(|class| map.class_to_selector.get(class, quirks_mode))
            .flatten()
            .for_each(&mut f);
        let attrs = self.attrs.iter();
        attrs
            .filter_map(|name| map.other_attribute_affecting_selectors.get(name))
            .flatten()
            .for_each(&mut f);
        if !self.state.is_empty() {
            map.state_affecting_selectors.lookup_with_additional(
                element,
                quirks_mode,
                None,
                &[],
                ElementState::empty(),
                |dep| {
                    if dep.state.intersects(self.state) {
                        f(&dep.dep);
                    }
                    true
                },
            );
        }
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
            self.invalidate_relative_for_snapshots(&ids, true);
        }
    }

    /// `node`, which has a snapshot, is about to change again.
    pub(super) fn note_relative_changed_again(&mut self, node: RawNodeId) {
        let pending = &mut self.relative_pending;
        let Some(change) = pending.seen.get_mut(&node) else {
            return;
        };
        if !change.waiting {
            change.waiting = true;
            pending.again.push(node);
        }
    }

    /// The snapshots of `ids`, the frame's, are about to be processed: run
    /// those no edit has run.
    pub(super) fn take_relative_pending(&mut self, ids: &[RawNodeId]) {
        let mut waiting = std::mem::take(&mut self.relative_pending.again);
        if self.any_relative_map(|map| map.used) {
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

    /// Whether what an element above or before the anchor is can decide a
    /// `:has()`: `.b` in `.a:has(:is(.b .c))`, where it need not be below the
    /// `.a`. No search visits such an element.
    pub(super) fn has_reads_outside(&self) -> bool {
        self.stylist.iter_origins().any(|(data, _)| {
            if !data.relative_invalidation_map_attributes().used {
                return false;
            }
            let map = data.relative_selector_invalidation_map();
            let ids = map.id_to_selector.iter().flat_map(|(_, deps)| deps);
            let classes = map.class_to_selector.iter().flat_map(|(_, deps)| deps);
            // The state map cannot be listed: a change of state looks itself up.
            !map.state_affecting_selectors.is_empty()
                || ids
                    .chain(classes)
                    .chain(map.other_attribute_affecting_selectors.values().flatten())
                    .any(leads_on)
        })
    }

    /// Whether `change` of `element`, which no search visited, can decide a
    /// `:has()` from outside its anchor ([`Self::has_reads_outside`]).
    fn decides_from_outside(&self, element: RinchNode<'_>, change: &RelativeChange) -> bool {
        if !self.relative_pending.reads_outside {
            return false;
        }
        let quirks_mode = self.stylist.quirks_mode();
        let mut any = false;
        self.stylist
            .for_each_cascade_data_with_scope(element, |data, _| {
                if data.relative_invalidation_map_attributes().used {
                    change.each_dependency(element, data, quirks_mode, |dep| any |= leads_on(dep));
                }
            });
        any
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
            // anchor, unless by an element below or after it that one did
            // visit (`decides_from_outside`). An edit still to come can put it
            // on a search's way, so what changed is kept for that (`keep`).
            let unvisited = element.relative_selector_search_direction().is_empty();
            if unvisited && !keep && !self.relative_pending.reads_outside {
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
            if unvisited && !self.decides_from_outside(element, &change) {
                if keep {
                    self.relative_pending.seen.insert(id, change);
                }
                continue;
            }
            self.relative_invalidator(element, true, SiblingTraversalMap::default())
                .invalidate_relative_selectors_for_this(
                    &self.stylist,
                    |element, scope, data, quirks_mode, collector| {
                        change.each_dependency(*element, data, quirks_mode, |dep| {
                            collector.add_dependency(dep, *element, scope);
                        });
                    },
                );
            if keep {
                self.relative_pending.seen.insert(id, change);
            }
        }
        self.take_relative_anchors();
    }
}

/// Whether `dep`, of a selector nested in a `:has()`, leads from the element
/// it is filed under to one below or after it: `.b` in `:has(:is(.b .c))`.
fn leads_on(dep: &Dependency) -> bool {
    match dep.invalidation_kind() {
        DependencyInvalidationKind::Normal(NormalDependencyInvalidationKind::Element) => dep
            .next
            .as_ref()
            .is_some_and(|next| next.slice().iter().any(leads_on)),
        DependencyInvalidationKind::Normal(_) => true,
        _ => false,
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
