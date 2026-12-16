//! Scroll snapping on the desktop (css-scroll-snap-1; design:
//! `docs/design/scroll-snap.md`, internals: `docs/internals/paint-and-damage.md`,
//! "Scroll snapping").
//!
//! A snap container is a scroll container whose `scroll-snap-type` is not
//! `none`. This module measures its areas (`geometry.rs`), chooses where a
//! scroll ends (`choose.rs`), snaps a programmatic scroll as it is written
//! (`dom_impl::scroll`), and re-snaps after a layout (`resnap.rs`). The app
//! (`rinch/src/app/scroll_snap.rs`) snaps gestures: it chooses a wheel notch's
//! or a key's target up front, and settles a pixel wheel or a scrollbar drag
//! once it ends, marking the container busy meanwhile. The scroll snap
//! events (`events.rs`) are queued as those snaps rest and as gestures head
//! somewhere new.
//!
//! The registry (`ScrollState::snap`) is empty in a document with no snap
//! container, and every entry point returns at once then.

mod choose;
mod events;
mod geometry;
mod resnap;

pub use choose::SnapStrategy;
pub use geometry::{rect_in_box, scroll_area_rect};

use crate::RinchDocument;
use crate::node::{NodeTree, RawNodeId, SnapRecord};
use choose::{AxisChoice, choose_axis};
use geometry::Geometry;

/// Where a choice leaves a container: the offset and the areas, `[x, y]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Choice {
    pub offset: (f64, f64),
    pub areas: [Option<RawNodeId>; 2],
}

impl Geometry {
    /// Choose on the axes in `axes` (`(x, y)`) that snap; the others keep
    /// `intended`. An axis's candidates are the areas that overlap the
    /// snapport on the other axis at the intended position, when the
    /// container snaps both axes (design §2).
    pub(crate) fn choose(
        &self,
        current: (f64, f64),
        intended: (f64, f64),
        strategy: SnapStrategy,
        axes: (bool, bool),
    ) -> Choice {
        let both = self.x.is_some() && self.y.is_some();
        let mut out = Choice {
            offset: intended,
            areas: [None, None],
        };
        for vertical in [false, true] {
            let wanted = if vertical { axes.1 } else { axes.0 };
            let Some(g) = self.axis(vertical).filter(|_| wanted) else {
                continue;
            };
            let other = self.axis(!vertical);
            let (cur, int, cross_at) = if vertical {
                (current.1, intended.1, intended.0)
            } else {
                (current.0, intended.0, intended.1)
            };
            let AxisChoice { offset, area } =
                choose_axis(g, self.mandatory, cur, int, strategy, |c| {
                    !both || other.is_none_or(|o| o.port.sees(cross_at, c.cross))
                });
            if vertical {
                out.offset.1 = offset;
                out.areas[1] = area;
            } else {
                out.offset.0 = offset;
                out.areas[0] = area;
            }
        }
        out
    }
}

impl NodeTree {
    /// `node`'s snap record, if it is listed.
    pub(crate) fn snap_record(&mut self, node: RawNodeId) -> Option<&mut SnapRecord> {
        self.scroll.snap.iter_mut().find(|r| r.node == node)
    }

    /// List `node` as a snap container if its style makes it one. Called as
    /// each style is assigned: one field test for a box that does not snap.
    pub(crate) fn note_snap_container(&mut self, node: RawNodeId) {
        let Some(n) = self.nodes.get(node) else {
            return;
        };
        if n.computed_style.scroll_snap_type.is_none() || !(n.scrolls_x() || n.scrolls_y()) {
            return;
        }
        if !self.scroll.snap.iter().any(|r| r.node == node) {
            self.scroll.snap.push(SnapRecord {
                node,
                rest: None,
                areas: [None, None],
                busy: false,
                reported: [None, None],
                heading: [None, None],
                fresh: true,
            });
        }
    }
}

