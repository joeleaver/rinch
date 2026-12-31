//! Keeping `scrollTop` / `scrollLeft` inside their range (#3928, #1368).
//!
//! A browser brings layout up to date when a scroll offset is written and
//! holds the value to the range it finds, so an offset is never read or
//! painted past its end. rinch lays out once a frame, so a write is held in
//! one of two places:
//!
//! - **At the write**, when nothing owes a layout
//!   ([`NodeTree::layout_is_current`]): the range is the one the next paint
//!   shows.
//! - **By the next `resolve_layout`** otherwise ([`UnsettledScroll`]). The
//!   range the box has now is not the one the value was meant for: a batch
//!   that appends a row and then scrolls to it would stop at the old end. The
//!   value stands as written until then, which is what `scroll_top()` reads.
//!   Every `resolve_layout` settles them, whichever path it takes: the ones
//!   that run no Taffy compute too, since a write may be all that is new.
//!
//! **"To the end" before the layout that says where the end is.**
//! `set_scroll_top(scroll_height())` in a batch that has just added content
//! reads the *old* height, here where a browser would have laid out. A value
//! that is an extent read since the last layout ([`StaleExtents`]), or that
//! extent less the client size, therefore stands for the end itself and
//! settles at the new one. So does an infinite value.
//!
//! **Cost.** The range is made from the box's extents, which are kept until
//! something they were measured from may have changed
//! (`paint::scrollbar::KeptExtents`, #3934). So with the layout current a
//! write measures the content only if nothing has since that change: a paint
//! of the box's bars, a wheel event over it or another write measures it for
//! the rest. With a layout owed a write measures nothing (but an infinite
//! one, which reads the end the box has now).
//!
//! **An element has an offset while it has a box that is a scroll
//! container.** One that stops having it (`overflow: visible`, `display:
//! inline`, `contents` or `none`, the last on an ancestor too) is at 0 from
//! the next layout, and a write to it does nothing. Where it was is put by
//! ([`NodeTree::put_offset_by`]), and it is back there, held to the range it
//! then has, once it scrolls again. No `onscroll` for either, but one if the
//! range made it another offset than the one put by: that move is the
//! document's, and nothing else tells the app of it. Measured in Chrome 159
//! (#4001, #4021). An element taken out of the document is left as it is.
//!
//! **A write beside such a change.** A browser lays out at the write, so one
//! made before the change counts (it is where the box comes back to, and its
//! `onscroll` comes, reading 0) and one made after it does nothing. rinch sees
//! both only at the layout, and tells them apart by whether the element or an
//! ancestor already waited for a restyle at the write
//! ([`NodeTree::restyle_owed`]). Not told apart: a change that reaches the element from a sibling's class or a new
//! stylesheet, made before the write, which then counts. Nor is a write past
//! the end, which a browser holds at the write: its `onscroll` comes even if
//! the box was at the end, and again when the box is back and the offset is
//! held to its range.
//!
//! A write's `onscroll` waits with it: whether the box moved is known once the
//! offset has settled, against where it was before the first write.

use crate::RinchDocument;
use crate::node::{NodeTree, RawNodeId};
use crate::paint::scrollbar::{scroll_extents, scrolls_from_right, visible_extents};

/// How far a written value may be from one of the [`StaleExtents`] and still be it:
/// room for a trip through `f32`, less than any deliberate distance.
const SAME_EXTENT: f64 = 0.1;

/// The offsets a box can take, `(min, max)` on each axis, not snapped to the
/// device grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScrollRange {
    pub x: (f64, f64),
    pub y: (f64, f64),
}

impl ScrollRange {
    /// `offset` held inside the range.
    pub fn hold(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (x.clamp(self.x.0, self.x.1), y.clamp(self.y.0, self.y.1))
    }
}

