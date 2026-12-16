//! The fling after the lift: its duration, distance and stall handling.

use super::*;

/// The fling, driven at one refresh rate and then at another, and the whole
/// of card K39 in one assertion.
///
/// Returns how far the list travelled and how long the coast lasted, given
/// a loop that turns every `tick_ms`. Before K39 these two runs disagreed
/// by a factor of two on the duration and agreed exactly on the distance,
/// because the friction was applied once per *call* and a call was worth
/// however long the panel felt like making it.
fn fling(tick_ms: u64) -> (f64, u64) {
    let mut f = Finger::new();
    f.act(0, TouchAction::Down, 100.0, 900.0);
    // Five moves of 40px, far enough past SCROLL_THRESHOLD to be a scroll
    // and fast enough to leave real velocity behind.
    for i in 1..=5 {
        f.act(i * 8, TouchAction::Move, 100.0, 900.0 - 40.0 * i as f32);
    }
    f.act(48, TouchAction::Up, 100.0, 700.0);

    let mut travelled = 0.0;
    let mut t = 48;
    let before = f.events.len();
    loop {
        t += tick_ms;
        f.tick(t);
        if !f.gesture.has_momentum() {
            break;
        }
        assert!(t < 20_000, "a fling that never settles is a hung list");
    }
    for e in &f.events[before..] {
        if let PlatformEvent::MouseWheel { delta_y, .. } = e {
            travelled += delta_y.abs();
        }
    }
    (travelled, t - 48)
}

/// A fling is a distance and a duration, and neither of them is the
/// display's business.
///
/// Card K37 paced the Android loop to the panel instead of to a hard-coded
/// 16ms, which was right, and turned every fling in the framework into a
/// function of the refresh rate, which was not. On the moto g stylus 5G the
/// same flick of the library list coasted for 1.4 seconds at 60Hz and 0.7
/// at 120Hz — same frames, same distance, half the time — and a list that
/// stops twice as fast as the one in every other app on the phone is what
/// "119fps that does not feel like 120" turned out to be made of.
///
/// This is the laptop-side version of that measurement, in the shape cards
/// K15 and K20 ask for: a thing found on hardware becomes a test that fails
/// without one.
#[test]
fn the_same_fling_lasts_the_same_time_at_any_refresh_rate() {
    let (d60, t60) = fling(16);
    let (d120, t120) = fling(8);
    let (d30, t30) = fling(33);

    assert!(
        t120.abs_diff(t60) <= 24 && t30.abs_diff(t60) <= 40,
        "the coast must last the same wall-clock time at 60Hz ({t60}ms), \
         120Hz ({t120}ms) and 30Hz ({t30}ms) — before card K39 the 120Hz \
         run was half the 60Hz one"
    );
    let spread = (d120 - d60).abs().max((d30 - d60).abs()) / d60;
    assert!(
        spread < 0.05,
        "and it must cover the same distance: 60Hz {d60:.0}px, 120Hz \
         {d120:.0}px, 30Hz {d30:.0}px"
    );
    assert!(
        d60 > 100.0,
        "a flick that travels {d60:.0}px is not testing a fling"
    );
}

/// The suite's standard flick, up to the frame before the gap: 40px of
/// finger every 8ms — 5000px/s, which is 83.33px per 60Hz tick — lifted at
/// t=48ms, with the loop turning on the lift's own instant and once more at
/// t=64ms.
///
/// Every stall fixture below starts here, so the only thing that varies
/// between them is the size of the gap that follows. By t=64 the fling has
/// been decayed once (one 16ms tick, `0.95^0.96`) and is travelling
/// 79.3px per tick rather than the 83.3 it launched at, which is why the
/// numbers those fixtures assert sit a few per cent under the launch
/// speed's round figures.
fn standard_flick() -> Finger {
    let mut f = Finger::new();
    f.act(0, TouchAction::Down, 100.0, 900.0);
    for i in 1..=5 {
        f.act(i * 8, TouchAction::Move, 100.0, 900.0 - 40.0 * i as f32);
    }
    f.act(48, TouchAction::Up, 100.0, 700.0);
    f.tick(64);
    f
}