impl RinchDocument {
    /// Whether `node` is a snap container that snaps on the vertical axis
    /// (`vertical`) or the horizontal one.
    pub fn snaps_on(&self, node: RawNodeId, vertical: bool) -> bool {
        self.tree.get(node).is_some_and(|n| {
            n.computed_style.scroll_snap_type.is_some_and(|t| {
                t.snaps(vertical)
                    && if vertical {
                        n.scrolls_y()
                    } else {
                        n.scrolls_x()
                    }
            })
        })
    }

    /// Where a scroll of `node` from `current` that would end at `intended`
    /// ends once snapped with `strategy`, on the axes in `axes` (`(x, y)`);
    /// `None` if `node` is not a snap container. Reads the layout as it is.
    pub fn snap_choose(
        &self,
        node: RawNodeId,
        current: (f64, f64),
        intended: (f64, f64),
        strategy: SnapStrategy,
        axes: (bool, bool),
    ) -> Option<(f64, f64)> {
        let geometry = self.snap_geometry(node)?;
        Some(geometry.choose(current, intended, strategy, axes).offset)
    }

    /// A gesture or glide began moving `node`: until
    /// [`Self::snap_gesture_ended`], the re-snap after layout leaves it alone.
    pub fn snap_gesture_began(&mut self, node: RawNodeId) {
        self.tree.note_snap_container(node);
        if let Some(r) = self.tree.snap_record(node) {
            r.busy = true;
        }
    }

    /// The gesture moving `node` has ended where it should rest (its glide
    /// reached a snap position, or a settle found none in reach): record what
    /// it rests on, so a later layout follows those areas.
    pub fn snap_gesture_ended(&mut self, node: RawNodeId) {
        let Some(offset) = self.tree.get(node).map(|n| n.scroll_offset) else {
            return;
        };
        let areas = self.snap_geometry(node).map_or([None, None], |g| {
            let c = g.choose(offset, offset, SnapStrategy::End, (true, true));
            let on = |a: f64, b: f64, area| ((a - b).abs() < 0.5).then_some(area).flatten();
            [
                on(c.offset.0, offset.0, c.areas[0]),
                on(c.offset.1, offset.1, c.areas[1]),
            ]
        });
        if let Some(r) = self.tree.snap_record(node) {
            r.busy = false;
            r.rest = Some(offset);
            r.areas = areas;
            self.tree.note_snap_rest(node, areas);
        }
    }

    /// The snap containers a gesture is moving.
    pub fn snap_busy(&self) -> Vec<RawNodeId> {
        self.tree
            .scroll
            .snap
            .iter()
            .filter(|r| r.busy)
            .map(|r| r.node)
            .collect()
    }

    /// Whether the boxes are laid out as the document now says: nothing owes
    /// a restyle, a layout or a text re-layout (the markers
    /// `resolve_layout` acts on). `dirty_nodes` is not one: it holds paint's
    /// list until the app takes it, after layout as well as before.
    pub(crate) fn layout_is_current(&self) -> bool {
        let inv = &self.tree.invalidation;
        !inv.styles_dirty
            && !inv.layout_dirty
            && inv.text_checks.is_empty()
            && inv.relative_offset_roots.is_empty()
            && self.tree.ifc.dirty_ifc_text_roots.is_empty()
            && self.tree.animations.animated_recascade.is_empty()
    }

    /// Snap a programmatic scroll of `node` to `intended` (design §3): the
    /// End choice on the axes written (`axes`), or `None` when `node` is not a
    /// snap container or its layout is not current (the re-snap after the
    /// next layout makes the choice then, from the offset written).
    pub(crate) fn snap_programmatic(
        &mut self,
        node: RawNodeId,
        intended: (f64, f64),
        axes: (bool, bool),
    ) -> Option<Choice> {
        self.tree.get(node)?.computed_style.scroll_snap_type?;
        if !self.layout_is_current() {
            // The next layout may move no box (a paint-only restyle), so it
            // is told to re-snap whether or not its epoch moves.
            self.tree.scroll.snap_owed = true;
            return None;
        }
        let geometry = self.snap_geometry(node)?;
        let current = self.tree.get(node)?.scroll_offset;
        Some(geometry.choose(current, intended, SnapStrategy::End, axes))
    }
}
