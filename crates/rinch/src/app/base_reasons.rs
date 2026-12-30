//! Why a window's `GameViewport`s cannot be split as its base layer now
//! (#3929): what `BaseFallback` stays layered for.
//!
//! While the window is layered, every paint asks whether the split would be
//! refused (`VelloPainter::begin_probe`), in the paint the frame makes
//! anyway. A partial paint sees only part of the page, so "not found" ends a
//! reason only when the paint would have found it. Each reason therefore
//! holds the places (`at`) one of which is damaged by whatever ends it, and
//! what paint finds it for certain ([`Judge`]):
//!
//! | Reason | `at` | Judged by |
//! |---|---|---|
//! | a group, a rotation, a filter around it | what shows of the viewport | a paint of `at` |
//! | it overlaps another surface | where the two show together | a paint of `at` |
//! | something over it reads its backdrop | where the two show together | a paint of `at` |
//! | the last two, one of them showing nothing or of unknown bounds | the same | a full paint |
//! | a drag ghost that reads its backdrop | the window | any paint: each draws it |
//! | the memory cap | the surfaces and what is over them | a full paint |
//!
//! After a paint that met `at`, a reason that was judged stands only if it was
//! found. One that was not judged stands in any case: known still to hold when
//! the paint found it, **in doubt** when it did not. Nothing is repainted for a
//! doubt here: `BaseFallback` asks for a full paint, which judges every reason,
//! at most once in `BASE_FALLBACK_FRAMES` frames.
//!
//! A game that comes, goes or changes the size of its frames damages nothing;
//! `BaseFallback` says so ([`BaseReasons::games_changed`]).

use peniko::kurbo::Rect;
use rinch_dom::paint::BaseRefusal;
use rinch_dom::paint::painter::Refusal;
use rinch_dom::paint::slicing::{ProbedSurface, SplitProbe};

use super::split_seen::covers;

/// More reasons than this are kept as one that holds the rest.
const MAX_REASONS: usize = 16;

/// What paint finds a reason if it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Judge {
    /// Any at all.
    Any,
    /// One that holds all of [`Reason::at`].
    Place,
    /// A full one.
    Window,
}

#[derive(Clone, Debug, PartialEq)]
struct Reason {
    what: &'static str,
    /// The viewport, and the surface it overlaps.
    who: [Option<usize>; 2],
    /// The size of the frames shown can bring or end it.
    sized: bool,
    /// Whole device pixels inside the window, never empty rects.
    at: Vec<Rect>,
    judge: Judge,
    /// The last paint that met it neither found nor judged it.
    doubt: bool,
}

#[derive(Default)]
pub(super) struct BaseReasons {
    list: Vec<Reason>,
    /// See [`Self::games_changed`].
    games_changed: bool,
}

