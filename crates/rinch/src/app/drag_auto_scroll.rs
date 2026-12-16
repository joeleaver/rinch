//! Scrolling the container under a drag when the pointer nears its edge.

use super::*;

impl RinchApp {
    /// One frame of drag auto-scroll, run by the `AboutToWait` frame clock.
    ///
    /// While an element drag is live and its pointer is in the band along an
    /// edge of a scroll container under it
    /// ([`events::drag_auto_scroll_velocity`]), that container scrolls by the
    /// band's speed times the time since the last tick (capped; a first tick
    /// counts one frame), fires its `data-onscroll`, and — since the content
    /// under the still pointer moved — the drag is resolved again
    /// ([`Self::track_drag_pointer`]), so the drop target there hears
    /// `data-ondragover`. Each axis on its own (#2091): the nearest container
    /// that can still move vertically toward a top or bottom band scrolls
    /// vertically, and the nearest that can still move horizontally toward a
    /// left or right band scrolls horizontally — a column's list and the board
    /// row around it, in one frame, with the pointer in a corner of both. A
    /// list at its end lets the container around it take over.
    ///
    /// Answers whether the pointer is in such a band, which is whether the
    /// clock must keep turning.
    ///
    /// The hit test it needs is the one the drag's last resolve made
    /// ([`Self::track_drag_pointer`] keeps it in `drag_hit_memo`) whenever the
    /// hit cache's generation and the pointer are unchanged since and nothing
    /// was animating (`motion`: a transition or animation tick moves a
    /// `transform` without moving the generation), so a drag frame whose
    /// pointer is in no band costs no hit test.
    pub(crate) fn tick_drag_auto_scroll(
        &mut self,
        now: Instant,
        vp_w: f32,
        vp_h: f32,
        motion: bool,
    ) -> bool {
        use rinch_dom::paint::scrollbar::ScrollbarAxis;
        // An element drag, or an OS file drag showing a drop caret (#1649):
        // a file dragged over a long note scrolls it as an element drag does.
        let element = self.active_dnd.as_ref().map(|drag| drag.cursor);
        #[cfg(feature = "windowing")]
        let file = self
            .file_drag
            .as_ref()
            .filter(|drag| drag.caret.is_some() && !drag.suspended)
            .map(|drag| drag.cursor);
        #[cfg(not(feature = "windowing"))]
        let file: Option<(f32, f32)> = None;
        let Some((x, y)) = element.or(file) else {
            self.drag_auto_scroll_at = None;
            return false;
        };
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        if element.is_some() && !motion && self.hit_memo.get().is_none() {
            // `shared_hit` checks the generation and the point itself.
            self.hit_memo.set(self.drag_hit_memo);
        }
        let (vertical, horizontal) = {
            let d = doc.borrow();
            match self.shared_hit(&d, x, y) {
                Some(hit) => (
                    Self::drag_auto_scroll_container(&d, hit, ScrollbarAxis::Vertical, y, vp_h),
                    Self::drag_auto_scroll_container(&d, hit, ScrollbarAxis::Horizontal, x, vp_w),
                ),
                None => (None, None),
            }
        };
        // A hit test made afresh here (after motion) is the newest answer.
        if element.is_some() {
            self.drag_hit_memo = self.hit_memo.get();
        }
        if vertical.is_none() && horizontal.is_none() {
            self.drag_auto_scroll_at = None;
            return false;
        }
        let elapsed = self
            .drag_auto_scroll_at
            .map(|then| now.duration_since(then).as_secs_f32());
        self.drag_auto_scroll_at = Some(now);
        let step = events::drag_auto_scroll_step(elapsed);
        let mut scrolled: Vec<(u64, usize)> = Vec::new();
        let mut any_moved = false;
        {
            let mut doc_mut = doc.borrow_mut();
            if let Some((container, velocity)) = vertical {
                let dy = f64::from(velocity * step);
                let (moved, handler) = Self::scroll_vertically_by(&mut doc_mut, container, dy);
                any_moved |= moved;
                // A snap container settles once the auto-scroll stops
                // (`scroll_snap`).
                if moved {
                    self.snap_owe_settle(
                        &mut doc_mut,
                        container,
                        super::scroll_snap::Wait::AutoScroll,
                    );
                    doc_mut.snap_track(container);
                }
                if let Some(handler) = handler {
                    scrolled.push((container, handler));
                }
            }
            if let Some((container, velocity)) = horizontal {
                let dx = f64::from(velocity * step);
                let (moved, handler) = Self::scroll_horizontally_by(&mut doc_mut, container, dx);
                any_moved |= moved;
                if moved {
                    self.snap_owe_settle(
                        &mut doc_mut,
                        container,
                        super::scroll_snap::Wait::AutoScroll,
                    );
                    doc_mut.snap_track(container);
                }
                if let Some(handler) = handler
                    && !scrolled.iter().any(|(c, _)| *c == container)
                {
                    scrolled.push((container, handler));
                }
            }
        }
        if any_moved {
            self.scene_dirty = true;
            // Payloads read once both axes moved, so a container scrolled on
            // both fires once with both offsets.
            for (container, handler_id) in scrolled {
                let event = Self::scroll_event_for(&doc.borrow().tree, container);
                rinch_core::events::dispatch_scroll_event(
                    rinch_core::events::EventHandlerId(handler_id),
                    event,
                );
            }
            if element.is_some() {
                self.track_drag_pointer(vp_w, vp_h);
            } else {
                // The text under the still pointer moved: so does the drop
                // caret. The hit memo still names the point before the scroll.
                self.hit_memo.set(None);
                #[cfg(feature = "windowing")]
                self.place_file_drop_caret();
            }
        }
        true
    }

