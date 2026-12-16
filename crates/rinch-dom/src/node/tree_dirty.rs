//! Marking work owed on a [`NodeTree`]: animations to start, restyles, dirty
//! and paint-dirty nodes, image errors, textarea extents, list-marker moves,
//! and dropping the cached inline-formatting measures.

use std::collections::{HashMap, HashSet};

use super::{DirtyFlags, Node, NodeTree, RawNodeId};

impl NodeTree {
    /// Whether any registered `@keyframes` animation is neither paused nor
    /// settled into its fill.
    ///
    /// Two kinds of entry in [`Animations::active_animations`](crate::Animations::active_animations) are not counted,
    /// because a tick has nothing left to move for either: a **paused**
    /// animation, whose elapsed time is frozen (#763), and a **finished
    /// `forwards`/`both`** animation whose fill a tick has already written
    /// ([`crate::animation::ActiveAnimation::settled`], #782). A finished
    /// animation *is* counted until that tick runs, which is what lets the
    /// frame that shows its end be presented.
    ///
    /// This is the question the `AboutToWait` arm's "was there anything to
    /// tick" guard asks of animations, and it has to be asked of *this* rather
    /// than of the map's emptiness, or a paused or filled box keeps every frame
    /// dirty.
    pub fn has_running_animations(&self) -> bool {
        self.animations
            .active_animations
            .values()
            .flatten()
            .any(|anim| !anim.is_paused() && !anim.settled)
    }

    /// Start every pending animation at `now` (#768): the frame that renders
    /// its element is here. Until it, a pending animation sampled t = 0
    /// (`ActiveAnimation::pending`), so the first frame shows it at its start
    /// however long the tree took to build.
    pub fn start_pending_animations(&mut self, now: f64) {
        for anim in self.animations.active_animations.values_mut().flatten() {
            if anim.pending {
                anim.pending = false;
                anim.start_time_ms = now;
            }
        }
    }

    /// Record a whole-document restyle: count it under `reason`, and mark the
    /// document damaged everywhere ([`PaintDamage::whole_document_damaged`](crate::PaintDamage::whole_document_damaged)).
    ///
    /// Called before the caller sets `invalidation.full_style_walk`. A request
    /// for a reason the owed walk was already asked for is that same restyle,
    /// and is counted once (#3430): a change of the colour scheme in a window
    /// whose theme follows the scheme asks for the Device change and then for
    /// the regenerated theme (`recompute_all_styles_full`), both `Theme`, and
    /// one walk serves both. A request for another reason is still counted
    /// beside it.
    pub fn note_full_restyle(&mut self, reason: crate::perf::FullRestyleReason) {
        let bit = 1u8 << reason as u8;
        if !self.invalidation.full_style_walk {
            // No walk is owed: whatever was asked for before has been walked.
            self.invalidation.full_restyles_owed = 0;
        }
        if self.invalidation.full_restyles_owed & bit == 0 {
            self.invalidation.full_restyles_owed |= bit;
            self.perf.full_restyle(reason);
        }
        self.damage.whole_document_damaged = true;
        self.note_a11y_everything();
        // Whatever caused it is something every cascade reads.
        self.cascade_sharing.clear();
    }

    /// Mark `id` paint-dirty: its pixels changed without any DOM write the
    /// document saw (a shell-owned attribute such as the read-only selection's
    /// `data-text-sel`, a scroll offset). The paint then repaints where it is
    /// and where it was last painted.
    pub fn mark_paint_dirty(&mut self, id: RawNodeId) {
        if let Some(node) = self.nodes.get_mut(id) {
            node.dirty.insert(DirtyFlags::PAINT);
            self.push_dirty(id);
        }
    }

    /// Push a node ID to the dirty list (deduplicated).
    pub fn push_dirty(&mut self, id: RawNodeId) {
        self.hit_cache.invalidate();
        self.invalidation.dirty_nodes.insert(id);
        self.damage.paint_dirty_nodes.push(id);
        self.note_textarea_extent_dirty(id);
    }

    /// Queue `id`'s `onerror` in [`PendingImages::pending_img_errors`](crate::PendingImages::pending_img_errors), once per
    /// drain.
    pub(crate) fn queue_img_error(&mut self, id: RawNodeId) {
        if !self.images.pending_img_errors.contains(&id) {
            self.images.pending_img_errors.push(id);
        }
    }

    /// If `id` is a `<textarea>` or one of its text children, queue the
    /// textarea for the extent refresh and scroll clamp the next resolve owes
    /// it ([`Invalidation::textarea_extent_dirty`](crate::Invalidation::textarea_extent_dirty)),
    /// and, for a `field-sizing: content` one, the re-measure of its box
    /// (#3203).
    pub(crate) fn note_textarea_extent_dirty(&mut self, id: RawNodeId) {
        if self.counts.textarea_elements == 0 {
            return;
        }
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let textarea = if node.tag() == Some("textarea") {
            id
        } else if node.is_text()
            && let Some(parent) = node.parent
            && self.nodes.get(parent).and_then(Node::tag) == Some("textarea")
        {
            parent
        } else {
            return;
        };
        if !self.invalidation.textarea_extent_dirty.contains(&textarea) {
            self.invalidation.textarea_extent_dirty.push(textarea);
        }
    }

