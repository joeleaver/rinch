//! The shrink rule ([`SHRINK_REMAKE_RATIO`]): a window presented far smaller
//! than its softbuffer surface has been makes a new surface, because
//! softbuffer never shrinks a surface's buffers.
//!
//! softbuffer's pools cannot be observed without a compositor, so these drive
//! [`Presenter`] with a stand-in target that records when it is made,
//! resized and dropped. The live figures (`examples/mem-probe`, scene
//! `resize`) are in the PR.

use super::{IdleTrimmed, PresentTarget, Presenter, SHRINK_REMAKE_RATIO};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// What happened to the stand-in targets, across every one made.
#[derive(Default)]
struct Log {
    /// The size each target was made at, in order.
    made: Vec<(u32, u32)>,
    /// Targets dropped.
    dropped: usize,
    /// Targets alive now, and the most alive at once.
    live: usize,
    max_live: usize,
    /// Each resize, as (which target, width, height).
    resized: Vec<(usize, u32, u32)>,
    /// Each present, as (which target, width, height).
    presented: Vec<(usize, u32, u32)>,
}

struct FakeTarget {
    log: Rc<RefCell<Log>>,
    /// Which target this is: its index in `Log::made`.
    id: usize,
}

impl PresentTarget for FakeTarget {
    fn present(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
        _changes: crate::shell::softbuffer_renderer::damage::Changes<'_>,
    ) {
        assert_eq!(pixels.len(), (width * height * 4) as usize);
        self.log
            .borrow_mut()
            .presented
            .push((self.id, width, height));
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.log.borrow_mut().resized.push((self.id, width, height));
    }
}

impl Drop for FakeTarget {
    fn drop(&mut self) {
        let mut log = self.log.borrow_mut();
        log.dropped += 1;
        log.live -= 1;
    }
}

fn presenter() -> (Presenter<FakeTarget>, Rc<RefCell<Log>>) {
    presenter_with(true, None)
}

fn presenter_with(
    retains: bool,
    idle_period: Option<Duration>,
) -> (Presenter<FakeTarget>, Rc<RefCell<Log>>) {
    let log = Rc::new(RefCell::new(Log::default()));
    let make = {
        let log = log.clone();
        move |w: u32, h: u32| {
            let mut l = log.borrow_mut();
            l.made.push((w, h));
            l.live += 1;
            l.max_live = l.max_live.max(l.live);
            FakeTarget {
                log: log.clone(),
                id: l.made.len() - 1,
            }
        }
    };
    (Presenter::new(retains, idle_period, make), log)
}

fn present(p: &mut Presenter<FakeTarget>, w: u32, h: u32) {
    p.present_pixels(&vec![0; (w * h * 4) as usize], w, h, Instant::now());
}

fn made(log: &Rc<RefCell<Log>>) -> usize {
    log.borrow().made.len()
}

#[test]
fn the_ratio_is_a_quarter_of_the_area() {
    // The documented threshold; the tests below are written against it.
    assert_eq!(SHRINK_REMAKE_RATIO, 4);
}

#[test]
fn a_big_shrink_remakes_the_target_once() {
    let (mut p, log) = presenter();
    present(&mut p, 1000, 1000);
    present(&mut p, 400, 400);
    {
        let l = log.borrow();
        assert_eq!(l.made, vec![(1000, 1000), (400, 400)]);
        assert_eq!(l.dropped, 1, "the large target is given back");
        assert_eq!(
            l.max_live, 1,
            "the old target is dropped before the new is made"
        );
        assert_eq!(
            l.presented.last(),
            Some(&(1, 400, 400)),
            "the new target shows the frame that made it"
        );
    }
    // Frames at the new size keep the new target.
    present(&mut p, 400, 400);
    present(&mut p, 380, 390);
    assert_eq!(made(&log), 2);
}

#[test]
fn a_shrink_to_exactly_a_quarter_remakes_and_just_above_does_not() {
    let (mut p, log) = presenter();
    present(&mut p, 1000, 1000);
    present(&mut p, 1000, 251);
    assert_eq!(made(&log), 1, "251/1000 of the area keeps the target");
    present(&mut p, 1000, 250);
    assert_eq!(made(&log), 2, "a quarter of the area remakes it");
}

#[test]
fn a_drag_that_shrinks_a_little_each_frame_remakes_only_at_each_quarter() {
    let (mut p, log) = presenter();
    // 1000x1000 down to 100x100, 10 px a frame: 91 frames.
    for side in (100..=1000).rev().step_by(10) {
        present(&mut p, side, side);
    }
    let l = log.borrow();
    // A remake at each quarter of the area of the target before it, measured
    // from the size it was made at: 500 (250,000 <= 1,000,000 / 4), 250
    // (62,500 <= 250,000 / 4) and 120 (14,400 <= 62,500 / 4).
    assert_eq!(
        l.made,
        vec![(1000, 1000), (500, 500), (250, 250), (120, 120)]
    );
    assert_eq!(l.max_live, 1);
}