/// The one wheel event a stalled frame owes, and the number
/// [`MOMENTUM_MAX_STEPS`] is worth.
///
/// A loop that missed 300ms — a sheet rasterising, a slow paint — owes
/// eighteen ticks. Paying all eighteen in one frame moves the list a
/// screenful between two pictures, which is worse than the stall it is
/// compensating for.
///
/// **The expected ceiling is a literal, and that is the point of it**
/// (issue #559). It used to be computed as `… * MOMENTUM_MAX_STEPS`, so
/// both sides of the comparison scaled with the constant under test and
/// `4.0 -> 8.0` — doubling how far one stalled frame may jump the list —
/// left the suite green. 334px is four 60Hz ticks of the 5000px/s finger
/// *this test scripted*, plus a pixel; the emitted 317px is that less the
/// one tick of decay `standard_flick` has already spent. The floor is what
/// pins the constant from the other side, and
/// `a_gap_below_the_clamp_is_paid_in_full` is what stops it being pinned
/// only where the clamp bites. Between them the pair brackets
/// `MOMENTUM_MAX_STEPS` to roughly [3.5, 4.2].
///
/// The derived form is kept as a second assertion, because it is a good
/// cross-check of a different thing: that the launch speed is in pixels per
/// tick and not the per-*sample* distance it was once confused with (see
/// [`VELOCITY_WINDOW`]). It is the *unit* that assertion pins, not the
/// number.
///
/// A gap this size is well inside [`MOMENTUM_MAX_STALL`]; past that bound
/// there is no wheel event to measure at all, which is
/// `a_gap_too_long_to_be_a_hitch_ends_the_fling`.
#[test]
fn a_stalled_frame_pays_at_most_four_ticks_of_fling() {
    let mut f = standard_flick();
    let before = f.events.len();
    f.tick(364); // 300ms of nothing: eighteen ticks owed, four payable
    let PlatformEvent::MouseWheel { delta_y, .. } = f.events[before] else {
        panic!("the stalled frame still owes one wheel event");
    };
    assert!(
        (280.0..334.0).contains(&delta_y.abs()),
        "one frame after a 300ms stall moved the list {:.0}px. Four 60Hz \
         ticks of a 5000px/s finger is 333px and this fling has decayed \
         once since the lift, so 317px is what it is worth; eight ticks \
         would be 635px and a quarter of a handset appearing between two \
         pictures.",
        delta_y.abs()
    );

    // The unit cross-check the derived form was always good for: the
    // launch speed is pixels per MOMENTUM_TICK, not the per-sample
    // distance. 40px every 8ms is 5000px/s is 83.3px per tick.
    let ceiling = 40.0 / 0.008 * MOMENTUM_TICK.as_secs_f64() * f64::from(MOMENTUM_MAX_STEPS);
    assert!(
        delta_y.abs() < ceiling + 1.0,
        "{:.0}px is past the {ceiling:.0}px that {MOMENTUM_MAX_STEPS} ticks \
         of this fling are worth",
        delta_y.abs()
    );
}

/// The clamp does not bite below itself, which is the half of
/// [`MOMENTUM_MAX_STEPS`] a ceiling assertion cannot see.
///
/// A 50ms gap is three ticks, and three ticks is what it must cost: a
/// clamp that fired here would make every dropped frame under-shoot, and
/// the assertion above — which only ever looks at a gap large enough to be
/// clamped — would not notice. Sampling one gap on each side of four ticks
/// is also what keeps this pair off the clamp's own fixed point, where a
/// gap of exactly [`MOMENTUM_MAX_STEPS`] ticks reads the same clamped or
/// not.
///
/// 250px is what a 5000px/s finger earns in 50ms, and the decay this fling
/// has already spent can only take away from it; 200px is a clamp at 2.5
/// ticks.
#[test]
fn a_gap_below_the_clamp_is_paid_in_full() {
    let mut f = standard_flick();
    let before = f.events.len();
    f.tick(114); // 50ms: three ticks, and no clamp in sight
    let PlatformEvent::MouseWheel { delta_y, .. } = f.events[before] else {
        panic!("the gap still owes one wheel event");
    };
    assert!(
        (200.0..251.0).contains(&delta_y.abs()),
        "a 50ms gap moved the list {:.0}px where three ticks of this fling \
         are worth 238px — a clamp that bites below \
         {MOMENTUM_MAX_STEPS} ticks makes every dropped frame under-shoot",
        delta_y.abs()
    );
}

/// A stall costs the fling the time it lasted: issue #557's decay half.
///
/// The strongest statement of it needs no knowledge of the curve at all.
/// The fling's velocity is a function of the wall clock, so **the instant
/// it settles on cannot depend on whether the loop was watching** — a
/// 400ms gap in the middle of a coast must move the finishing line by
/// nothing.
///
/// It used to move it by the whole stall and then some. The decay was
/// clamped to [`MOMENTUM_MAX_STEPS`] alongside the distance, so a gap of
/// any length cost the curve at most four ticks: measured on `158a05e`,
/// this flick ends at 1696ms undisturbed and at 2032ms with 400ms of
/// stall — and at 6632ms with five seconds of it, because the residue was
/// flat at 1568ms for *every* stall past 83ms.
///
/// Powers compose, so the tolerance here is a tick of quantisation and not
/// a fudge: `0.95^a * 0.95^b` is `0.95^(a+b)` exactly, whatever the loop
/// did in between.
#[test]
fn a_stall_does_not_extend_the_fling() {
    let (undisturbed, _) = standard_flick().coast_from(80);

    let mut stalled = standard_flick();
    let (settled, _) = stalled.coast_from(464); // 400ms of nothing at t=64

    assert!(
        settled.abs_diff(undisturbed) <= 32,
        "the fling settles at {undisturbed}ms when the loop keeps turning \
         and at {settled}ms after a 400ms stall. A stall is time passing, \
         and the curve is a function of time."
    );
}

