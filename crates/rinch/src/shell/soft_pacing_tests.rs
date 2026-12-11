//! The software renderer's frame pacing (#3317), on a fake clock and a fake
//! frame-callback source: no test here reads the wall clock.

use super::*;
use crate::shell::softbuffer_renderer::{PresentTarget, Presenter};
use std::cell::Cell;
use std::rc::Rc;

/// 144 Hz, the display #3317 was measured on.
fn hz144() -> Duration {
    interval_of_millihertz(144_000)
}

/// An event loop on a fake clock whose app asks for a frame at every turn
/// (a running CSS animation), as the runtime does: a request answered
/// `Now` paints and presents at once; `Later` asks for nothing, so the loop
/// sleeps until the frame is due (`WaitUntil`) and asks for it then. With
/// nothing to sleep for, the next turn comes `spin` later: an unpaced loop
/// turns that fast. Answers the times of the presents in `span`.
fn run_animation(pacing: &mut SoftPacing, spin: Duration, span: Duration) -> Vec<Instant> {
    let start = Instant::now();
    let mut now = start;
    let mut presents = Vec::new();
    while now < start + span {
        // The turn's `AboutToWait`: the animation asks for a frame.
        let request = pacing.request(now);
        // The end of the turn: a deferred frame that is due is asked for.
        let redraw = match request {
            FrameRequest::Now => true,
            FrameRequest::Later(_) | FrameRequest::Dropped => pacing.take_due(now),
        };
        if redraw {
            pacing.presented(now);
            presents.push(now);
        }
        now = match (redraw, pacing.deadline()) {
            // Painting the frame and the next turn: `spin`.
            (true, _) | (false, None) => now + spin,
            // Asleep until the deferred frame is due.
            (false, Some(at)) => at.max(now + Duration::from_nanos(1)),
        };
    }
    presents
}

/// The bug: a loop that turns every 0.5 ms (a cheap frame on a fast
/// machine) presented 2000 frames a second. Paced, it presents one per
/// refresh, never two inside an interval.
#[test]
fn a_running_animation_presents_once_per_refresh_3317() {
    let mut pacing = SoftPacing::new(true);
    let now = Instant::now();
    pacing.set_interval(Some(hz144()), now);
    let presents = run_animation(
        &mut pacing,
        Duration::from_micros(500),
        Duration::from_secs(1),
    );
    assert!(
        (143..=145).contains(&presents.len()),
        "{} presents in a second at 144 Hz",
        presents.len()
    );
    for pair in presents.windows(2) {
        assert!(
            pair[1] - pair[0] >= hz144() - Duration::from_nanos(1),
            "two presents {:?} apart",
            pair[1] - pair[0]
        );
    }
}

/// A Wayland window is not held to an interval: its frame callbacks pace
/// it (`wayland_presents_once_per_frame_callback_3317`). Its requests go
/// out at once.
#[test]
fn a_callback_paced_window_is_not_held_3317() {
    let mut pacing = SoftPacing::new(false);
    let now = Instant::now();
    pacing.presented(now);
    assert_eq!(pacing.request(now), FrameRequest::Now);
    assert!(!pacing.wants_rate(now), "no rate to read");
}

/// Frames are due on a grid: one painted 3 ms late does not move the next
/// one back, and one late by more than an interval starts the grid again.
#[test]
fn frames_are_due_on_a_grid_3317() {
    let mut pacing = SoftPacing::new(true);
    let t0 = Instant::now();
    let iv = Duration::from_millis(10);
    pacing.set_interval(Some(iv), t0);
    pacing.presented(t0);
    assert_eq!(
        pacing.request(t0 + Duration::from_millis(4)),
        FrameRequest::Later(t0 + iv)
    );
    // Painted 3 ms after it was due: the next is due 10 ms after the last was.
    pacing.presented(t0 + Duration::from_millis(13));
    assert_eq!(
        pacing.request(t0 + Duration::from_millis(14)),
        FrameRequest::Later(t0 + 2 * iv)
    );
    // Idle for a while: the next frame goes at once, and the grid starts at it.
    let late = t0 + Duration::from_millis(500);
    assert_eq!(pacing.request(late), FrameRequest::Now);
    pacing.presented(late);
    assert_eq!(
        pacing.request(late + Duration::from_millis(1)),
        FrameRequest::Later(late + iv)
    );
}

/// A deferred frame is taken once, at its time, and not before.
#[test]
fn a_deferred_frame_is_due_once_3317() {
    let mut pacing = SoftPacing::new(true);
    let t0 = Instant::now();
    pacing.set_interval(Some(Duration::from_millis(10)), t0);
    pacing.presented(t0);
    let due = t0 + Duration::from_millis(10);
    assert_eq!(
        pacing.request(t0 + Duration::from_millis(2)),
        FrameRequest::Later(due)
    );
    assert_eq!(pacing.deadline(), Some(due));
    assert!(!pacing.take_due(t0 + Duration::from_millis(9)));
    assert!(pacing.take_due(due));
    assert!(!pacing.take_due(due), "taken once");
    assert_eq!(pacing.deadline(), None);
    // A request at the due time goes at once, and clears the deferral.
    assert_eq!(
        pacing.request(t0 + Duration::from_millis(3)),
        FrameRequest::Later(due)
    );
    assert_eq!(pacing.request(due), FrameRequest::Now);
    assert_eq!(pacing.deadline(), None);
}