#[test]
fn the_high_water_is_the_largest_size_not_the_last() {
    let (mut p, log) = presenter();
    present(&mut p, 1000, 1000);
    // Each step is far less than a quarter of the step before it, but the
    // target still holds the 1000x1000 buffers.
    present(&mut p, 700, 700);
    present(&mut p, 600, 600);
    assert_eq!(made(&log), 1);
    present(&mut p, 450, 450);
    assert_eq!(made(&log), 2, "202,500 px is under a quarter of 1,000,000");
}

#[test]
fn grows_never_remake() {
    let (mut p, log) = presenter();
    for side in (100..=2000).step_by(50) {
        present(&mut p, side, side);
    }
    assert_eq!(made(&log), 1);
    assert_eq!(log.borrow().dropped, 0);
}

#[test]
fn the_high_water_resets_after_a_remake() {
    let (mut p, log) = presenter();
    present(&mut p, 1000, 1000);
    present(&mut p, 400, 400);
    assert_eq!(made(&log), 2);
    // Measured against the new target's 160,000 px, not the old 1,000,000:
    // 300x300 is over a quarter of it.
    present(&mut p, 300, 300);
    assert_eq!(made(&log), 2);
    present(&mut p, 200, 200);
    assert_eq!(made(&log), 3, "40,000 px is a quarter of 160,000");
}

#[test]
fn a_grow_after_a_remake_raises_the_high_water_again() {
    let (mut p, log) = presenter();
    present(&mut p, 1000, 1000);
    present(&mut p, 400, 400);
    present(&mut p, 2000, 2000);
    assert_eq!(made(&log), 2, "a grow keeps the target");
    present(&mut p, 900, 900);
    assert_eq!(made(&log), 3, "810,000 px is under a quarter of 4,000,000");
}

#[test]
fn a_resize_counts_toward_the_high_water() {
    // softbuffer's X11 backend allocates its segment when it is configured,
    // before any present: a resize alone grows the buffers.
    let (mut p, log) = presenter();
    present(&mut p, 400, 400);
    p.resize(1000, 1000);
    assert_eq!(log.borrow().resized, vec![(0, 1000, 1000)]);
    present(&mut p, 400, 400);
    assert_eq!(made(&log), 2);
}

#[test]
fn a_resize_to_a_big_shrink_leaves_the_remake_to_the_present() {
    let (mut p, log) = presenter();
    present(&mut p, 1000, 1000);
    p.resize(400, 400);
    {
        let l = log.borrow();
        assert!(
            l.resized.is_empty(),
            "the old target is not configured again"
        );
        assert_eq!(l.dropped, 0, "nor dropped before a target replaces it");
    }
    present(&mut p, 400, 400);
    let l = log.borrow();
    assert_eq!(l.made, vec![(1000, 1000), (400, 400)]);
    assert_eq!(l.max_live, 1);
}

#[test]
fn a_resize_with_no_target_does_nothing() {
    let (mut p, log) = presenter();
    p.resize(400, 400);
    assert_eq!(made(&log), 0);
    assert!(log.borrow().resized.is_empty());
}

#[test]
fn a_small_resize_configures_the_target_it_has() {
    let (mut p, log) = presenter();
    present(&mut p, 1000, 1000);
    p.resize(900, 900);
    assert_eq!(log.borrow().resized, vec![(0, 900, 900)]);
    assert_eq!(made(&log), 1);
}

#[test]
fn the_target_an_idle_trim_remakes_starts_a_new_high_water() {
    let period = Duration::from_secs(2);
    let (p, log) = presenter_with(true, Some(period));
    let mut p = IdleTrimmed::new(p);
    let t0 = Instant::now();
    let px = |w: u32, h: u32| vec![0; (w * h * 4) as usize];
    p.present_pixels(&px(1000, 1000), 1000, 1000, t0);
    assert!(p.service_idle_trim(t0 + period));
    // The trim dropped the large target; the present makes one at 400x400,
    // and it is the only make: the shrink rule has no target to drop.
    p.present_pixels(&px(400, 400), 400, 400, t0 + period * 2);
    assert_eq!(log.borrow().made, vec![(1000, 1000), (400, 400)]);
    assert!(p.take_untrimmed());
    // Its high-water is its own 160,000 px.
    p.present_pixels(&px(300, 300), 300, 300, t0 + period * 2);
    assert_eq!(made(&log), 2);
}

#[test]
fn a_shrink_remake_is_not_reported_as_an_idle_trim() {
    // The `[PERF] trimmed` / `untrimmed` lines (#2852) are the idle trim's.
    let (mut p, _log) = presenter();
    present(&mut p, 1000, 1000);
    present(&mut p, 400, 400);
    assert!(!p.take_trimmed());
    assert!(!p.take_untrimmed());
}

#[test]
fn the_rule_holds_where_the_surface_does_not_keep_its_contents() {
    // X11 (`retains: false`) grows its buffers the same way.
    let (mut p, log) = presenter_with(false, None);
    present(&mut p, 1000, 1000);
    present(&mut p, 400, 400);
    assert_eq!(made(&log), 2);
}
