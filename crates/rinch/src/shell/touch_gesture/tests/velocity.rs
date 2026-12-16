//! The launch speed: its unit, the event clock it is measured on, and the
//! samples it is measured across.

use super::*;

// ── The launch speed, and the unit it is written in ──────────────────────
//
// What used to be here was a simulation of per-frame *smoothness*: a finger
// at a constant speed, sampled at one rate and consumed at another, with the
// per-frame content movement read out of the wheel events and asserted to be
// even. It went with the resampler, and it went for the reason the resampler
// did — the premise underneath it turned out not to describe this handset.
// It assumed a digitiser slower than the loop; the moto g stylus 5G reports
// at about 238Hz, twice the panel, normalised by Android to the panel's rate
// before the app is handed anything. Measured on the device, the share of
// presented frames on which the list did not move was 0.0% at every touch
// rate, before any fix at all. A test whose premise is false does not become
// true by passing. See [`EventClock`].
//
// What did survive the device is below: a flick is a speed, and a speed must
// not depend on how often the digitiser was asked.

/// A deterministic jitter source, so "a realistic touch stream" is the same
/// stream on every run and a regression is a regression rather than a
/// coincidence.
struct Jitter(u64);

impl Jitter {
    /// Signed, in [-1, 1].
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64) / ((1u64 << 30) as f64) - 1.0
    }
}

/// One flick and the coast that follows it, simulated the way the shell
/// actually runs: a finger moving at a constant speed, sampled by the
/// digitiser at `touch_hz`, drained by a loop turning at `frame_hz`, lifted,
/// and then left to settle. Returns how far the list travelled *after* the
/// lift, which is the whole of what the launch speed decides.
///
/// `jitter` is the fraction of a sample interval each sample may arrive
/// early or late by. The finger's position is a function of the *real*
/// instant it was sampled at, so a jittered sample is a true reading taken
/// at an odd moment rather than a corrupted one — which is exactly the case
/// a time-based velocity is supposed to be immune to, and exactly the case
/// a per-event one is not.
fn flick_distance(touch_hz: f64, frame_hz: f64, speed_px_s: f64, jitter: f64) -> f64 {
    const DRAG_SECONDS: f64 = 0.25;
    let t0 = Instant::now();
    let at = |secs: f64| t0 + Duration::from_nanos((secs * 1e9) as u64);

    let mut rng = Jitter(0x5eed_1234);
    let mut samples: Vec<(f64, f32)> = (0..(DRAG_SECONDS * touch_hz) as usize)
        .map(|k| {
            // A deliberate fraction of a sample interval, so the digitiser
            // and the loop are never accidentally in phase.
            let nominal = (0.37 + k as f64) / touch_hz;
            let t = (nominal + rng.next() * jitter / touch_hz).max(0.0);
            (t, (1000.0 - speed_px_s * t) as f32)
        })
        .collect();
    samples.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());

    let mut gesture = TouchGesture::new();
    let mut events = Vec::new();
    gesture.process(TouchAction::Down, 300.0, 1000.0, at(0.0), &mut events);

    // The drag. One turn of the loop per frame: drain everything that has
    // arrived, then run the clocks. Exactly `collect_input_events`.
    let mut next = 0usize;
    let mut frame = 0usize;
    while frame as f64 / frame_hz <= DRAG_SECONDS {
        let now = frame as f64 / frame_hz;
        while next < samples.len() && samples[next].0 <= now {
            // Stamped with the instant the digitiser sampled the finger,
            // which is what [`EventClock`] recovers from the `MotionEvent`
            // on a device, and not with the instant the loop woke up.
            gesture.process(
                TouchAction::Move,
                300.0,
                samples[next].1,
                at(samples[next].0),
                &mut events,
            );
            next += 1;
        }
        gesture.tick_long_press(at(now), &mut events);
        gesture.tick_momentum(at(now), &mut events);
        frame += 1;
    }

    let lift = frame as f64 / frame_hz;
    let last_y = samples.last().expect("a flick has samples").1;
    gesture.process(TouchAction::Up, 300.0, last_y, at(lift), &mut events);

    // Only the coast is measured. The drag's own travel is the same distance
    // at every rate by construction — a wheel delta is the gap between two
    // absolute positions — and it is pinned in
    // `a_press_that_becomes_a_scroll_cancels_once_on_the_frame_it_crosses`.
    events.clear();
    let mut t = lift;
    loop {
        t += 1.0 / frame_hz;
        gesture.tick_momentum(at(t), &mut events);
        if !gesture.has_momentum() {
            break;
        }
        assert!(t - lift < 20.0, "a fling that never settles is a hung list");
    }
    events
        .iter()
        .filter_map(|e| match e {
            PlatformEvent::MouseWheel { delta_y, .. } => Some(delta_y.abs()),
            _ => None,
        })
        .sum()
}

