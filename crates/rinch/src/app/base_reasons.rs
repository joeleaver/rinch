//! Why a window's `GameViewport`s cannot be split as its base layer now
//! (#3929): what `BaseFallback` stays layered for.
//!
//! While the window is layered, every paint asks whether the split would be
//! refused (`VelloPainter::begin_probe`), in the paint the frame makes
//! anyway. A partial paint sees only part of the page, so "not found" ends a
//! reason only when the paint could have found it. Each reason therefore
//! holds two sets of places:
//!
//! - **`at`**: whatever ends the reason damages one of them. Damage that meets
//!   none leaves it standing.
//! - **`judge`**: a paint that holds all of them finds the reason if it is
//!   there. Damage that meets `at` is grown to them ([`BaseReasons::grow`]),
//!   so a reason in doubt is judged in that same frame.
//!
//! | Reason | `at` | `judge` |
//! |---|---|---|
//! | a group, a rotation, a filter around it | what shows of the viewport | a pixel of it |
//! | it overlaps another surface | where the two show together | a pixel of each |
//! | something over it reads its backdrop | that thing | all of it |
//! | the same, bounds unknown | the window | the window |
//! | a drag ghost that reads its backdrop | the window | nothing: every paint draws it |
//! | the memory cap | the surfaces and what is over them | the window |
//!
//! A game that comes, goes or changes the size of its frames damages nothing;
//! `BaseFallback` then asks for a full paint ([`BaseReasons::sized`]).

use peniko::kurbo::Rect;
use rinch_dom::paint::painter::Refusal;
use rinch_dom::paint::slicing::{ProbedSurface, SplitProbe};
use rinch_dom::paint::{BaseRefusal, DamageRegion};

use super::split_seen::covers;

/// More reasons than this are kept as one that holds the rest.
const MAX_REASONS: usize = 16;

#[derive(Clone, Debug, PartialEq)]
struct Reason {
    what: &'static str,
    /// The size of the frames shown can bring or end it.
    sized: bool,
    /// Device pixels, inside the window, never empty rects.
    at: Vec<Rect>,
    judge: Vec<Rect>,
}

#[derive(Default)]
pub(super) struct BaseReasons(Vec<Reason>);