/// One axis of an [`UnsettledScroll`].
#[derive(Debug, Clone, Copy)]
struct Written {
    /// The offset the write left, on the device grid. A gesture that moves
    /// the box before the layout makes the offset something else, and the
    /// write no longer says where it goes.
    offset: f64,
    /// Where it settles before it is clamped: `offset`, or an infinity for a
    /// write to the end.
    aim: f64,
}

/// A scroll write waiting for the layout that says what it may be.
#[derive(Debug, Clone, Copy)]
pub(crate) struct UnsettledScroll {
    pub node: RawNodeId,
    /// Where the box was before the first of the writes.
    before: (f64, f64),
    /// What was written, `[x, y]`.
    written: [Option<Written>; 2],
    /// The aim of the last write, `[x, y]`, made while the box surely
    /// scrolled: it was a scroll container as last styled, and neither it nor
    /// an ancestor waited for a restyle. Where the box comes back to if this
    /// layout finds that it no longer scrolls.
    sure: [Option<f64>; 2],
    /// It moved a box that then stopped scrolling in this layout, so its
    /// `onscroll` is owed wherever the offset is now.
    moved: bool,
}

/// The `scrollWidth`s and `scrollHeight`s answered while a layout was owed, and
/// so from the layout before: `(node, vertical)` to the extent and the client
/// size beside it.
pub(crate) type StaleExtents = rustc_hash::FxHashMap<(RawNodeId, bool), (f64, f64)>;

impl NodeTree {
    /// Whether the boxes are laid out as the document now says: nothing owes
    /// a restyle, a layout or a text re-layout (the markers
    /// `resolve_layout` acts on). `dirty_nodes` is not one: it holds paint's
    /// list until the app takes it, after layout as well as before.
    pub(crate) fn layout_is_current(&self) -> bool {
        let inv = &self.invalidation;
        !inv.styles_dirty
            && !inv.layout_dirty
            && inv.text_checks.is_empty()
            && inv.textarea_extent_dirty.is_empty()
            && inv.relative_offset_roots.is_empty()
            && !self.ifc.ifc_dirty
            && self.ifc.ifc_seeds.is_empty()
            && self.ifc.dirty_ifc_text_roots.is_empty()
            && self.blocks.tables_owed.is_empty()
            && self.animations.animated_recascade.is_empty()
    }

    /// The offsets `id` can take as it is laid out now: `scroll_height -
    /// client_height` down, and across the same, negative in `direction: rtl`
    /// (#2546). `None` for a box that is no scroll container (`overflow`
    /// neither `hidden`, `scroll` nor `auto`; `hidden` scrolls by writes
    /// alone), and for a node with no box: detached, in a `display: none`
    /// subtree, or `display: contents`.
    pub(crate) fn scroll_range(&self, id: RawNodeId) -> Option<ScrollRange> {
        if !self.get(id)?.is_scroll_container() || !self.has_box(id) {
            return None;
        }
        let (content_w, content_h) = scroll_extents(self, id);
        let (visible_w, visible_h) = visible_extents(self, id);
        let across = (content_w - visible_w).max(0.0);
        Some(ScrollRange {
            x: if scrolls_from_right(self, id) {
                // `0.0 - across`: no `-0.0` for an empty range.
                (0.0 - across, 0.0)
            } else {
                (0.0, across)
            },
            y: (0.0, (content_h - visible_h).max(0.0)),
        })
    }

    /// Whether `id` is in the document and generates a box.
    pub(crate) fn has_box(&self, id: RawNodeId) -> bool {
        use crate::computed_style::DisplayValue;
        self.get(id)
            .is_some_and(|n| n.computed_style.display != DisplayValue::Contents)
            && self.rendered_in_document(id) == Some(true)
    }

    /// Whether `id` is rendered: no `display: none` on it or above it. `None`
    /// when it is not in the document.
    fn rendered_in_document(&self, id: RawNodeId) -> Option<bool> {
        use crate::computed_style::DisplayValue;
        let mut rendered = true;
        let mut at = id;
        loop {
            let node = self.get(at)?;
            rendered &= node.computed_style.display != DisplayValue::None;
            match node.parent {
                Some(parent) => at = parent,
                None => return (at == self.root_id).then_some(rendered),
            }
        }
    }