/// **The correction the handset confirmed, in the shape cards K15 and K20
/// ask for: a thing found on hardware becomes a test that fails without
/// one.**
///
/// The launch speed used to be an exponential average of per-*move-event*
/// distances — `(x - last_x) * 0.8 + velocity * 0.2` — handed to the fling
/// as though it were pixels per 60Hz tick. That is only true on a digitiser
/// reporting at exactly 60Hz. Ask a faster one and every sample covers less
/// ground, the average lands lower, and the same flick of the same list
/// travels a shorter way for no reason a person could name.
///
/// On the moto g stylus 5G, the same scripted flick injected at two report
/// rates coasted 283px at 120Hz and 233px at 240Hz — 21% apart. Measured as
/// a distance over a duration it coasts 596px and 594px, 0.3% apart. This is
/// the laptop-side version of that: the same finger, at the same speed,
/// reported at three rates, must throw the list the same distance.
#[test]
fn a_fling_leaves_at_the_same_speed_whatever_the_touch_report_rate() {
    const SPEED: f64 = 2000.0;
    for jitter in [0.0, 0.25] {
        let d60 = flick_distance(60.0, 120.0, SPEED, jitter);
        let d120 = flick_distance(120.0, 120.0, SPEED, jitter);
        let d240 = flick_distance(240.0, 120.0, SPEED, jitter);

        assert!(
            d120 > 100.0,
            "a flick that coasts {d120:.0}px is not testing a fling"
        );
        let spread = (d60 - d120).abs().max((d240 - d120).abs()) / d120;
        assert!(
            spread < 0.05,
            "jitter {jitter}: the same {SPEED}px/s flick coasted {d60:.0}px \
             at a 60Hz digitiser, {d120:.0}px at 120Hz and {d240:.0}px at \
             240Hz. A flick is a speed; the digitiser's polling interval is \
             not part of it."
        );
    }
}

// ── The event clock ──────────────────────────────────────────────────────

/// The property the launch speed actually rests on: whatever base the
/// device counts in, two events 5ms apart in that base come out 5ms apart on
/// the loop's clock. A speed is a distance divided by one of those gaps, so
/// the gap is the part that has to be right.
///
/// The absolute answer is deliberately not asserted, because [`EventClock`]
/// deliberately does not know it. It anchors on one observation and measures
/// everything else against that, which is what makes it correct without a
/// claim about `CLOCK_MONOTONIC` that this file has no way to check.
#[test]
fn the_event_clock_preserves_the_spacing_between_samples() {
    let mut clock = EventClock::new();
    let t0 = Instant::now();
    // A base with no relationship to anything: the device is 40 seconds into
    // whatever it is counting.
    let base = 40_000_000_000i64;

    // One earlier turn of the loop, which is where the anchor comes from.
    assert_eq!(clock.instant_for(t0, base), t0);

    // A later turn carrying a batch of three samples 5ms apart, read 1ms
    // after the newest of them — the ordinary shape of a digitiser
    // reporting faster than the panel refreshes.
    let now = t0 + Duration::from_millis(21);
    let a = clock.instant_for(now, base + 10_000_000);
    let b = clock.instant_for(now, base + 15_000_000);
    let c = clock.instant_for(now, base + 20_000_000);

    assert_eq!(b.duration_since(a), Duration::from_millis(5));
    assert_eq!(c.duration_since(b), Duration::from_millis(5));
    assert_eq!(
        now.duration_since(c),
        Duration::from_millis(1),
        "and the newest of the batch keeps the latency it was read with"
    );
}