    /// Note for the outside-marker pass that `node_id`'s box moved (or, with
    /// `resized`, changed size, or for an IFC root got new lines): the items
    /// above it re-place their markers (`crate::list_marker`). Nothing is
    /// recorded in a document that never had an outside marker.
    #[inline]
    pub(crate) fn note_marker_move(&mut self, node_id: RawNodeId, resized: bool) {
        if !self.blocks.has_outside_markers {
            return;
        }
        // Inline content's own box says nothing about a line: an IFC root's
        // new lines are noted for the root itself.
        if self
            .nodes
            .get(node_id)
            .is_some_and(|n| n.ifc_root.is_some())
        {
            return;
        }
        self.blocks.marker_moves.push((node_id, resized));
    }

    /// Whether ink measures walk an IFC root's inline elements: some inline
    /// element has had a `text-shadow` or stroke of its own
    /// ([`PaintFeatures::inline_text_shadows`](crate::PaintFeatures::inline_text_shadows)) or an outline
    /// ([`PaintFeatures::inline_outlines`](crate::PaintFeatures::inline_outlines), #2973). The `members` flag of
    /// `paint::ink_outsets_in` and [`PaintedState::of_in`](super::PaintedState::of_in).
    pub fn walks_inline_members(&self) -> bool {
        self.paint_features.inline_text_shadows || self.paint_features.inline_outlines
    }

    /// Drop the sizes the measure function cached for IFC root `root`, so the
    /// next compute that measures it shapes it again. O(1): the cache is keyed
    /// by root (it was a `retain` over every entry, per call, per node).
    ///
    /// Keeps the entry's content signature — this is a *style or content*
    /// invalidation, and whether the root's structure moved is still the
    /// structural pass's question to answer.
    pub fn forget_ifc_measures(&mut self, root: RawNodeId) {
        self.perf
            .bump(crate::perf::Counter::IfcMeasureInvalidations);
        if let Some(entry) = self.ifc.ifc_measure_cache.get_mut(&root) {
            entry.sizes.clear();
        }
        self.forget_line_baselines(root);
    }

    /// Mark the line baselines an atomic inline's compute recorded for IFC
    /// root `root` ([`AtomicInlineCaches::atomic_line_baselines`](crate::AtomicInlineCaches::atomic_line_baselines)) as measured from content
    /// it no longer has, with its sizes: the next record for `root` sets them
    /// aside (`stale_line_baselines`) rather than joining them. Kept beside a
    /// new record, the lookup that picks the entry nearest the box's size
    /// took one from the old text when the new one was measured at another
    /// width (a `width: 110px` item whose four lines became one: the old
    /// 80px-tall entry was nearer its 110px width than the new 35px one), and
    /// lined the chip around it up by a line it no longer had. Set aside, not
    /// dropped: a compute Taffy answers from its cache records nothing, so an
    /// old entry of exactly the box's size is still the best answer there is,
    /// and a root with no entry at all has no baseline.
    pub(crate) fn forget_line_baselines(&mut self, root: RawNodeId) {
        if self.atomic.atomic_line_baselines.contains_key(&root) {
            self.atomic.line_baselines_superseded.insert(root);
        }
    }

    /// Drop the sizes cached for IFC root `root`, as
    /// [`Self::forget_ifc_measures`] does, **and mark its content signature
    /// stale** ([`IfcRootMeasures::stale`](super::IfcRootMeasures::stale)): for a root an atomic inline in
    /// which changed size outside a structural pass. The signature hashes that
    /// size, so it no longer describes what the root is measured from next;
    /// the next structural pass that signs the root treats it as changed
    /// whatever signature it computes, and clears the mark.
    pub fn forget_ifc_measures_and_signature(&mut self, root: RawNodeId) {
        self.forget_ifc_measures(root);
        if let Some(entry) = self.ifc.ifc_measure_cache.get_mut(&root) {
            entry.stale = true;
        }
    }

    /// Test access to [`AtomicInlineCaches::atomic_min_content`](crate::AtomicInlineCaches::atomic_min_content) (#1476): the fixtures that
    /// pin where an entry is dropped have to see, and plant, one.
    #[doc(hidden)]
    pub fn atomic_min_content_for_tests(&mut self) -> &mut HashMap<RawNodeId, f32> {
        &mut self.atomic.atomic_min_content
    }

    /// Test access to [`AtomicInlineCaches::atomic_min_dropped`](crate::AtomicInlineCaches::atomic_min_dropped).
    #[doc(hidden)]
    pub fn atomic_min_dropped_for_tests(&mut self) -> &mut HashSet<RawNodeId> {
        &mut self.atomic.atomic_min_dropped
    }

    /// Test access: have the next layout run the whole-document IFC pass.
    #[doc(hidden)]
    pub fn request_full_ifc_for_tests(&mut self) {
        self.ifc.ifc_dirty = true;
    }
}
