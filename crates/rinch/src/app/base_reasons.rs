//! Why a window's `GameViewport`s cannot be split as its base layer now
//! (#3929): what `BaseFallback` stays layered for.
//!
//! While the window is layered, every paint asks whether the split would be
//! refused (`VelloPainter::begin_probe`), in the paint the frame makes
//! anyway. A reason stands until a paint reaches its place and does not find
//! it: whatever ends one (an opacity animation settles, an element goes or
//! moves) damages the place it was seen at, and what is still there is painted
//! again and found again.

use peniko::kurbo::Rect;
use rinch_dom::paint::BaseRefusal;
use rinch_dom::paint::painter::Refusal;
use rinch_dom::paint::slicing::SplitProbe;

/// More places than this are kept as one that holds them.
const MAX_REASONS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Reason {
    what: &'static str,
    /// Device pixels; empty: found by every paint while it is there.
    at: Rect,
}

#[derive(Default)]
pub(super) struct BaseReasons {
    found: Vec<Reason>,
    /// A base viewport does not fit the split memory cap (D6). Only a paint of
    /// the whole window can tell: what the split holds depends on all of it.
    over_cap: bool,
}

fn meets(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

fn describe(why: Refusal) -> &'static str {
    match why {
        Refusal::GroupEffect => "an opacity, blend or mask around it",
        Refusal::Transform => "it is rotated or skewed",
        Refusal::Overlap => "it overlaps another surface",
        Refusal::MemoryCap => "the split memory cap",
        Refusal::Unsupported | Refusal::Probed => "a filter around it",
    }
}

impl BaseReasons {
    /// After a layered paint of `painted` (`None`: the whole window), which
    /// refused `refused` and found `probe`.
    pub(super) fn note_pass(
        &mut self,
        painted: Option<&[Rect]>,
        refused: &[BaseRefusal],
        probe: &SplitProbe,
        cap: u64,
    ) {
        self.found.retain(|r| {
            r.at.area() > 0.0 && painted.is_some_and(|p| !p.iter().any(|p| meets(p, &r.at)))
        });
        let refused = refused.iter().map(|r| Reason {
            what: describe(r.why),
            at: r.at,
        });
        let tainted = probe.tainted.iter().map(|&at| Reason {
            what: "something over it blends with what is behind",
            at,
        });
        for r in refused.chain(tainted) {
            if self.found.contains(&r) {
                continue;
            }
            let full = self.found.len() >= MAX_REASONS;
            match self.found.last_mut() {
                Some(last) if full => last.at = last.at.union(r.at),
                _ => self.found.push(r),
            }
        }
        if painted.is_none() {
            let costs: Vec<_> = probe
                .slices
                .iter()
                .map(crate::split_frame::SliceCost::of)
                .collect();
            let over = crate::split_frame::over_cap(&[], &costs, cap);
            self.over_cap = probe
                .slices
                .iter()
                .any(|s| s.base.is_some() && over.contains(&s.surface_id));
        }
    }

    /// What stands in the way of the split, `None` when nothing does.
    pub(super) fn standing(&self) -> Option<&'static str> {
        let found = self.found.first().map(|r| r.what);
        found.or(self.over_cap.then_some(describe(Refusal::MemoryCap)))
    }
}