/// Input latency is never negative, so the event that maps closest to the
/// instant it was read is the best evidence about the offset between the two
/// clocks — and re-anchoring on it is how [`EventClock`] converges on the
/// truth instead of inheriting whatever the first event happened to cost.
///
/// Without this the first event's latency is added to every sample for the
/// rest of the gesture. That is harmless to a *difference* between two
/// samples, which is all the velocity needs — but it is not harmless to the
/// staleness check at the lift, which compares the newest sample against the
/// instant the loop is running at, and a constant offset there is a flick
/// wrongly judged to have gone cold.
#[test]
fn the_event_clock_re_anchors_on_the_event_with_the_least_latency() {
    let mut clock = EventClock::new();
    let t0 = Instant::now();
    let base = 40_000_000_000i64;

    // The first event the loop sees is 20ms late — a slow first frame, a
    // scheduler hiccup. The anchor believes it was generated exactly now.
    let first = clock.instant_for(t0, base);
    assert_eq!(first, t0);

    // 20ms later the loop reads an event generated 20ms after the first,
    // i.e. one that arrived instantly. Under the original anchor it would
    // map to `t0 + 20ms`, which is exactly now — so this event proves it has
    // the smaller latency and becomes the anchor.
    let now = t0 + Duration::from_millis(20);
    let second = clock.instant_for(now, base + 20_000_000);
    assert_eq!(second, now);

    // And from here the offset is the better one: an event 5ms before this
    // one dates 5ms back, not 25ms back.
    let third = clock.instant_for(now, base + 15_000_000);
    assert_eq!(now.duration_since(third), Duration::from_millis(5));
}

/// An anchor that has stopped describing the offset between the two clocks
/// must be abandoned, and the fallback is exactly the behaviour this type
/// replaced: the instant the loop read the event.
///
/// This is what makes a *stale* anchor self-healing — the app backgrounded
/// mid-gesture, or the device's clock jumped — rather than poisoning the
/// rest of the session.
///
/// **It was called `..._refuses_a_timestamp_from_another_base`, and it never
/// tested one.** What it drives is a backwards jump of a second within the
/// *same* base, which is a different thing and the thing the code actually
/// handles. A wrong *unit* cannot be detected here at all: [`EventClock`]
/// compares only differences, so the epoch is invisible to it, and a
/// coarser unit shrinks those differences rather than enlarging them. That
/// case is real, it is not caught by any threshold, and it is pinned in
/// `a_clock_running_in_the_wrong_unit_cannot_teleport_the_list` against the
/// clamp that does bound it.
#[test]
fn the_event_clock_re_anchors_after_a_backwards_jump() {
    let mut clock = EventClock::new();
    let t0 = Instant::now();
    let base = 40_000_000_000i64;
    assert_eq!(clock.instant_for(t0, base), t0);

    let now = t0 + Duration::from_millis(8);
    // A whole second earlier — far outside MAX_EVENT_AGE, and far outside
    // any latency a touch event has ever had.
    assert_eq!(clock.instant_for(now, base - 1_000_000_000), now);
    // Having re-anchored, the clock is usable again immediately rather than
    // poisoned for the rest of the gesture.
    let next = clock.instant_for(now, base - 1_000_000_000 + 4_000_000);
    assert_eq!(next, now);
    let back = clock.instant_for(
        now + Duration::from_millis(8),
        base - 1_000_000_000 + 8_000_000,
    );
    assert_eq!(back.duration_since(now), Duration::from_millis(4));
}

// ── What the launch speed is measured across ─────────────────────────────
//
// The three tests above drive a finger at a *constant* speed, and that is a
// fixed point: a first-to-last chord over a constant-velocity finger returns
// the exact true speed for **any** choice of samples, however many and
// however timed. It is what makes them good tests of the *unit* — they are
// immune to the report rate and to jitter by construction, which is the
// property under test — and it is also why they say nothing at all about
// which samples the chord is taken across. Shrinking `VELOCITY_WINDOW` to
// 20ms, cutting `SAMPLE_WINDOW` to 2, or dropping the horizon trim
// altogether each leaves every one of them passing with the identical
// number to four significant figures.
//
// So the two below move off that fixed point. Both take their expected
// value from the finger rather than from the estimator: the speed asserted
// is one the test *scripted*, not one the implementation reported.