fn meets(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

fn shows(r: &Rect) -> bool {
    r.width() > 0.0 && r.height() > 0.0
}

/// Where `a` and `b` show together, which a paint of both holds. A change of
/// either damages all that shows of it, so that place too; where there is
/// none, each of them. A paint may pass over one that shows nothing.
fn both(a: Rect, b: Rect) -> (Vec<Rect>, Judge) {
    let shared = a.intersect(b);
    if shows(&shared) {
        (vec![shared], Judge::Place)
    } else if shows(&a) && shows(&b) {
        (vec![a, b], Judge::Place)
    } else {
        (vec![a, b], Judge::Window)
    }
}

/// Whether `refusal` leaves any of a game to be shown as a layer: one that is
/// clipped away or outside `window` shows none, and is damage when it comes
/// into view.
pub(super) fn refuses(refusal: &BaseRefusal, window: Rect) -> bool {
    shows(&refusal.at.intersect(window))
}

impl Reason {
    fn new(
        what: &'static str,
        who: [Option<usize>; 2],
        sized: bool,
        window: Rect,
        (at, judge): (Vec<Rect>, Judge),
    ) -> Self {
        let inside = at.into_iter().filter(shows);
        let inside = inside.map(|r| r.expand().intersect(window));
        let mut reason = Self {
            what,
            who,
            sized,
            at: inside.filter(shows).collect(),
            judge,
            doubt: false,
        };
        if reason.at.is_empty() {
            // Nothing of it shows, so nothing says when it ends.
            reason.at = vec![window];
            reason.judge = Judge::Window;
        }
        reason
    }

    fn met_by(&self, painted: &[Rect]) -> bool {
        self.at
            .iter()
            .any(|at| painted.iter().any(|p| meets(p, at)))
    }

    fn judged_by(&self, painted: &[Rect]) -> bool {
        match self.judge {
            Judge::Any => true,
            Judge::Place => self.at.iter().all(|at| covers(painted, at)),
            Judge::Window => false,
        }
    }

    /// Hold the places of `other` too, as one that bounds them all if they are
    /// not in those held.
    fn hold(&mut self, other: &Self) {
        let held = |r: &Rect| self.at.iter().any(|at| at.union(*r) == *at);
        if !other.at.iter().all(held) {
            let all = self.at.iter().chain(&other.at).copied();
            self.at = all.reduce(|a, b| a.union(b)).into_iter().collect();
        }
        if self.judge != other.judge {
            self.judge = Judge::Window;
        }
        self.sized |= other.sized;
    }

    /// The reasons `refusal` is, given what else the paint found.
    fn of_refusal(refusal: &BaseRefusal, probe: &SplitProbe, window: Rect) -> Vec<Self> {
        let at = refusal.at.intersect(window);
        let id = refusal.surface_id;
        let around = |what, sized| {
            let place = (vec![at], Judge::Place);
            vec![Self::new(what, [id, None], sized, window, place)]
        };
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
                    .filter(|b| Some(b.surface_id) == id)
                    .filter_map(|b| by(b.by))
                    .map(|s| {
                        let who = [id, Some(s.slice.surface_id)];
                        let place = both(at, s.shown);
                        Self::new("it overlaps another surface", who, true, window, place)
                    })
                    .collect()
            }
        }
    }

    /// Something over `s` reads its backdrop.
    fn of_taint(s: &ProbedSurface, window: Rect) -> Option<Self> {
        let place = s.tainted?;
        let (at, mut judge) = both(place, s.shown);
        if covers(&[place], &window) {
            // Its bounds may not be known, so no part of the window is sure
            // to paint it.
            judge = Judge::Window;
        }
        let who = [Some(s.slice.surface_id), None];
        Some(Self::new(TAINT, who, true, window, (at, judge)))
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
                let place = (at.collect(), Judge::Window);
                Self::new("the split memory cap", [None; 2], true, window, place)
            })
    }
}

const TAINT: &str = "something over it blends with what is behind";

impl BaseReasons {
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
            let place = (vec![window], Judge::Any);
            now.push(Reason::new(TAINT, [None; 2], true, window, place));
        }
        let Some(painted) = painted else {
            now.extend(Reason::of_cap(probe, cap, window));
            self.list.clear();
            self.games_changed = false;
            now.into_iter().for_each(|r| self.add(r));
            return;
        };
        let mut known = vec![false; now.len()];
        self.list.retain_mut(|r| {
            if !r.met_by(painted) {
                return true;
            }
            if r.judged_by(painted) {
                return false;
            }
            // Found again, perhaps elsewhere: what ends it damages that place.
            r.doubt = true;
            for (n, known) in now.iter().zip(&mut known) {
                if (n.what, n.who) == (r.what, r.who) {
                    r.hold(n);
                    r.doubt = false;
                    *known = true;
                }
            }
            true
        });
        for (r, known) in now.into_iter().zip(known) {
            if !known {
                self.add(r);
            }
        }
    }

    fn add(&mut self, r: Reason) {
        if self.list.contains(&r) {
            return;
        }
        let full = self.list.len() >= MAX_REASONS;
        match self.list.last_mut() {
            Some(last) if full => {
                last.hold(&r);
                last.judge = Judge::Window;
            }
            _ => self.list.push(r),
        }
    }

    /// What stands in the way of the split, `None` when nothing does.
    pub(super) fn standing(&self) -> Option<&'static str> {
        self.list.first().map(|r| r.what)
    }

    /// Whether only a full paint can tell what stands.
    pub(super) fn in_doubt(&self) -> bool {
        self.games_changed || self.list.iter().any(|r| r.doubt)
    }

    /// The games shown are others (`other`), or their frames have another
    /// size. That damages nothing, and may end or bring a reason.
    pub(super) fn games_changed(&mut self, other: bool) {
        self.games_changed |= other || self.list.iter().any(|r| r.sized);
    }
}
