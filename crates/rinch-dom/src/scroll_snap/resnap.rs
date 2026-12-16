//! Re-snapping after a layout (`docs/design/scroll-snap.md` §3, "After a
//! layout"): a snap container that no gesture is moving goes on resting on
//! the areas it was snapped to, wherever the layout put them, or makes an
//! End choice from where it is when it is somewhere its last snap did not
//! leave it.

use super::SnapStrategy;
use super::geometry::Geometry;
use crate::RinchDocument;
use crate::node::{RawNodeId, SnapRecord};

/// Offsets this close are the same offset (the device grid is coarser).
const SAME: f64 = 0.5;

impl RinchDocument {
    /// Re-snap every snap container that is not busy, after a layout pass
    /// that moved boxes. Drops the entries that no longer snap. Nothing to
    /// do, and no cost, in a document with no snap container.
    pub(crate) fn resnap_after_layout(&mut self) {
        if self.tree.scroll.snap.is_empty() {
            return;
        }
        let records = std::mem::take(&mut self.tree.scroll.snap);
        let mut kept = Vec::with_capacity(records.len());
        for mut record in records {
            // A container that lost its box, its own `display: none` or an
            // ancestor's, starts afresh when it is shown again, as Chrome's
            // first snap of it reports its area (#3694).
            let hidden = self.tree.lacks_box(record.node);
            let geometry = (!hidden).then(|| self.snap_geometry(record.node)).flatten();
            let Some(geometry) = geometry else {
                if !record.fresh {
                    self.tree.note_snap_stopped(record.node, record.reported);
                }
                continue;
            };
            if !record.busy {
                self.resnap_one(&mut record, &geometry);
            }
            kept.push(record);
        }
        // A style assigned during the passes above cannot have listed a new
        // container (no style is assigned here), but keep any that were.
        kept.append(&mut self.tree.scroll.snap);
        self.tree.scroll.snap = kept;
    }

    fn resnap_one(&mut self, record: &mut SnapRecord, geometry: &Geometry) {
        let node = record.node;
        let current = self.tree.nodes[node].scroll_offset;
        let at_rest = record.rest.is_some_and(|rest| {
            let clamp = |v: f64, axis: Option<&super::geometry::AxisGeometry>| {
                axis.map_or(v, |g| v.clamp(g.port.bounds.0, g.port.bounds.1))
            };
            let near = |a: f64, b: f64| (a - b).abs() < SAME;
            (near(current.0, rest.0) || near(current.0, clamp(rest.0, geometry.x.as_ref())))
                && (near(current.1, rest.1) || near(current.1, clamp(rest.1, geometry.y.as_ref())))
        });
        let end = geometry.choose(current, current, SnapStrategy::End, (true, true));
        let mut target = end.offset;
        let mut areas = end.areas;
        if at_rest {
            for (i, axis) in [geometry.x.as_ref(), geometry.y.as_ref()]
                .into_iter()
                .enumerate()
            {
                let Some(g) = axis else { continue };
                let cur = if i == 0 { current.0 } else { current.1 };
                let followed = record.areas[i].and_then(|area| follow(g, area, cur));
                let value = match followed {
                    Some(v) => {
                        areas[i] = record.areas[i];
                        v
                    }
                    // A proximity container resting where nothing was in
                    // reach stays there.
                    None if record.areas[i].is_none() && !geometry.mandatory => {
                        areas[i] = None;
                        cur.clamp(g.port.bounds.0, g.port.bounds.1)
                    }
                    None => continue,
                };
                if i == 0 {
                    target.0 = value;
                } else {
                    target.1 = value;
                }
            }
        }
        if (target.0 - current.0).abs() >= f64::EPSILON
            || (target.1 - current.1).abs() >= f64::EPSILON
        {
            self.tree.nodes[node].scroll_offset = target;
            self.tree.mark_scrolled(node);
            if self.tree.nodes[node].scroll_offset != current {
                self.tree.queue_scroll_event(node);
            }
        }
        record.rest = Some(self.tree.nodes[node].scroll_offset);
        record.areas = areas;
        let hears = self.tree.snap_hears(node);
        super::events::rest(record, areas, hears, &mut self.tree.scroll.snap_events);
    }
}

/// Where `area`, still a candidate on `g`'s axis, now holds the container
/// at `current`: its position, or for a covering area `current` kept inside
/// its range. `None` if it no longer offers a position.
fn follow(g: &super::geometry::AxisGeometry, area: RawNodeId, current: f64) -> Option<f64> {
    let c = g.candidates.iter().find(|c| c.area == area)?;
    Some(match c.covering {
        Some((lo, hi)) => current.clamp(lo.min(hi), hi.max(lo)),
        None => c.pos,
    })
}

impl crate::node::NodeTree {
    /// Whether `node` is gone or has no box: it or an ancestor is
    /// `display: none`.
    fn lacks_box(&self, node: RawNodeId) -> bool {
        let mut current = Some(node);
        while let Some(id) = current {
            let Some(n) = self.get(id) else {
                return true;
            };
            if n.computed_style.display == crate::computed_style::DisplayValue::None {
                return true;
            }
            current = n.parent;
        }
        false
    }
}