/// A gap too long to be a hitch ends the fling: issue #557's other half.
///
/// Background the app mid-flick, make coffee, come back — and the list
/// resumes at essentially the speed it had when you left and runs out the
/// rest of its curve in front of you. Measured on `158a05e`, 1568ms of it
/// and 1518px, for a stall of 100ms or of five seconds alike.
///
/// **Charging the decay honestly does not fix this on its own**, which is
/// why there is a second bound rather than only the fix above: a one-second
/// gap takes `0.95^60` = 4.6% off the velocity, which still leaves seven
/// times [`MOMENTUM_MIN_VELOCITY`] and two thirds of a second of coast.
/// [`MOMENTUM_MAX_STALL`] argues the number; this asserts it from both
/// sides at 450ms and 550ms, well clear of the boundary, and then again on
/// the two instants either side of it.
///
/// **Both, because they pin different things.** The pair at 450/550ms says
/// the bound is somewhere between them, which is what a reader cares about
/// and what killed the 250ms and 1000ms mutants. It says nothing about
/// whether a gap of *exactly* `MOMENTUM_MAX_STALL` survives: `>` and `>=`
/// both pass it, and the review of #649 found that survivor. So 500ms and
/// 501ms are asserted too. A gap landing on the nanosecond is measure-zero
/// on a real clock and either spelling would be defensible — the point is
/// that the code has *made* a choice, and an unpinned choice is one a
/// refactor can reverse in silence. The `Duration` comparison is exact
/// integer nanoseconds, so this is not a float knife-edge.
#[test]
fn a_gap_too_long_to_be_a_hitch_ends_the_fling() {
    // Just inside: a bad half second is still a fling being interrupted.
    let mut survives = standard_flick();
    let before = survives.events.len();
    survives.tick(514); // 450ms
    assert!(
        survives.gesture.has_momentum(),
        "a 450ms gap is inside MOMENTUM_MAX_STALL and must not end the fling"
    );
    assert!(
        survives.events[before..].iter().any(|e| matches!(
            e,
            PlatformEvent::MouseWheel { delta_y, .. } if delta_y.abs() > 1.0
        )),
        "and it still owes the frame it stalled through"
    );

    // Just outside: nobody watched this, so there is nothing to resume.
    let mut ends = standard_flick();
    let before = ends.events.len();
    assert!(
        !ends
            .gesture
            .tick_momentum(ends.t0 + Duration::from_millis(614), &mut ends.events),
        "a 550ms gap is past MOMENTUM_MAX_STALL and the fling is over"
    );
    assert!(!ends.gesture.has_momentum(), "and it stays over");
    assert_eq!(
        ends.events.len(),
        before,
        "an abandoned fling emits nothing: {:?}",
        summarize(&ends.events[before..])
    );

    // The headline symptom, end to end: five seconds away, then the loop
    // turns again and the list does not move.
    let mut away = standard_flick();
    let (_, coast) = away.coast_from(5_064);
    assert_eq!(
        coast, 0.0,
        "the list travelled {coast:.0}px after a five-second absence"
    );

    // The lift is a tick like any other, so the same is true of an app
    // backgrounded in the instant after the flick — before the fling has
    // advanced even once. See `last_momentum` and issue #558.
    let mut at_the_lift = Finger::new();
    at_the_lift.act(0, TouchAction::Down, 100.0, 900.0);
    for i in 1..=5 {
        at_the_lift.act(i * 8, TouchAction::Move, 100.0, 900.0 - 40.0 * i as f32);
    }
    at_the_lift.act(48, TouchAction::Up, 100.0, 700.0);
    let (_, coast) = at_the_lift.coast_from(5_048);
    assert_eq!(
        coast, 0.0,
        "a flick the app was backgrounded on travelled {coast:.0}px when it \
         came back"
    );
}