    /// The container a drag's pointer at `at` (its `y` for the vertical axis,
    /// its `x` for the horizontal) over `hit` auto-scrolls on `axis`, and how
    /// fast: the nearest ancestor of `hit` (or `hit`, or the body) that
    /// overflows on that axis, is not locked out (`lock_scroll`), has the
    /// pointer in one of its bands on that axis and can still move toward that
    /// band's edge. A container's bands are measured on the part of its painted
    /// box inside the viewport (`viewport` long on that axis); the body's on
    /// the viewport.
    pub(super) fn drag_auto_scroll_container(
        d: &RinchDocument,
        hit: u64,
        axis: rinch_dom::paint::scrollbar::ScrollbarAxis,
        at: f32,
        viewport: f32,
    ) -> Option<(u64, f32)> {
        use rinch_dom::paint::scrollbar::{ScrollbarAxis, overflows};
        let vertical = axis == ScrollbarAxis::Vertical;
        let tree = &d.tree;
        let chain = std::iter::successors(Some(hit), |&id| tree.get(id).and_then(|n| n.parent))
            .chain(std::iter::once(tree.body_id));
        for id in chain {
            if tree.get(id).is_none() || !overflows(tree, id, axis) || tree.scroll_locked_out(id) {
                continue;
            }
            let (start, end) = if id == tree.body_id {
                (0.0, viewport)
            } else {
                let (bx, by, bw, bh) = painted_element_box(tree, id);
                let (start, len) = if vertical { (by, bh) } else { (bx, bw) };
                (start.max(0.0), (start + len).min(viewport))
            };
            let velocity = events::drag_auto_scroll_velocity(at, start, end);
            if velocity == 0.0 {
                continue;
            }
            let nid = rinch_core::dom::NodeId(id);
            let offset = if vertical {
                d.scroll_top(nid)
            } else {
                d.scroll_left(nid)
            };
            // The ends the offset can reach, which are the range's ends on the
            // device pixel grid (#1543): at a fractional scale the last
            // fraction of a device pixel of a range off the grid is never
            // reached, and `offset < max` held for ever there. An rtl
            // container's horizontal range is `-range..=0` (#2546).
            let (min, max) = rinch_dom::paint::scrollbar::scroll_bounds(&d.tree, id, axis);
            let (min, max) = (
                d.tree.snap_scroll_offset(min),
                d.tree.snap_scroll_offset(max),
            );
            if (velocity < 0.0 && offset > min) || (velocity > 0.0 && offset < max) {
                return Some((id, velocity));
            }
        }
        None
    }
}