/// The launch speed is read across the window, so one bad sample cannot own
/// it.
///
/// [`SAMPLE_WINDOW`]'s doc argues that the window "does have to be more than
/// two", because a speed read off the newest pair alone spans a single
/// reporting interval and "that little travel is mostly the digitiser's own
/// quantisation rather than the flick". That was an argument with nothing
/// behind it — `SAMPLE_WINDOW = 2` passed the whole suite.
///
/// Here it is as a measurement. A finger travelling at a known 2000px/s,
/// reported at 120Hz, whose **last sample only** is displaced 6px by the
/// digitiser. The true speed is 2000px/s because the test drove it there;
/// how close the estimate lands is then a fact about the window:
///
/// ```text
///   across 8 samples (58ms)     2103px/s     5% high   <- as shipped
///   across a 20ms window        2360px/s    18% high
///   across the newest pair      2720px/s    36% high
/// ```
#[test]
fn one_noisy_sample_cannot_own_the_launch_speed() {
    const TRUE_SPEED: f32 = 2000.0;
    const REPORT: f64 = 1.0 / 120.0;
    let t0 = Instant::now();
    let at = |secs: f64| t0 + Duration::from_nanos((secs * 1e9) as u64);

    let mut g = TouchGesture::new();
    let mut ev = Vec::new();
    g.process(TouchAction::Down, 300.0, 1000.0, at(0.0), &mut ev);
    for k in 1..=8 {
        let t = k as f64 * REPORT;
        let mut y = 1000.0 - TRUE_SPEED * t as f32;
        if k == 8 {
            // The digitiser's own quantisation on the final report — the
            // one sample a two-sample estimate has no way to outvote.
            y -= 6.0;
        }
        g.process(TouchAction::Move, 300.0, y, at(t), &mut ev);
    }
    let lift = 8.0 * REPORT;
    g.process(
        TouchAction::Up,
        300.0,
        1000.0 - TRUE_SPEED * lift as f32 - 6.0,
        at(lift),
        &mut ev,
    );

    // One whole MOMENTUM_TICK after the lift, so this tick is charged
    // exactly one step and its wheel delta *is* the launch speed in pixels
    // per MOMENTUM_TICK. It used to be enough to tick at any instant at
    // all — the first tick of a fling was charged a flat step whenever it
    // landed, which is the defect issue #558 fixed; at this test's 120Hz
    // report rate `lift + REPORT` is half a tick and now earns half as
    // much, which is correct and would read here as a launch speed half
    // the truth.
    ev.clear();
    g.tick_momentum(at(lift) + MOMENTUM_TICK, &mut ev);
    let PlatformEvent::MouseWheel { delta_y, .. } = ev[0] else {
        panic!("the lift owes a fling");
    };
    let launched = delta_y.abs() as f32 / MOMENTUM_TICK.as_secs_f32();
    let error = (launched - TRUE_SPEED).abs() / TRUE_SPEED;
    assert!(
        error < 0.10,
        "a finger scripted at {TRUE_SPEED}px/s with one 6px blip on its last \
         report launched at {launched:.0}px/s ({:.0}% out). Read across the \
         newest pair alone that blip is a third of the answer; the window is \
         what outvotes it.",
        error * 100.0
    );
}

/// A burst of speed older than [`VELOCITY_WINDOW`] is not part of the flick.
///
/// The horizon exists to bound how far back the chord reaches, and nothing
/// exercised it: at the 120Hz the handset reports at, eight samples span
/// 58ms and the 100ms horizon never trims anything, so `find(…)` and "the
/// oldest stored sample" are the same sample. It only bites at a report rate
/// slow enough for the ring to outrun the horizon.
///
/// So: a 60Hz digitiser, where eight samples span 117ms. The finger jerks
/// 100px in one interval and then travels at a steady 500px/s for the whole
/// 100ms before it lifts. The jerk is outside the horizon, so the flick is a
/// 500px/s flick. Reaching past the horizon instead reads 1286px/s and
/// throws the list two and a half times as far.
#[test]
fn a_burst_older_than_the_horizon_is_not_part_of_the_flick() {
    const SETTLED_SPEED: f32 = 500.0;
    const REPORT: f64 = 1.0 / 60.0;
    let t0 = Instant::now();
    let at = |secs: f64| t0 + Duration::from_nanos((secs * 1e9) as u64);

    let mut g = TouchGesture::new();
    let mut ev = Vec::new();
    g.process(TouchAction::Down, 300.0, 1000.0, at(0.0), &mut ev);

    // k=1 crosses the slop and starts the drag; k=1 -> k=2 is the burst;
    // everything after it is the steady speed the flick is actually made of.
    let mut y = 990.0f32;
    g.process(TouchAction::Move, 300.0, y, at(REPORT), &mut ev);
    y -= 100.0;
    g.process(TouchAction::Move, 300.0, y, at(2.0 * REPORT), &mut ev);
    for k in 3..=8 {
        y -= SETTLED_SPEED * REPORT as f32;
        g.process(TouchAction::Move, 300.0, y, at(k as f64 * REPORT), &mut ev);
    }

    let lift = 8.0 * REPORT;
    g.process(TouchAction::Up, 300.0, y, at(lift), &mut ev);
    ev.clear();
    g.tick_momentum(at(lift + REPORT), &mut ev);
    let PlatformEvent::MouseWheel { delta_y, .. } = ev[0] else {
        panic!("the lift owes a fling");
    };
    let launched = delta_y.abs() as f32 / MOMENTUM_TICK.as_secs_f32();
    let error = (launched - SETTLED_SPEED).abs() / SETTLED_SPEED;
    assert!(
        error < 0.20,
        "the finger's speed for the whole {:?} before the lift was \
         {SETTLED_SPEED}px/s, and the 100px jerk before that is older than \
         the horizon — but it launched at {launched:.0}px/s.",
        VELOCITY_WINDOW
    );
}