/// The boundary is inclusive: exactly [`MOMENTUM_MAX_STALL`] survives.
///
/// Split out from the fixture above so that a failure names which half
/// broke — the bound moved, or its inclusivity flipped. See that fixture's
/// doc for why an unpinned `>` against `>=` is worth a test even though the
/// two are indistinguishable in the field.
#[test]
fn a_gap_of_exactly_the_stall_bound_still_keeps_its_fling() {
    // The last tick was at t=64, so t=564 is a gap of exactly 500ms.
    let mut on_the_bound = standard_flick();
    let before = on_the_bound.events.len();
    on_the_bound.tick(564);
    assert!(
        on_the_bound.gesture.has_momentum(),
        "a gap of exactly MOMENTUM_MAX_STALL is not longer than it"
    );
    assert!(
        on_the_bound.events[before..].iter().any(|e| matches!(
            e,
            PlatformEvent::MouseWheel { delta_y, .. } if delta_y.abs() > 1.0
        )),
        "and it owes the frame it stalled through"
    );

    // One millisecond more is one millisecond too many.
    let mut past_it = standard_flick();
    let before = past_it.events.len();
    past_it.tick(565);
    assert!(
        !past_it.gesture.has_momentum(),
        "a gap of MOMENTUM_MAX_STALL + 1ms ends the fling"
    );
    assert_eq!(
        past_it.events.len(),
        before,
        "and emits nothing: {:?}",
        summarize(&past_it.events[before..])
    );
}

/// A cancelled gesture leaves nothing of the fling behind, the momentum
/// clock included.
///
/// `TouchAction::Down` clears the velocities and `last_momentum` together;
/// `Cancel` used to clear the velocities and leave the clock at a stale
/// `Some(t)`. That is unreachable as a defect — `tick_momentum`'s
/// stop-threshold arm clears it before anything can read it — so there is
/// no behaviour to assert and this reads the field directly. Raised by the
/// review of #649 as a symmetry nit; pinned rather than only fixed, because
/// a symmetry nobody checks is one that comes back.
///
/// **`process` is called directly here, and that is the whole test.**
/// Written first through [`Finger::act`], it passed against the unfixed
/// code: `act` is an event *and* the turn of the loop that follows it, and
/// that turn's `tick_momentum` clears the clock by the other route. The
/// same unreachability that makes this a nit makes the obvious fixture
/// hollow — correct and broken agree one line later — so the observation
/// has to be taken between the cancel and the next tick.
#[test]
fn a_cancel_clears_the_momentum_clock_as_well_as_the_velocity() {
    let mut f = standard_flick();
    assert!(
        f.gesture.last_momentum.is_some(),
        "the flick must leave a live fling for the cancel to clear"
    );

    let now = f.t0 + Duration::from_millis(80);
    f.gesture
        .process(TouchAction::Cancel, 100.0, 700.0, now, &mut f.events);
    assert!(!f.gesture.has_momentum(), "a cancel ends the fling");
    assert_eq!(
        f.gesture.last_momentum, None,
        "and takes the clock with it, as `Down` does"
    );
}

/// The first tick of a fling is charged the time since the lift, not a flat
/// 60Hz step: issue #558.
///
/// The lift instant is known — it is the `now` [`TouchGesture::process`] is
/// handed on the `Up` — and until #558 it was simply not kept, so the first
/// frame of every fling moved the list by a whole reference tick's worth of
/// travel whatever the refresh rate. On a 120Hz panel that is twice what
/// the elapsed time earns and on 240Hz four times: a kick at the moment the
/// finger leaves the glass, on exactly the high-refresh hardware the rest
/// of this file was corrected for.
///
/// Driven directly rather than through [`Finger`], because `Finger::act`
/// turns the loop on the lift's own instant and the whole question here is
/// what a *later* first tick is worth. Measured on `158a05e`, every row
/// below emitted 83.33px — including a first tick landing 0ms after the
/// lift.
#[test]
fn the_first_tick_of_a_fling_is_charged_the_time_since_the_lift() {
    // 5000px/s of finger is 83.33px per 60Hz tick.
    for (gap, want, what) in [
        (Duration::from_millis(4), 20.0, "4ms after the lift"),
        (MOMENTUM_TICK / 2, 41.667, "one 120Hz frame"),
        (MOMENTUM_TICK, 83.333, "one 60Hz frame"),
    ] {
        let t0 = Instant::now();
        let mut g = TouchGesture::new();
        let mut ev = Vec::new();
        g.process(TouchAction::Down, 100.0, 900.0, t0, &mut ev);
        for i in 1..=5u64 {
            g.process(
                TouchAction::Move,
                100.0,
                900.0 - 40.0 * i as f32,
                t0 + Duration::from_millis(i * 8),
                &mut ev,
            );
        }
        let lift = t0 + Duration::from_millis(48);
        g.process(TouchAction::Up, 100.0, 700.0, lift, &mut ev);

        ev.clear();
        g.tick_momentum(lift + gap, &mut ev);
        let PlatformEvent::MouseWheel { delta_y, .. } = ev[0] else {
            panic!("the lift owes a fling");
        };
        assert!(
            (delta_y.abs() - want).abs() < 0.5,
            "a first tick {what} moved the list {:.2}px where the elapsed \
             time earns {want:.2}px",
            delta_y.abs()
        );
    }
}
