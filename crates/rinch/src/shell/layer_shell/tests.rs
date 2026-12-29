//! Surface kinds and the layer state through a drag.

use super::*;

/// #2416: each window's surface kind is its own, read by its document's
/// code; everything else reads the main window's.
#[test]
fn each_window_publishes_and_reads_its_own_surface_kind() {
    // Keys of this test's own: the main window's kind is process-wide,
    // and other tests publish it.
    publish_surface_kind(Some(9), WindowSurfaceKind::Toplevel);
    publish_surface_kind(Some(11), WindowSurfaceKind::LayerShell);
    {
        let _doc = rinch_core::push_dispatching_doc(9);
        assert_eq!(published_surface_kind(), Some(WindowSurfaceKind::Toplevel));
    }
    {
        let _doc = rinch_core::push_dispatching_doc(11);
        assert_eq!(
            published_surface_kind(),
            Some(WindowSurfaceKind::LayerShell)
        );
    }
    forget_surface_kind(Some(9));
    forget_surface_kind(Some(11));
    assert_eq!(published_surface_kind_of(Some(9)), None);
    let _doc = rinch_core::push_dispatching_doc(9);
    assert_eq!(
        published_surface_kind(),
        published_surface_kind_of(None),
        "gone: the main window's"
    );
}

/// A compositor model for [`LayerState`]: it holds the surface at an
/// origin, reports the pointer relative to it, and applies the client's
/// margin commits in order, each followed by its `Moved`.
struct Compositor {
    origin: (f64, f64),
    /// Margin commits not processed yet.
    commits: std::collections::VecDeque<(f64, f64)>,
}

impl Compositor {
    fn local(&self, pointer: (f64, f64)) -> (f64, f64) {
        (pointer.0 - self.origin.0, pointer.1 - self.origin.1)
    }
    /// Process one commit; the client reads its `Moved`.
    fn apply_one(&mut self, state: &mut LayerState) -> bool {
        let Some(o) = self.commits.pop_front() else {
            return false;
        };
        self.origin = o;
        state.moved(moved_origin(
            ((o.0 * 1.5).round() as i32, (o.1 * 1.5).round() as i32),
            1.5,
        ));
        true
    }
}

/// The client's side of one pointer position: follow it, commit a move.
fn pointer_at(state: &mut LayerState, comp: &mut Compositor, pointer: (f64, f64)) {
    let (p, _) = state.follow(comp.local(pointer)).expect("a gesture");
    if Some(p) != state.position {
        state.place(p);
        comp.commits.push_back(p);
    }
}

/// Drag the grip at `grab` (over the surface at `start`) through `steps`
/// of `step`, the compositor processing `lag` commits behind; then the
/// rest. Returns where the surface ends and the largest distance it was
/// put from where the pointer wanted it.
fn drag(steps: usize, step: (f64, f64), lag: usize) -> ((f64, f64), f64) {
    let start = (80.0, 60.0);
    let grab = (16.0, 22.0);
    let mut state = LayerState::new(Some(start));
    state.gesture = Some(Gesture::start(
        GestureKind::Move,
        1,
        grab,
        start,
        (84.0, 84.0),
    ));
    let mut comp = Compositor {
        origin: start,
        commits: Default::default(),
    };
    let mut pointer = (start.0 + grab.0, start.1 + grab.1);
    let mut worst: f64 = 0.0;
    for _ in 0..steps {
        pointer = (pointer.0 + step.0, pointer.1 + step.1);
        pointer_at(&mut state, &mut comp, pointer);
        let want = (pointer.0 - grab.0, pointer.1 - grab.1);
        let p = state.position.unwrap();
        worst = worst.max((p.0 - want.0).abs().max((p.1 - want.1).abs()));
        while comp.commits.len() > lag {
            comp.apply_one(&mut state);
        }
    }
    while comp.apply_one(&mut state) {}
    (comp.origin, worst)
}

/// Every position is read against where the compositor had the surface
/// when it sent it, so a drag lands where the pointer ends at every
/// lag between commit and `Moved`: none (a slow mouse), a few, and all
/// of them (one burst read in one batch). Reading against the position
/// last set put the burst at 18380,11040 (the runaway); dropping the
/// positions read before a `Moved` left it 590 px short.
#[test]
fn a_drag_lands_under_the_pointer_at_every_lag() {
    for lag in [0, 1, 2, 3, 7, 60] {
        let (end, worst) = drag(60, (10.0, 6.0), lag);
        assert_eq!(end, (680.0, 420.0), "lag {lag}");
        assert_eq!(
            worst, 0.0,
            "lag {lag}: every move goes where the pointer is"
        );
    }
}

#[test]
fn a_moved_origin_is_the_logical_margins() {
    assert_eq!(moved_origin((150, 90), 1.5), (100.0, 60.0));
    assert_eq!(moved_origin((101, 61), 1.0), (101.0, 61.0));
    assert_eq!(moved_origin((250, 175), 1.25), (200.0, 140.0));
    assert_eq!(moved_origin((7, 9), 0.0), (7.0, 9.0), "a zero scale is 1x");
}

#[test]
fn a_centred_surface_is_applied_where_it_is_found() {
    let mut state = LayerState::new(None);
    assert_eq!(state.applied(), None);
    state.place_centred((598.0, 358.0));
    assert_eq!(state.applied(), Some((598.0, 358.0)));
    state.place((600.0, 360.0));
    assert_eq!(
        state.applied(),
        Some((598.0, 358.0)),
        "a move is not where the compositor has the surface until its Moved"
    );
    state.moved((600.0, 360.0));
    assert_eq!(state.applied(), Some((600.0, 360.0)));
}
