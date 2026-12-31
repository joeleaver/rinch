//! Child-list invalidation: what an insertion or removal can restyle.
//!
//! Matching runs with `NeedsSelectorFlags::Yes`, so a parent learns which
//! structural selectors were matched against its children (`:nth-child`,
//! sibling combinators, `:first-child` / `:last-child`, `:empty`). A change to
//! its child list restyles what those flags say can change — Gecko's
//! `RestyleForInsertOrChange` / `RestyleForRemove`. The module overview is in
//! `invalidation.rs`.

use selectors::matching::ElementSelectorFlags;

use super::ChildListChange;
use crate::RinchDocument;
use crate::node::RawNodeId;

/// The parent flags [`RinchDocument::note_child_list_changed_with`] acts on.
/// A parent carrying none of them (and not an `<ol>`) is untouched by a
/// change to its child list, so the note returns before copying the list.
const CHILD_LIST_FLAGS: ElementSelectorFlags = ElementSelectorFlags::HAS_SLOW_SELECTOR
    .union(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS)
    .union(ElementSelectorFlags::HAS_EDGE_CHILD_SELECTOR)
    .union(ElementSelectorFlags::HAS_EMPTY_SELECTOR);

/// A `:has()` search visited the element, or would now.
const SEARCHED: ElementSelectorFlags =
    ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR_SIBLING;

/// What an insertion did to the rest of its parent's child list, for
/// [`RinchDocument::note_child_inserted`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Insertion {
    /// A child arrived: the parent's `:empty` can have flipped, and every
    /// position counted past the new child moved.
    New,
    /// `replace_node` swapped a child that kept the parent non-empty for
    /// another that does too: `:empty` cannot have flipped.
    NonEmptySwap,
    /// `replace_node` swapped an element for another of the same name: no
    /// other child's position moved either, by index or by type (#3591);
    /// only an `:nth-child(… of S)` index can have (#3598).
    /// The editor's view diff swaps marks this way.
    SameNameSwap,
}

impl RinchDocument {
    /// `parent`'s child list changed around position `at`: `at` is the index
    /// the inserted node now occupies, or the index the removed one had.
    ///
    /// Restyles what the selector flags matching left on `parent` say an
    /// insertion or removal can change, CSS Selectors 4's structural
    /// pseudo-classes and sibling combinators:
    ///
    /// - `HAS_SLOW_SELECTOR` (`:nth-last-child`, `:nth-last-of-type`,
    ///   `:only-of-type`, `:last-of-type`): every child;
    /// - `HAS_SLOW_SELECTOR_LATER_SIBLINGS` (`:nth-child`, `:nth-of-type`,
    ///   `:first-of-type`, `+`, `~`): every child after `at`;
    /// - `HAS_EDGE_CHILD_SELECTOR` (`:first-child`, `:last-child`,
    ///   `:only-child`): the element siblings on either side of `at`, which is
    ///   where "first" and "last" can move;
    /// - `HAS_EMPTY_SELECTOR` on `parent` itself: `parent`, with its later
    ///   siblings (`:empty + p`) — only when its `:empty` can have flipped,
    ///   i.e. at most one child now keeps it non-empty. Marking it on every
    ///   insertion forced a full resolve of the list per row (an ancestor of
    ///   the new row carried a hint): 10400 cascades for 100 appends;
    /// - an `<ol>`: every `<li>` after `at`, whose marker number moved.
    ///
    /// Each restyled child takes its subtree along (`:nth-child(2) .x`). A
    /// `parent` never matched against anything — being built, or detached —
    /// carries no flags and costs nothing.
    pub(crate) fn note_child_list_changed(&mut self, parent: RawNodeId, at: usize) {
        // The `:has()` anchors reading a position the change moved
        // (`relative_position.rs`); an insertion notes this in
        // `note_child_inserted`, a removal its own anchors before it happened.
        self.note_relative_child_list_changed(parent, ChildListChange::Removed(at));
        self.note_child_list_changed_with(parent, at, true);
    }