    /// Whether `id` is an element of the document with no scroll offset, as
    /// last styled: it is hidden, or no scroll container. Not one out of the
    /// document: an offset written to it is for the box it will have.
    fn has_no_offset(&self, id: RawNodeId) -> bool {
        let Some(node) = self.get(id).filter(|n| n.is_element()) else {
            return false;
        };
        let scrolls = node.is_scroll_container();
        self.rendered_in_document(id)
            .is_some_and(|rendered| !(rendered && scrolls))
    }

    /// Whether `id` has a box that is a scroll container, as last styled.
    fn scrolls_as_styled(&self, id: RawNodeId) -> bool {
        self.get(id).is_some_and(|n| n.is_scroll_container())
            && self.rendered_in_document(id) == Some(true)
    }

    /// Whether `id` or an ancestor waits for a restyle, so that what it was
    /// last styled as may be out of date.
    fn restyle_owed(&self, id: RawNodeId) -> bool {
        if self.invalidation.full_style_walk {
            return true;
        }
        let mut at = Some(id);
        while let Some(node) = at.and_then(|id| self.get(id)) {
            let owed = node.has_snapshot
                || node
                    .stylo_element_data
                    .borrow()
                    .as_ref()
                    .is_none_or(|data| !data.hint.is_empty());
            if node.is_element() && owed {
                return true;
            }
            at = node.parent;
        }
        false
    }

    /// `id` has no box that scrolls: take its offset to 0, and keep `offset`,
    /// where it was scrolled to while it had one.
    fn put_offset_by(&mut self, id: RawNodeId, offset: (f64, f64), boxes_moved: bool) {
        self.nodes[id].scroll_offset = (0.0, 0.0);
        self.mark_offset_moved(id, boxes_moved);
        if offset != (0.0, 0.0) && !self.scroll.put_by.iter().any(|(n, _)| *n == id) {
            self.scroll.put_by.push((id, offset));
        }
    }

    /// Give each element whose box scrolls again the offset put by for it,
    /// held to its range, but on an axis written since. The app is told, by
    /// one `onscroll` after the layout, if that is not the offset put by.
    fn restore_offsets(&mut self, boxes_moved: bool) {
        let mut i = 0;
        while let Some(&(id, offset)) = self.scroll.put_by.get(i) {
            let Some(range) = self.scroll_range(id) else {
                i += 1;
                continue;
            };
            self.scroll.put_by.swap_remove(i);
            // Where the app last knew it: a write put by is not on the grid.
            let was = (
                self.snap_scroll_offset(offset.0),
                self.snap_scroll_offset(offset.1),
            );
            let (x, y) = range.hold(offset);
            let held = (self.snap_scroll_offset(x), self.snap_scroll_offset(y));
            let mut to = held;
            if let Some(write) = self.scroll.unsettled.iter_mut().find(|w| w.node == id) {
                write.before = was;
                let now = self.nodes[id].scroll_offset;
                if write.written[0].is_some() {
                    to.0 = now.0;
                }
                if write.written[1].is_some() {
                    to.1 = now.1;
                }
            }
            self.nodes[id].scroll_offset = to;
            self.mark_offset_moved(id, boxes_moved);
            if to != was {
                // With a write to settle this queues nothing: the write's own
                // event, against the offset put by, is the one.
                self.queue_scroll_event(id);
            }
        }
    }

    /// Layout moved `id`'s offset: mark it scrolled. `boxes_moved` as in
    /// [`RinchDocument::clamp_scroll_offsets`].
    fn mark_offset_moved(&mut self, id: RawNodeId, boxes_moved: bool) {
        if boxes_moved {
            // An absolute box placed past this scroller summed the old
            // offset (`out_of_flow::replace_all`).
            self.out_of_flow.abs_late_moves = true;
            self.mark_scrolled_in_place(id);
        } else {
            self.mark_scrolled(id);
        }
    }