fn meets(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

fn shows(r: &Rect) -> bool {
    r.width() > 0.0 && r.height() > 0.0
}

/// The pixel in the middle of `r`: damage there paints whatever `r` bounds.
fn pixel(r: &Rect) -> Rect {
    let c = r.center();
    Rect::new(
        c.x.floor(),
        c.y.floor(),
        c.x.floor() + 1.0,
        c.y.floor() + 1.0,
    )
}

/// Where `a` and `b` show together. A change of either damages all that shows
/// of it, so that place too; where there is none, each of them.
fn both(a: Rect, b: Rect) -> Vec<Rect> {
    let shared = a.intersect(b);
    if shows(&shared) {
        vec![shared]
    } else {
        vec![a, b]
    }
}

/// Whether `refusal` leaves any of a game to be shown as a layer: one that is
/// clipped away or outside `window` shows none, and is damage when it comes
/// into view.
pub(super) fn refuses(refusal: &BaseRefusal, window: Rect) -> bool {
    shows(&refusal.at.intersect(window))
}

impl Reason {
    fn new(what: &'static str, sized: bool, window: Rect, at: Vec<Rect>, judge: Vec<Rect>) -> Self {
        let inside = |rects: Vec<Rect>| -> Vec<Rect> {
            let inside = rects.into_iter().map(|r| r.intersect(window));
            inside.filter(shows).collect()
        };
        let (mut at, mut judge) = (inside(at), inside(judge));
        if at.is_empty() {
            // Nothing of it shows, so nothing says when it ends.
            at = vec![window];
            judge = vec![window];
        }
        Self {
            what,
            sized,
            at,
            judge,
        }
    }

    fn met_by(&self, painted: &[Rect]) -> bool {
        self.at
            .iter()
            .any(|at| painted.iter().any(|p| meets(p, at)))
    }

    /// The reasons `refusal` is, given what else the paint found.
    fn of_refusal(refusal: &BaseRefusal, probe: &SplitProbe, window: Rect) -> Vec<Self> {
        let at = refusal.at.intersect(window);
        let around = |what, sized| vec![Self::new(what, sized, window, vec![at], vec![pixel(&at)])];
        match refusal.why {
            Refusal::GroupEffect => around("an opacity, blend or mask around it", false),
            Refusal::Transform => around("it is rotated or skewed", false),
            // Nothing is refused for the cap on a probe: `over_cap`.
            Refusal::MemoryCap => around("the split memory cap", true),
            Refusal::Unsupported => around("a filter around it, or no frame that fits it", true),
            Refusal::Overlap => {
                let by = |id| probe.surfaces.iter().find(|s| s.slice.surface_id == id);
                probe
                    .blocked
                    .iter()
                    .filter(|b| Some(b.surface_id) == refusal.surface_id)
                    .filter_map(|b| by(b.by))
                    .map(|s| {
                        let judge = vec![pixel(&at), pixel(&s.shown)];
                        let at = both(at, s.shown);
                        Self::new("it overlaps another surface", true, window, at, judge)
                    })
                    .collect()
            }
        }
    }

    /// Something over `s` reads its backdrop.
    fn of_taint(s: &ProbedSurface, window: Rect) -> Option<Self> {
        let place = s.tainted?;
        let judge = vec![place, pixel(&s.shown)];
        Some(Self::new(TAINT, true, window, both(place, s.shown), judge))
    }

    /// The cap (D6), when a base viewport is among what does not fit. What the
    /// split holds depends on all of the window, so only a full paint tells.
    fn of_cap(probe: &SplitProbe, cap: u64, window: Rect) -> Option<Self> {
        let slices = probe.surfaces.iter().map(|s| &s.slice);
        let costs: Vec<_> = slices.map(crate::split_frame::SliceCost::of).collect();
        let over = crate::split_frame::over_cap(&[], &costs, cap);
        probe
            .surfaces
            .iter()
            .any(|s| s.slice.base.is_some() && over.contains(&s.slice.surface_id))
            .then(|| {
                let places = probe.surfaces.iter();
                let at = places.flat_map(|s| [Some(s.shown), s.above]).flatten();
                let at = at.collect();
                Self::new("the split memory cap", true, window, at, vec![window])
            })
    }
}

const TAINT: &str = "something over it blends with what is behind";

impl BaseReasons {
    /// Grow a layered frame's `damage` until it judges every reason it meets.
    /// True when that is the whole window.
    pub(super) fn grow(&self, damage: &mut DamageRegion) -> bool {
        let mut left: Vec<&Reason> = self.0.iter().collect();
        while let Some(i) = left.iter().position(|r| r.met_by(damage.rects())) {
            for place in &left.swap_remove(i).judge {
                if !covers(damage.rects(), place) && damage.add(*place) {
                    return true;
                }
            }
        }
        damage.is_full()
    }

    /// After a layered paint of `painted` (`None`: the whole `window`), which
    /// refused `refused` and found `probe`.
    pub(super) fn note_pass(
        &mut self,
        painted: Option<&[Rect]>,
        window: Rect,
        refused: &[BaseRefusal],
        probe: &SplitProbe,
        cap: u64,
    ) {
        self.0.retain(|r| {
            painted.is_some_and(|p| !(r.met_by(p) && r.judge.iter().all(|j| covers(p, j))))
        });
        // A viewport that nothing refuses is in the scene as well: it is the
        // probe that splits none.
        let would_split = |r: &BaseRefusal| {
            let mut ids = probe.surfaces.iter().map(|s| s.slice.surface_id);
            r.why == Refusal::Unsupported && ids.any(|id| Some(id) == r.surface_id)
        };
        let mut now: Vec<Reason> = refused
            .iter()
            .filter(|r| refuses(r, window) && !would_split(r))
            .flat_map(|r| Reason::of_refusal(r, probe, window))
            .collect();
        now.extend(
            probe
                .surfaces
                .iter()
                .filter_map(|s| Reason::of_taint(s, window)),
        );
        if probe.ghost_reads_backdrop {
            now.push(Reason::new(TAINT, true, window, vec![window], Vec::new()));
        }
        if painted.is_none() {
            now.extend(Reason::of_cap(probe, cap, window));
        }
        for r in now {
            if self.0.contains(&r) {
                continue;
            }
            let full = self.0.len() >= MAX_REASONS;
            match self.0.last_mut() {
                Some(last) if full => {
                    last.sized |= r.sized;
                    last.at.extend(r.at);
                    last.judge.extend(r.judge);
                }
                _ => self.0.push(r),
            }
        }
    }

    /// What stands in the way of the split, `None` when nothing does.
    pub(super) fn standing(&self) -> Option<&'static str> {
        self.0.first().map(|r| r.what)
    }

    /// Whether a change of the size of the games' frames alone, which damages
    /// nothing, may end what stands.
    pub(super) fn sized(&self) -> bool {
        self.0.iter().any(|r| r.sized)
    }
}