    /// [`Self::note_child_list_changed`], told by a caller that knows it
    /// (`replace_node` swapping one non-empty child for another) that
    /// `parent`'s `:empty` cannot have flipped.
    pub(crate) fn note_child_list_changed_with(
        &mut self,
        parent: RawNodeId,
        at: usize,
        empty_may_flip: bool,
    ) {
        self.note_table_children_changed(parent);
        self.note_style_elements_moved(parent);
        self.note_dir_auto_content(parent);
        let Some(p) = self.tree.nodes.get_live(parent) else {
            return;
        };
        if !p.is_element() {
            return;
        }
        let flags = *p.selector_flags.borrow();
        let is_ol = p.tag() == Some("ol");
        if empty_may_flip {
            self.note_unread_empty_flipped(parent, flags);
        }
        if !is_ol && !flags.intersects(CHILD_LIST_FLAGS) {
            return;
        }
        // The child list is not cloned: that was a copy of every child per
        // call, quadratic over a long list changed one call at a time (#2627).
        if flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR) {
            self.mark_children_from(parent, 0);
        } else if flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS) {
            self.mark_children_from(parent, at);
        }
        if flags.contains(ElementSelectorFlags::HAS_EDGE_CHILD_SELECTOR) {
            let tree = &self.tree;
            let children = &tree.nodes[parent].children;
            let is_el =
                |c: RawNodeId| tree.nodes[c].is_element() && !tree.nodes[c].is_pseudo_element;
            let before = children[..at.min(children.len())]
                .iter()
                .rev()
                .copied()
                .find(|&c| is_el(c));
            let after = children.iter().skip(at).copied().find(|&c| is_el(c));
            // `after` may be the inserted node itself; its successor is the
            // one whose edge-ness can have moved. That mark on the inserted
            // node is load-bearing (#914): a node moved within its parent is
            // not re-cascaded by the move verb, so under a sheet with only
            // `:first-child` / `:last-child` this is its sole restyle.
            let after_next = children.iter().skip(at + 1).copied().find(|&c| is_el(c));
            for c in [before, after, after_next].into_iter().flatten() {
                self.mark_restyle(c, true);
            }
        }
        if flags.contains(ElementSelectorFlags::HAS_EMPTY_SELECTOR)
            && empty_may_flip
            && crate::stylo_impl::empty_can_have_flipped(&self.tree, parent)
        {
            self.note_empty_flipped(parent);
        }
        if is_ol {
            let mut i = at;
            while let Some(&c) = self.tree.nodes[parent].children.get(i) {
                if self.tree.nodes[c].tag() == Some("li") {
                    self.mark_restyle(c, false);
                }
                i += 1;
            }
        }
    }

    /// Restyle, with its subtree, every child of `parent` from index `from`
    /// on: what a structural selector needs after a child-list change
    /// (`note_child_list_changed`).
    ///
    /// **A sweep stops at the first child an earlier sweep stamped** in the
    /// current sibling-mark epoch (`Node::later_siblings_marked`, #2627). A
    /// stamp says that child and every child after it were marked by a sweep
    /// that ran to the end of the list or reached a stamped child; this
    /// sweep stamps what it marked, so that stays true. Every child-list
    /// change of a matched parent comes through `note_child_list_changed`,
    /// whose sweep marks and stamps the child at the change (the inserted one,
    /// or the one after the removed one) whatever its stamp says, so a child
    /// that joins the list after a stamp — or a stamped one moved within the
    /// list — is marked when it arrives; and an inserted child arrives
    /// unstamped (`note_child_inserted`), so a sweep from before it (from 0,
    /// for `:nth-last-child`) does not stop on a stamp it earned elsewhere. What can take the mark back off —
    /// a cascade, element data dropped or replaced, the resolve that takes the
    /// style roots, the shell taking the dirty nodes — moves the epoch on
    /// (`node::invalidate_sibling_marks`), and the next sweep runs in full.
    ///
    /// So the children after a change are marked once per frame, not once per
    /// change: discarding N of 2N rows one call at a time under
    /// `li:nth-child(odd)` visited about 3N²/2 children before, and visits
    /// about 3N now (`discard_churn_tests`). A skipped `mark_restyle` is one
    /// that would have done nothing: the child already carries the hint, or
    /// (no element data yet) is already queued as a style root.
    pub(crate) fn mark_children_from(&mut self, parent: RawNodeId, from: usize) {
        let epoch = crate::node::sibling_mark_epoch();
        let mut i = from;
        while let Some(&c) = self.tree.nodes[parent].children.get(i) {
            // The child at the change itself is always marked, stamp or not:
            // it may be a stamped child that just moved there within its
            // parent (#914 keeps its style, so nothing moved the epoch), and
            // its stamp speaks for the children after its *old* place.
            if i > from && self.tree.nodes[c].later_siblings_marked.get() == epoch {
                break;
            }
            self.tree.invalidation.sibling_mark_steps += 1;
            self.mark_restyle(c, true);
            i += 1;
        }
        debug_assert_eq!(
            epoch,
            crate::node::sibling_mark_epoch(),
            "mark_restyle must not move the sibling-mark epoch"
        );
        for j in from..i {
            let c = self.tree.nodes[parent].children[j];
            self.tree.nodes[c].later_siblings_marked.set(epoch);
        }
    }

    /// Text child `child` of `parent` is about to change between empty and
    /// non-empty (the caller checks that): only `:empty` can see it, and only
    /// if no other child already keeps `parent` non-empty. A text edit that
    /// keeps a node non-empty — every keystroke in an editor paragraph under
    /// `p:empty` — costs nothing.
    pub(crate) fn note_text_emptiness_changed(&mut self, parent: RawNodeId, child: RawNodeId) {
        let Some(p) = self.tree.nodes.get_live(parent) else {
            return;
        };
        let flags = *p.selector_flags.borrow();
        if !flags.intersects(SEARCHED.union(ElementSelectorFlags::HAS_EMPTY_SELECTOR))
            || crate::stylo_impl::other_children_defeat_empty(&self.tree, parent, child)
        {
            return;
        }
        if flags.contains(ElementSelectorFlags::HAS_EMPTY_SELECTOR) {
            self.note_empty_flipped(parent);
        } else {
            self.note_relative_empty_flipped(parent);
        }
    }

    /// `parent`'s child list changed, and no `:empty` was ever matched
    /// against it (`flags`): only a `:has()` that has yet to look at it can
    /// read one there. An element inserted with a child and emptied in the
    /// same frame is one: its insertion told the anchor nothing, not being
    /// empty (#4002).
    fn note_unread_empty_flipped(&mut self, parent: RawNodeId, flags: ElementSelectorFlags) {
        if flags.intersects(SEARCHED)
            && !flags.contains(ElementSelectorFlags::HAS_EMPTY_SELECTOR)
            && crate::stylo_impl::empty_can_have_flipped(&self.tree, parent)
        {
            self.note_relative_empty_flipped(parent);
        }
    }

    /// `parent`'s `:empty` flipped: restyle it, and its later siblings only
    /// if a sibling combinator was ever matched among its siblings
    /// (`:empty + p` flags `parent`'s own parent). The editor's
    /// `p:empty { min-height: 1lh }` names no sibling, so emptying one
    /// paragraph restyles that paragraph, not every one after it.
    fn note_empty_flipped(&mut self, parent: RawNodeId) {
        self.mark_restyle(parent, true);
        // And the `:has(:empty)` anchors above it (`relative_invalidation.rs`).
        self.note_relative_empty_flipped(parent);
        let siblings_selected = self.tree.nodes[parent].parent.is_some_and(|g| {
            self.tree.nodes[g]
                .selector_flags
                .borrow()
                .contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS)
        });
        if siblings_selected {
            self.mark_later_siblings(parent, true);
        }
    }

    /// Where an insertion verb may put `child` in `parent`'s child list, given
    /// the index `pos` it asked for (counted after `child` has left the list):
    /// never before a generated box at the start (a `::before`, a list marker)
    /// and never after an `::after` at the end (#1629). CSS 2.1 §12.1 makes
    /// them the element's first and last child boxes whatever is inserted
    /// later, and inserting a child does not re-cascade its parent, so nothing
    /// else would put them back. Reads the first and last child only: O(1),
    /// and an element with no generated box answers `pos`. A generated box
    /// itself is placed by `resolve_pseudo_element`, never through this.
    pub(crate) fn clamp_between_generated(
        &self,
        parent: RawNodeId,
        child: RawNodeId,
        pos: usize,
    ) -> usize {
        if self.tree.nodes[child].is_pseudo_element {
            return pos;
        }
        let (lo, hi) = self.own_children_range(parent);
        pos.clamp(lo, hi)
    }

    /// The range of `parent`'s child list that holds its own (DOM) children:
    /// everything but a generated box at the start (a `::before`, a list
    /// marker) and an `::after` at the end. Reads the first and last child
    /// only (#1629, #1630).
    pub(crate) fn own_children_range(&self, parent: RawNodeId) -> (usize, usize) {
        let children = &self.tree.nodes[parent].children;
        let generated = |i: Option<&RawNodeId>, after: bool| {
            i.and_then(|&c| self.tree.nodes.get_live(c))
                .is_some_and(|n| n.is_pseudo_element && n.is_generated_after() == after)
        };
        let len = children.len();
        let lo = usize::from(generated(children.first(), false));
        // A lone `::before` is first, not last, so `hi >= lo` always.
        let hi = if generated(children.last(), true) {
            len - 1
        } else {
            len
        };
        (lo, hi)
    }

    /// Take `child` out of `parent`'s child list and answer the index it
    /// held (the list's length if it was not there), for
    /// [`Self::note_child_list_changed`]. Looked for from where the last
    /// child left the list ([`LastRemoved`](crate::node::LastRemoved)), so
    /// taking many out in order does not search the list for each (#3045).
    ///
    /// The `:has()` anchors `child` can be completing are restyled first,
    /// while it is still in the list (`relative_invalidation.rs`): every
    /// removal and move-out goes through here, except the bulk clears of
    /// `set_inner_html` and `set_text_content` and `replace_node`'s swap,
    /// which note it themselves.
    pub(crate) fn remove_from_children(&mut self, parent: RawNodeId, child: RawNodeId) -> usize {
        let tree = &mut self.tree;
        let children = &tree.nodes[parent].children;
        let last = &mut tree.invalidation.last_removed;
        let Some(at) = last.find(parent, children, child) else {
            return children.len();
        };
        self.note_relative_removal(child, at);
        let tree = &mut self.tree;
        tree.note_a11y_children(parent);
        tree.forget_press_in(parent, child);
        let children = &mut tree.nodes[parent].children;
        tree.invalidation.last_removed.take(parent, children, at);
        at
    }

    /// [`Self::note_child_list_changed_with`] for `child`, just inserted into
    /// `parent` at index `at` of its child list. The caller has the index
    /// from placing the child, so no hook scans the list for it (#3591):
    /// three did, the `:has()` ones on every insertion once any `:has()`
    /// applied, which made building a list quadratic in comparisons.
    pub(crate) fn note_child_inserted(
        &mut self,
        parent: RawNodeId,
        child: RawNodeId,
        at: usize,
        kind: Insertion,
    ) {
        debug_assert_eq!(self.tree.nodes[parent].children.get(at), Some(&child));
        // The child arrives with no sibling-mark stamp (#2627, review of
        // #2651). A stamp earned in another list (or at another place in
        // this one) vouches for the children that followed it there, and a
        // sweep from before it here — `:nth-last-child` sweeps from 0 — would
        // stop on it and skip the children after it. Every insertion verb
        // comes through here (`append_child`, `insert_before`, `insert_child`,
        // `replace_node`), and before the gate below, so the reset does not
        // depend on the new parent's flags.
        if let Some(c) = self.tree.nodes.get(child) {
            c.later_siblings_marked.set(0);
        }
        // Before the structural-selector gate: a row moved in keeps its
        // table part, so no cascade of its own tells the table (#1083).
        self.note_table_children_changed(parent);
        self.note_style_subtree_inserted(parent, child);
        self.note_dir_auto_content(parent);
        self.note_animated_colour_insertion(parent, child);
        // The `:has()` anchors the new child can complete, and those reading
        // a position its arrival moved (`relative_invalidation.rs`).
        self.note_relative_insertion(child, at);
        let change = if kind == Insertion::SameNameSwap {
            ChildListChange::SameNameSwap(at)
        } else {
            ChildListChange::Inserted(at)
        };
        self.note_relative_child_list_changed(parent, change);
        self.note_moved_within_parent(parent, child);
        let Some(p) = self.tree.nodes.get_live(parent) else {
            return;
        };
        if !p.is_element()
            || (p.tag() != Some("ol")
                && !p
                    .selector_flags
                    .borrow()
                    .intersects(CHILD_LIST_FLAGS.union(SEARCHED)))
        {
            return;
        }
        self.note_child_list_changed_with(parent, at, kind == Insertion::New);
    }

    /// `child` may have moved within `parent`, which keeps its style (#914).
    /// Where a selector counts from the end, every child is swept from the
    /// first on, and the sweep stops at one an earlier change this frame
    /// stamped, which can be before `child`'s new place: `child` itself is
    /// marked here (#4002). A new child has no style to be wrong.
    fn note_moved_within_parent(&mut self, parent: RawNodeId, child: RawNodeId) {
        let Some(p) = self.tree.nodes.get_live(parent) else {
            return;
        };
        if p.selector_flags
            .borrow()
            .contains(ElementSelectorFlags::HAS_SLOW_SELECTOR)
            && self.keeps_style_across_move(child, parent)
        {
            self.mark_restyle(child, true);
        }
    }

    /// The index `child` occupies in its parent's child list, for
    /// [`Self::note_child_list_changed`].
    pub(crate) fn child_index(&self, parent: RawNodeId, child: RawNodeId) -> usize {
        self.tree.nodes[parent]
            .children
            .iter()
            .position(|&c| c == child)
            .unwrap_or(self.tree.nodes[parent].children.len())
    }
}