    /// Note that `id`'s `scrollHeight` (`vertical`) or `scrollWidth` was
    /// answered as `extent`, beside a client size of `client`, if a layout is
    /// owed: a write of that value means the end the layout will find.
    pub(crate) fn note_extent_read(&self, id: RawNodeId, vertical: bool, extent: f64, client: f64) {
        if self.layout_is_current() {
            return;
        }
        self.scroll
            .stale_extents
            .borrow_mut()
            .insert((id, vertical), (extent, client));
    }

    /// Where a write of `value`, made with a layout owed, is headed: an
    /// infinity if it stands for an end (see the module docs), else `value`.
    pub(crate) fn scroll_aim(&self, id: RawNodeId, vertical: bool, value: f64) -> f64 {
        // A range that was empty makes the end 0, which is as likely to mean
        // the start.
        let is_end = |end: f64| end > 0.0 && (value.abs() - end).abs() < SAME_EXTENT;
        let to_end = self
            .scroll
            .stale_extents
            .borrow()
            .get(&(id, vertical))
            .is_some_and(|&(extent, client)| is_end(extent) || is_end(extent - client));
        // Leftward is the end of an rtl box, and of no other.
        if to_end && (value > 0.0 || !vertical) {
            f64::INFINITY.copysign(value)
        } else {
            value
        }
    }

    /// Where a smooth write of `value` is headed: held to the range if the
    /// layout is current, else for the animator to hold once it is.
    pub(crate) fn smooth_scroll_target(&self, id: RawNodeId, vertical: bool, value: f64) -> f64 {
        let value = if value.is_nan() { 0.0 } else { value };
        if !self.layout_is_current() || !self.has_box(id) {
            return self.scroll_aim(id, vertical, value);
        }
        match self.scroll_range(id) {
            Some(range) => {
                let (x, y) = range.hold((value, value));
                if vertical { y } else { x }
            }
            None if value.is_finite() => value,
            None => 0.0,
        }
    }

    /// Write `id`'s offset on the axes given, as an instant `scrollTo` does,
    /// and queue its `onscroll` if that moved it. Held to the range here, or
    /// by the next layout when one is owed (see the module docs).
    pub(crate) fn write_scroll_offset(
        &mut self,
        id: RawNodeId,
        left: Option<f64>,
        top: Option<f64>,
    ) {
        let Some(node) = self.get(id) else { return };
        let before = node.scroll_offset;
        let current = self.layout_is_current();
        if current && self.has_no_offset(id) {
            return;
        }
        let settled = current && self.has_box(id);
        let sure = !settled && self.scrolls_as_styled(id) && !self.restyle_owed(id);
        // Only where it is used: with a layout owed the extents are measured
        // afresh, for a range the value is not held to.
        let to_end = [left, top].iter().flatten().any(|v| v.is_infinite());
        let range = (settled || to_end).then(|| self.scroll_range(id)).flatten();
        let mut offset = before;
        let mut aims = [None, None];
        for (axis, value) in [left, top].into_iter().enumerate() {
            let Some(value) = value else { continue };
            // As JavaScript converts it.
            let value = if value.is_nan() { 0.0 } else { value };
            let vertical = axis == 1;
            aims[axis] = Some(if settled {
                value
            } else {
                self.scroll_aim(id, vertical, value)
            });
            // Something to read until it settles: an infinity is the end the
            // box has now.
            let value = if value.is_finite() {
                value
            } else {
                range.map_or(0.0, |r| {
                    let (x, y) = r.hold((value, value));
                    if vertical { y } else { x }
                })
            };
            if vertical {
                offset.1 = value.max(0.0);
            } else {
                offset.0 = value;
            }
        }
        if settled && let Some(range) = range {
            // Only what was written: a range that changed with no layout is
            // the next one's to apply.
            let held = range.hold(offset);
            if left.is_some() {
                offset.0 = held.0;
            }
            if top.is_some() {
                offset.1 = held.1;
            }
        }
        if let Some(node) = self.nodes.get_mut(id) {
            node.scroll_offset = offset;
        }
        // Paint-dirty, and the hit cache's scroll invalidation: the extents
        // inside the scroller survive (#911).
        self.mark_scrolled(id);
        let after = self.nodes[id].scroll_offset;
        if settled {
            // Compared after `mark_scrolled`'s device snap, so a write that
            // lands where the box already was (a handler writing back the
            // offset it was told) fires nothing and cannot loop.
            if after != before {
                self.queue_scroll_event(id);
            }
            return;
        }
        let writes = &mut self.scroll.unsettled;
        let i = writes.iter().position(|w| w.node == id).unwrap_or_else(|| {
            writes.push(UnsettledScroll {
                node: id,
                before,
                written: [None, None],
                sure: [None, None],
                moved: false,
            });
            writes.len() - 1
        });
        for (axis, at) in [after.0, after.1].into_iter().enumerate() {
            if let Some(aim) = aims[axis] {
                writes[i].written[axis] = Some(Written { offset: at, aim });
                if sure {
                    writes[i].sure[axis] = Some(aim);
                }
            }
        }
    }

