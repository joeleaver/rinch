//! What an edit in the middle of a frame decided from classes that change
//! again before the frame ends (#4005).
//!
//! A class, id, attribute or state change waits for the next resolve in a
//! snapshot, which holds what the element was when the frame began. A
//! child-list change is worked out at once, in the tree and with the classes
//! as they are then. So a class taken off, an edit, and the class put back
//! leave the edit decided for a document that no longer is, and the resolve
//! sees no change on the element that could put it right. Two decisions
//! depend on it, and both are kept and looked at again at the resolve:
//!
//! - **An anchor passed over.** `.r .a:has(.b)`: the `.b` leaves while the
//!   `.r` is off, the climb from it finds the `.a`, and the selector outside
//!   the `:has()` does not match it. Or it does, and what it leads on to
//!   (`.a:has(.b) .y`) has its class off. The pair of anchor and selector is
//!   kept, and just that selector is tried on just that anchor again
//!   ([`RinchDocument::retry_passed_over`]). What that costs is what the edit
//!   would have cost with the class on, once per pair however many edits came
//!   to it. No other row of a list is looked at, however often an insertion
//!   makes the document resolve within the frame.
//! - **An inserted subtree styled on the spot.** `.r ~ .a`: the `.a` arrives
//!   while the `.r` before it is off, and is styled as it stands
//!   ([`RinchDocument::resolve_inserted_subtree`]). It is styled again if an
//!   element before or beside it, or beside one it is in, changed both before
//!   and after it came ([`RinchDocument::restyle_early_insertions`]).

use std::collections::{HashMap, HashSet};
use std::ops::DerefMut;

use selectors::context::{
    MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, SelectorCaches, VisitedHandlingMode,
};
use selectors::matching::{ElementSelectorFlags, MatchingContext};
use style::dom::TElement;
use style::invalidation::element::invalidation_map::Dependency;
use style::invalidation::element::invalidator::{SiblingTraversalMap, TreeStyleInvalidator};
use style::invalidation::element::relative_selector::RelativeSelectorOuterInvalidationProcessor;

use super::relative_invalidation::{anchor_invalidated, tries_later_siblings};
use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::stylo_impl::RinchNode;

/// The parent flags of the selectors a class change of one child can decide
/// for another: `+`, `~` and `:nth-child(… of S)`.
const READS_SIBLINGS: ElementSelectorFlags = ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS
    .union(ElementSelectorFlags::HAS_SLOW_SELECTOR_NTH_OF);

/// The decisions of this frame's edits to look at again at its end.
#[derive(Default)]
pub(crate) struct MidFrame {
    /// The `:has()` anchors to try again, each with the selectors outside
    /// the `:has()` to try: clones, which own what they point to, so a sheet
    /// change cannot leave one dangling. Dropped when the anchor leaves the
    /// tree or is styled from scratch, and when the rules change.
    passed_over: HashMap<RawNodeId, Vec<Dependency>>,
    /// The subtrees inserted and styled while some snapshot was waiting.
    early: Vec<RawNodeId>,
    /// The elements that had a snapshot and changed again after one of them.
    changed_since: HashSet<RawNodeId>,
}

/// Whether two dependencies are the same one, cloned or not. The selector's
/// parts alone do not say: a selector nested in two rules is shared by them.
fn same(a: &Dependency, b: &Dependency) -> bool {
    fn selector(d: &Dependency) -> *const () {
        let parts = d.selector.iter_raw_match_order();
        parts.as_slice().as_ptr().cast()
    }
    fn next(d: &Dependency) -> Option<*const Dependency> {
        d.next.as_ref().map(|next| next.slice().as_ptr())
    }
    a.selector_offset == b.selector_offset && selector(a) == selector(b) && next(a) == next(b)
}

impl MidFrame {
    /// An edit tried `rule` on the anchor `id`, and what that restyled can
    /// be less than it would be with the frame's classes as they end up.
    pub(super) fn pass_over(&mut self, id: RawNodeId, rule: Dependency) {
        let rules = self.passed_over.entry(id).or_default();
        if !rules.iter().any(|r| same(r, &rule)) {
            rules.push(rule);
        }
    }

    /// `id` left the tree, or was styled from scratch just now.
    pub(crate) fn forget(&mut self, id: RawNodeId) {
        if !self.passed_over.is_empty() {
            self.passed_over.remove(&id);
        }
    }

