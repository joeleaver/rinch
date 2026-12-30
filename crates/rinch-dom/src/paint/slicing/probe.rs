//! Asking what the split would do, in a frame that splits nothing (#3929,
//! `VelloPainter::begin_probe`): the split's own checks run, every surface
//! stays in the scene, and each answer comes with the place it was seen at,
//! so that the runtime knows which later paint can change it.

use peniko::kurbo::Rect;
use vello::Scene;

use super::geometry::{open_bounds, overlaps, spill};
use super::{BlockedSplit, Open, Slicing, SurfaceSlice, ring_open};
use crate::paint::painter::SurfaceSplit;

/// What a frame that split nothing would have done if it had.
#[derive(Default)]
pub struct SplitProbe {
    /// The surfaces it would have split, in paint order.
    pub surfaces: Vec<ProbedSurface>,
    /// The surfaces it would have left in the scene for overlapping one of
    /// those: one entry for each it overlaps.
    pub blocked: Vec<BlockedSplit>,
    /// A scene that reads its backdrop was appended (the drag ghost), which
    /// every paint does while it is there, whether or not it reaches a surface.
    pub ghost_reads_backdrop: bool,
}

/// A surface a probed frame would have split. Rects are device pixels.
pub struct ProbedSurface {
    /// The slice. Its above scenes are empty: only whether there would be one
    /// is known.
    pub slice: SurfaceSlice,
    /// Its ink inside the window and the clips around it: a paint offers it
    /// when its damage meets this.
    pub shown: Rect,
    /// What holds everything drawn over its region, whole; the window when
    /// the bounds of something there are not known.
    pub above: Option<Rect>,
    /// Likewise for what reads its backdrop ([`SurfaceSlice::tainted`]).
    pub tainted: Option<Rect>,
}

/// [`ProbedSurface`]'s places, while the frame is painted.
#[derive(Clone, Copy, Default)]
pub(crate) struct Places {
    shown: Rect,
    above: Option<Rect>,
    tainted: Option<Rect>,
}

fn join(place: &mut Option<Rect>, at: Rect) {
    *place = Some(place.map_or(at, |p| p.union(at)));
}

impl Slicing {
    /// Where a surface offered now shows; nothing on a frame that is no probe.
    pub(super) fn places(&self, split: &SurfaceSplit) -> Places {
        let mut places = Places::default();
        if self.probe {
            places.shown = self
                .open
                .iter()
                .filter(|o| matches!(o, Open::Clip { .. }))
                .fold(split.ink.intersect(self.window), |r, o| {
                    r.intersect(open_bounds(o))
                });
        }
        places
    }

    /// Slice `i` is tainted by something drawn in `at`.
    pub(super) fn taint(&mut self, i: usize, at: Rect) {
        let s = &mut self.slices[i];
        s.out.tainted = true;
        if self.probe {
            join(&mut s.places.tainted, at.intersect(self.window));
        }
    }

    /// [`Self::draw`] on a probe: what it would have been drawn into.
    pub(super) fn draw_probed(&mut self, bounds: Option<Rect>) {
        // The frame of the surface just offered, which a split leaves out.
        if self.own_frame.take().is_some_and(|own| bounds == Some(own)) {
            return;
        }
        let bounds = bounds.map(spill);
        let at = bounds.map_or(self.window, |b| b.intersect(self.window));
        for i in 0..self.slices.len() {
            let s = &mut self.slices[i];
            if s.r.is_zero_area() || bounds.is_some_and(|b| !overlaps(b, s.r)) {
                continue;
            }
            join(&mut s.places.above, at);
            if s.above_out.is_none() {
                s.above_in_draws += 1;
                continue;
            }
            s.above_out_draws += 1;
            if ring_open(&self.open, s.remaining) {
                self.taint(i, at);
            }
        }
    }

    /// The probed frame's answer.
    pub(crate) fn finish_probe(mut self, below: &mut Scene) -> SplitProbe {
        let places: Vec<Places> = self.slices.iter().map(|s| s.places).collect();
        SplitProbe {
            blocked: std::mem::take(&mut self.blocked),
            ghost_reads_backdrop: self.ghost_reads_backdrop,
            surfaces: self
                .finish(below)
                .into_iter()
                .zip(places)
                .map(|(slice, p)| ProbedSurface {
                    slice,
                    shown: p.shown,
                    above: p.above,
                    tainted: p.tainted,
                })
                .collect(),
        }
    }
}