    /// Whether `id` has a write the end of the next `resolve_layout` settles.
    pub(crate) fn scroll_unsettled(&self, id: RawNodeId) -> bool {
        self.scroll.unsettled.iter().any(|w| w.node == id)
    }

    /// Hold every offset written since the last layout to the range that
    /// layout gave its box. The first half of settling, before the snap
    /// containers are re-snapped; [`Self::finish_scroll_writes`] is the other.
    pub(crate) fn settle_scroll_writes(&mut self) {
        for i in 0..self.scroll.unsettled.len() {
            let write = self.scroll.unsettled[i];
            let Some(range) = self.scroll_range(write.node) else {
                if self.has_no_offset(write.node) {
                    // At 0 now, with no event for that. A write made before
                    // the box stopped scrolling is where it comes back to,
                    // and has its event; one made after did nothing.
                    let (x, y) = write.before;
                    let put = (write.sure[0].unwrap_or(x), write.sure[1].unwrap_or(y));
                    let at = (
                        self.snap_scroll_offset(put.0),
                        self.snap_scroll_offset(put.1),
                    );
                    self.scroll.unsettled[i].moved = at != write.before;
                    self.put_offset_by(write.node, put, false);
                    self.scroll.unsettled[i].before = (0.0, 0.0);
                }
                continue;
            };
            let now = self.nodes[write.node].scroll_offset;
            let toward = |axis: usize, now: f64| match write.written[axis] {
                Some(w) if w.offset == now => w.aim,
                _ => now,
            };
            let (x, y) = range.hold((toward(0, now.0), toward(1, now.1)));
            let to = (self.snap_scroll_offset(x), self.snap_scroll_offset(y));
            if to != now {
                self.nodes[write.node].scroll_offset = to;
                self.mark_scrolled(write.node);
            }
        }
    }

    /// Queue the `onscroll` of each box a write since the last layout has
    /// moved, now that it is where it stays.
    pub(crate) fn finish_scroll_writes(&mut self) {
        self.scroll.stale_extents.get_mut().clear();
        for write in std::mem::take(&mut self.scroll.unsettled) {
            if self
                .get(write.node)
                .is_some_and(|n| write.moved || n.scroll_offset != write.before)
            {
                self.queue_scroll_event(write.node);
            }
        }
    }
}

