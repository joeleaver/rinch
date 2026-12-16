//! Choosing a snap position on one axis (`docs/design/scroll-snap.md` §2).
//!
//! Pure functions over a container's [`AxisGeometry`]: given where a scroll
//! started (`current`) and where it would have ended (`intended`), which
//! offset it ends at, and which area that is.

use super::geometry::{AxisGeometry, Candidate};
use crate::node::RawNodeId;

/// How a scroll picks among the snap positions (design §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapStrategy {
    /// The position nearest where the scroll ends: a programmatic scroll, a
    /// scroll into view, the end of a pixel-wheel or scrollbar gesture,
    /// Home/End, a re-snap. css-scroll-snap-1's end-position strategy.
    End,
    /// One notch of a line wheel: the position nearest where the notch
    /// would end, among those strictly ahead. Covering areas' edges are not
    /// stops (Chrome's notch leaves a tall area for the next position).
    Wheel,
    /// An arrow key: the next position ahead, a covering area's edges
    /// included.
    LineKey,
    /// A paging key: the position nearest where the page would end among
    /// those ahead, held at the first `scroll-snap-stop: always` area it
    /// would pass.
    PageKey,
}

/// The outcome on one axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AxisChoice {
    pub offset: f64,
    /// The area snapped to, `None` when the scroll did not snap.
    pub area: Option<RawNodeId>,
}

const EPS: f64 = 0.5;

/// Choose on one axis. `visible` filters the areas to those that overlap the
/// snapport on the other axis where the scroll ends (design §2).
pub(crate) fn choose_axis(
    geom: &AxisGeometry,
    mandatory: bool,
    current: f64,
    intended: f64,
    strategy: SnapStrategy,
    visible: impl Fn(&Candidate) -> bool,
) -> AxisChoice {
    let (min, max) = geom.port.bounds;
    let intended = intended.clamp(min, max);
    let unsnapped = AxisChoice {
        offset: intended,
        area: None,
    };
    let candidates: Vec<&Candidate> = geom.candidates.iter().filter(|c| visible(c)).collect();
    // Inside a covering area's range the scroll stands where it ends (§6.2.1).
    if let Some(c) = candidates.iter().find(|c| {
        c.covering
            .is_some_and(|(lo, hi)| intended >= lo - EPS && intended <= hi + EPS)
    }) {
        return AxisChoice {
            offset: intended,
            area: Some(c.area),
        };
    }
    let forward = intended > current;
    let ahead = |p: f64| {
        if strategy == SnapStrategy::End {
            true
        } else if forward {
            p > current + EPS
        } else {
            p < current - EPS
        }
    };
    let with_edges = strategy != SnapStrategy::Wheel;
    let mut points: Vec<(f64, &Candidate)> = Vec::new();
    for c in &candidates {
        points.push((c.pos, c));
        if with_edges && let Some((lo, hi)) = c.covering {
            points.push((lo, c));
            points.push((hi, c));
        }
    }
    points.retain(|(p, _)| ahead(*p));
    let reference = if strategy == SnapStrategy::LineKey {
        current
    } else {
        intended
    };
    let best = points.iter().copied().min_by(|a, b| {
        let (da, db) = ((a.0 - reference).abs(), (b.0 - reference).abs());
        da.total_cmp(&db)
            .then_with(|| (a.0 - current).abs().total_cmp(&(b.0 - current).abs()))
    });
    let Some((mut pick, mut area)) = best else {
        return unsnapped;
    };
    if strategy == SnapStrategy::PageKey {
        let between = |p: f64| {
            if forward {
                p > current + EPS && p < pick - EPS
            } else {
                p < current - EPS && p > pick + EPS
            }
        };
        if let Some(&(p, c)) = points
            .iter()
            .filter(|(p, c)| c.stop && between(*p))
            .min_by(|a, b| (a.0 - current).abs().total_cmp(&(b.0 - current).abs()))
        {
            (pick, area) = (p, c);
        }
    }
    if !mandatory && (pick - reference).abs() > geom.port.proximity() {
        return unsnapped;
    }
    AxisChoice {
        offset: pick,
        area: Some(area.area),
    }
}

#[cfg(test)]
#[path = "choose_tests.rs"]
mod tests;