/// An occluded window draws nothing, however often it is asked, and asks
/// for one frame when it is shown again; a window shown with nothing missed
/// asks for none.
#[test]
fn an_occluded_window_draws_nothing_until_shown_3317() {
    for by_interval in [true, false] {
        let mut pacing = SoftPacing::new(by_interval);
        let t0 = Instant::now();
        pacing.set_interval(Some(hz144()), t0);
        assert!(!pacing.set_occluded(true));
        let presents = run_animation(
            &mut pacing,
            Duration::from_millis(1),
            Duration::from_secs(1),
        );
        assert!(
            presents.is_empty(),
            "{by_interval}: {} presents",
            presents.len()
        );
        assert_eq!(pacing.deadline(), None, "no wake while occluded");
        assert!(pacing.set_occluded(false), "the missed frame is asked for");
        assert!(!pacing.set_occluded(true));
        assert!(!pacing.set_occluded(false), "nothing missed this time");
    }
}

/// A frame deferred when the window is occluded is dropped with the rest,
/// and asked for when it is shown.
#[test]
fn a_deferred_frame_is_dropped_by_occlusion_3317() {
    let mut pacing = SoftPacing::new(true);
    let t0 = Instant::now();
    pacing.set_interval(Some(Duration::from_millis(10)), t0);
    pacing.presented(t0);
    assert!(matches!(pacing.request(t0), FrameRequest::Later(_)));
    assert!(!pacing.set_occluded(true));
    assert_eq!(pacing.deadline(), None);
    assert!(!pacing.take_due(t0 + Duration::from_secs(1)));
    assert!(pacing.set_occluded(false));
}

/// The refresh rate is read at the first frame and again a second later (a
/// window moved to another monitor); an unknown or zero rate is 60 Hz.
#[test]
fn the_refresh_rate_is_read_again_each_second_3317() {
    let mut pacing = SoftPacing::new(true);
    let t0 = Instant::now();
    assert!(pacing.wants_rate(t0));
    pacing.set_interval(None, t0);
    assert_eq!(pacing.interval(), FALLBACK_INTERVAL);
    assert!(!pacing.wants_rate(t0 + Duration::from_millis(999)));
    assert!(pacing.wants_rate(t0 + RATE_RECHECK));
    pacing.set_interval(Some(Duration::ZERO), t0 + RATE_RECHECK);
    assert_eq!(pacing.interval(), FALLBACK_INTERVAL);
    pacing.set_interval(Some(hz144()), t0 + RATE_RECHECK);
    assert_eq!(pacing.interval(), hz144());
    let us = interval_of_millihertz(144_000).as_micros();
    assert_eq!(us, 6944, "144 Hz");
    assert_eq!(
        interval_of_millihertz(59_940).as_micros(),
        16683,
        "59.94 Hz"
    );
}

/// winit's frame-callback rule on Wayland, as a stand-in target models it:
/// a frame callback asked for (`pre_present_notify`) and not yet answered
/// holds the window's `RedrawRequested`. The compositor answers once a
/// refresh.
struct CallbackSource {
    /// A callback was asked for and the compositor has not answered.
    outstanding: Rc<Cell<bool>>,
    /// Presents made while a callback was outstanding: frames the display
    /// cannot show.
    presents: Rc<Cell<usize>>,
    /// The callback was asked for since the last present: it must ride the
    /// present's commit, so it comes first.
    asked: Cell<bool>,
}

impl PresentTarget for CallbackSource {
    fn present(
        &mut self,
        _pixels: &[u8],
        _width: u32,
        _height: u32,
        _changes: crate::shell::softbuffer_renderer::damage::Changes<'_>,
    ) {
        assert!(
            self.asked.replace(false),
            "a present without a frame callback asked for just before it"
        );
        self.presents.set(self.presents.get() + 1);
    }

    fn resize(&mut self, _width: u32, _height: u32) {}

    fn request_frame_callback(&self) {
        self.asked.set(true);
        self.outstanding.set(true);
    }
}

/// On Wayland every software present asks for a frame callback in its
/// commit, so a running animation presents once per callback the compositor
/// answers: winit delivers no redraw before it. Without the callback the
/// loop presented at every turn, as #3317 measured.
#[test]
fn wayland_presents_once_per_frame_callback_3317() {
    let outstanding = Rc::new(Cell::new(false));
    let presents = Rc::new(Cell::new(0));
    let (o, p) = (outstanding.clone(), presents.clone());
    let mut presenter = Presenter::new(true, None, move |_, _| CallbackSource {
        outstanding: o.clone(),
        presents: p.clone(),
        asked: Cell::new(false),
    });
    let pixels = [0u8; 4];
    let now = Instant::now();
    let mut callbacks = 0;
    // A second of 0.5 ms turns; the compositor answers every 7 turns
    // (about 144 Hz).
    for turn in 0..2000u64 {
        if turn % 7 == 6 && outstanding.replace(false) {
            callbacks += 1;
        }
        // The animation asks for a frame every turn; winit delivers the
        // redraw only with no callback outstanding.
        if !outstanding.get() {
            assert!(presenter.present_frame(&pixels, 1, 1, turn + 1, None, now));
        }
    }
    assert_eq!(presenter.presents() as usize, presents.get());
    assert!(
        presents.get() <= callbacks + 1,
        "{} presents for {callbacks} frame callbacks",
        presents.get()
    );
    assert!(callbacks > 250, "the compositor answered {callbacks}");
}