/// A clock counting in the wrong unit costs a fast fling, not the whole list.
///
/// The failure mode [`MAX_EVENT_AGE`] used to claim it caught. It does not
/// catch it and no threshold could: [`EventClock`] compares only
/// *differences*, so the epoch cannot reach it, and a coarser unit —
/// milliseconds read as nanoseconds — makes those differences 10⁶ times
/// smaller rather than larger. Every sample then lands within nanoseconds of
/// its neighbour, the span the launch speed divides by collapses, and the
/// quotient goes up by the same factor.
///
/// Measured before [`MAX_FLING_VELOCITY`] was added, this exact gesture —
/// 160px of finger over 64ms, which is a perfectly ordinary flick — asked
/// for a single wheel event of **41,666,668px** and 823 million pixels of
/// coast. The clamp is what turns "the list teleports to its end" into "the
/// list flings fast", which is the same trade [`MOMENTUM_MAX_STEPS`] makes
/// for a stalled frame.
///
/// It is a guard against being wrong about a platform contract, not against
/// anything observed: `MotionEvent::event_time()` is documented as
/// `java.lang.System.nanoTime()` nanoseconds. Hence the deliberately loose
/// bound — the assertion is "bounded at all", not a number to tune.
#[test]
fn a_clock_running_in_the_wrong_unit_cannot_teleport_the_list() {
    let mut clock = EventClock::new();
    let t0 = Instant::now();
    // The device counts in milliseconds since boot; we read it as nanoseconds.
    let ms_base = 40_000_000i64;
    let mut g = TouchGesture::new();
    let mut ev = Vec::new();
    for k in 0..=8u64 {
        let real_ms = k * 8;
        let sampled_at = clock.instant_for(
            t0 + Duration::from_millis(real_ms),
            ms_base + real_ms as i64,
        );
        let action = if k == 0 {
            TouchAction::Down
        } else {
            TouchAction::Move
        };
        g.process(action, 300.0, 1000.0 - 20.0 * k as f32, sampled_at, &mut ev);
    }
    let lift_at = clock.instant_for(t0 + Duration::from_millis(64), ms_base + 64);
    g.process(TouchAction::Up, 300.0, 840.0, lift_at, &mut ev);

    let ceiling =
        (MAX_FLING_VELOCITY * MOMENTUM_TICK.as_secs_f32()) as f64 * f64::from(MOMENTUM_MAX_STEPS);
    ev.clear();
    let mut coast = 0.0f64;
    let mut t = 64u64;
    for _ in 0..5_000 {
        t += 8;
        g.tick_momentum(t0 + Duration::from_millis(t), &mut ev);
        for e in ev.drain(..) {
            if let PlatformEvent::MouseWheel { delta_y, .. } = e {
                assert!(
                    delta_y.abs() <= ceiling + 1.0,
                    "one frame moved the list {:.0}px, past the {ceiling:.0}px \
                     that {MAX_FLING_VELOCITY}px/s of fling is worth. Before \
                     the clamp this gesture asked for 41,666,668px.",
                    delta_y.abs()
                );
                coast += delta_y.abs();
            }
        }
        if !g.has_momentum() {
            break;
        }
    }
    assert!(
        coast < 4_000.0,
        "the whole coast was {coast:.0}px — bounded per frame but not overall"
    );
}