    /// The subtree of `id` was styled on the spot, with snapshots waiting.
    pub(super) fn styled_early(&mut self, id: RawNodeId) {
        self.early.push(id);
    }

    /// `id`, which has a snapshot, is about to change again.
    pub(super) fn changed_again(&mut self, id: RawNodeId) {
        if !self.early.is_empty() {
            self.changed_since.insert(id);
        }
    }
}

impl RinchDocument {
    /// The resolve is about to process the snapshots: take up what this
    /// frame's edits decided too early.
    pub(super) fn settle_mid_frame(&mut self) {
        self.retry_passed_over();
        self.restyle_early_insertions();
    }

    /// Try each selector kept for an anchor again, in the tree and with the
    /// classes the resolve styles with: Stylo's own step for an anchor it
    /// climbed to (`RelativeSelectorInvalidator::handle_anchor`).
    fn retry_passed_over(&mut self) {
        if self.mid_frame.passed_over.is_empty() {
            return;
        }
        let siblings = SiblingTraversalMap::default();
        for (id, rules) in std::mem::take(&mut self.mid_frame.passed_over) {
            if !self.tree.nodes.get(id).is_some_and(|n| n.is_element()) {
                continue;
            }
            let element = RinchNode::new(id, &self.tree);
            for rule in &rules {
                self.tree
                    .perf
                    .bump(crate::perf::Counter::RelativeInvalidations);
                let mut caches = SelectorCaches::default();
                let matching_context = MatchingContext::new_for_visited(
                    MatchingMode::Normal,
                    None,
                    &mut caches,
                    VisitedHandlingMode::AllLinksVisitedAndUnvisited,
                    self.stylist.quirks_mode(),
                    NeedsSelectorFlags::No,
                    MatchingForInvalidation::Yes,
                );
                let Some(mut data) = element.mutate_data() else {
                    break;
                };
                let mut processor = RelativeSelectorOuterInvalidationProcessor {
                    element,
                    host: None,
                    data: data.deref_mut(),
                    dependency: rule,
                    matching_context,
                    traversal_map: &siblings,
                };
                let result = TreeStyleInvalidator::new(element, None, &mut processor).invalidate();
                anchor_invalidated(element, rule, &result);
            }
        }
        self.take_relative_anchors();
    }

    /// The rules are about to change: the kept selectors may be of rules that
    /// go, so their anchors are restyled whole instead, each list's later
    /// siblings in one sweep.
    pub(super) fn settle_passed_over_before_new_rules(&mut self) {
        let mut parents = HashMap::<RawNodeId, HashSet<RawNodeId>>::new();
        for (id, _) in std::mem::take(&mut self.mid_frame.passed_over) {
            self.mark_restyle(id, true);
            let parent = self.tree.nodes.get(id).and_then(|n| n.parent);
            if let Some(parent) = parent
                && tries_later_siblings(RinchNode::new(parent, &self.tree))
            {
                parents.entry(parent).or_default().insert(id);
            }
        }
        for (parent, anchors) in parents {
            let mut children = self.tree.nodes[parent].children.iter();
            if let Some(first) = children.position(|c| anchors.contains(c)) {
                self.mark_children_from(parent, first);
            }
        }
    }

    /// Restyle the subtrees styled when they were inserted that a sibling
    /// selector can tie to an element which changed before and after that.
    /// An element above one needs nothing: with a snapshot there the subtree
    /// is not styled on the spot.
    fn restyle_early_insertions(&mut self) {
        let early = std::mem::take(&mut self.mid_frame.early);
        let changed = std::mem::take(&mut self.mid_frame.changed_since);
        let lists: HashSet<RawNodeId> = changed
            .into_iter()
            .filter_map(|id| self.tree.nodes.get(id)?.parent)
            .filter(|&parent| {
                let flags = self.tree.nodes[parent].selector_flags.borrow();
                flags.intersects(READS_SIBLINGS)
            })
            .collect();
        if lists.is_empty() {
            return;
        }
        for root in early {
            let mut at = self.tree.nodes.get(root).and_then(|n| n.parent);
            while let Some(id) = at {
                if lists.contains(&id) {
                    self.mark_restyle(root, true);
                    break;
                }
                at = self.tree.nodes[id].parent;
            }
        }
    }
}