impl RinchDocument {
    /// Clamp every scroll container's offset to its range, on both axes
    /// (#1368). After layout changes (e.g., viewport resize), a container's
    /// content or visible area may have changed, making the old scroll offset
    /// too large.
    ///
    /// A write still to settle is left alone: this may not be the pass's last
    /// layout (an item that gained its marker's line is laid out again), and a
    /// write to the end, clamped to an earlier one, would have lost its aim.
    ///
    /// Each clamp is marked as the scroll it is, after a compute too: that
    /// damages the boxes whose own rects changed, and a clamp moves the rest of
    /// the scroller's content on screen with them.
    ///
    /// `boxes_moved` says the caller is a pass that moves boxes, and places
    /// the absolute ones again after this.
    pub(crate) fn clamp_scroll_offsets(&mut self, boxes_moved: bool) {
        use crate::paint::scrollbar::{
            ROUNDED_RANGE_SLACK, content_extents_in_flow, content_extents_in_flow_rounded,
        };
        self.tree.restore_offsets(boxes_moved);
        let scrolled: Vec<RawNodeId> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| n.scroll_offset != (0.0, 0.0))
            .map(|(id, _)| id)
            .collect();
        // Before any range is measured: such a box clips nothing, so its
        // offset is in the extents of the scroller above it.
        for &id in &scrolled {
            if self.tree.has_no_offset(id) && !self.tree.scroll_unsettled(id) {
                let offset = self.tree.nodes[id].scroll_offset;
                self.tree.put_offset_by(id, offset, boxes_moved);
            }
        }
        let mut clamps: Vec<(RawNodeId, (f64, f64))> = Vec::new();
        for id in scrolled {
            let node = &self.tree.nodes[id];
            let offset = node.scroll_offset;
            if offset == (0.0, 0.0) || !node.is_scroll_container() {
                continue;
            }
            let (visible_w, visible_h) = visible_extents(&self.tree, id);
            let rtl = scrolls_from_right(&self.tree, id);
            // Whether the offset is inside a range of `extents`, `slack` or
            // more from its end.
            let inside = |(w, h): (f64, f64), slack: f64| {
                let across = if rtl { 0.0 - offset.0 } else { offset.0 };
                let fits =
                    |at: f64, range: f64| at == 0.0 || (at > 0.0 && at <= (range - slack).max(0.0));
                fits(across, w - visible_w) && fits(offset.1, h - visible_h)
            };
            // The one extent walk (#995): the range the wheel, the bars and
            // `scroll_height - client_height` answer. A walk of its own here
            // (it was the direct `children` only) took back on every layout
            // pass the range that one grants: an anonymous box's lines, a
            // `display: contents` wrapper's children, an IFC root's inline
            // content.
            //
            // First without the absolute boxes listed for this container
            // from below its children (#770): they only add to the range, so
            // an offset inside the rest needs no clamp and the walk measures
            // none of them. That is the common case, a long list scrolled
            // anywhere but its end, whose layout would otherwise measure
            // every row's badge.
            //
            // And first from the rounded rects alone (#2116): an offset more
            // than their slack inside that range is inside the whole-pixel
            // one, so a layout measures no container unrounded for this.
            if inside(
                content_extents_in_flow_rounded(&self.tree, id),
                ROUNDED_RANGE_SLACK,
            ) || inside(content_extents_in_flow(&self.tree, id), 0.0)
            {
                continue;
            }
            let Some(range) = self.tree.scroll_range(id) else {
                continue;
            };
            let held = range.hold(offset);
            if held != offset && !self.tree.scroll_unsettled(id) {
                // On the device pixel grid, inside the range (#1543), so the
                // clamped offset is not clamped again next pass.
                clamps.push((
                    id,
                    (
                        self.tree.snap_scroll_offset(held.0),
                        self.tree.snap_scroll_offset(held.1),
                    ),
                ));
            }
        }
        for (id, offset) in clamps {
            self.tree.nodes[id].scroll_offset = offset;
            self.tree.mark_offset_moved(id, boxes_moved);
            // Queue a deferred scroll notification so the clamp isn't a silent
            // mutation (#144).
            self.tree.queue_scroll_event(id);
        }
    }
}
