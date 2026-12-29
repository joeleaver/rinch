use super::*;

/// 60Hz, spelled the way the runtime spells it.
const FRAME: Duration = Duration::from_nanos(16_666_666);

/// The card this function was written for: a frame that reached the glass
/// means something is moving, and the next one is due at the next display
/// deadline — not 16ms after this one finished.
#[test]
fn a_presented_frame_waits_only_for_the_rest_of_the_frame() {
    let left = poll_timeout(true, true, false, Duration::from_millis(4), FRAME, None)
        .expect("an animating loop does not sleep until an event");
    assert!(
        left < Duration::from_millis(13) && left > Duration::from_millis(12),
        "a 4ms frame on a 16.7ms display has ~12.7ms left, got {left:?}"
    );
}

/// The overrun case, which is the common one on the software path: the
/// paint already took longer than a frame, so there is nothing left to
/// wait for and the loop must not invent any.
#[test]
fn a_frame_that_overran_its_deadline_does_not_sleep_at_all() {
    assert_eq!(
        poll_timeout(true, true, false, Duration::from_millis(40), FRAME, None),
        Some(Duration::ZERO),
        "a frame that is already late must not be made later by its own \
         pacing"
    );
}

/// The battery half, and the one that would be a worse bug than the one
/// K37 fixed: nothing painted, nothing pending, so the loop sleeps on the
/// looper rather than spinning through iterations that do nothing.
#[test]
fn a_still_screen_waits_for_an_event_rather_than_a_deadline() {
    assert_eq!(
        poll_timeout(true, false, false, Duration::from_micros(80), FRAME, None),
        None,
        "an idle loop must have no timeout at all — a short one is a \
         wake-up counter, and every wake-up on a still screen is battery \
         spent asking a question whose answer is no"
    );
}

/// A redraw asked for after the loop had already read `REDRAW_PENDING` is
/// not a reason to sleep until the user touches something.
#[test]
fn a_wake_that_landed_after_the_swap_still_gets_its_frame() {
    assert_eq!(
        poll_timeout(true, false, true, FRAME, FRAME, None),
        Some(Duration::ZERO),
        "the work is already queued; the next iteration is due now"
    );
}

/// The hole the untimed sleep opened, and the only one that could not be
/// closed with a waker.
///
/// A `poll_signal` bridge is sampled by `drain_polls`, which runs once per
/// iteration of the loop — so an idle loop stops sampling it, and there is
/// nobody to ring the waker because the new value is sitting in an atomic
/// on some other thread that has never heard of this one. The loop
/// therefore has to keep its own alarm clock for it.
#[test]
fn a_still_screen_still_wakes_for_a_timed_poll() {
    assert_eq!(
        poll_timeout(
            true,
            false,
            false,
            Duration::ZERO,
            FRAME,
            Some(Duration::from_millis(20)),
        ),
        Some(Duration::from_millis(20)),
        "an app that asked for a 50Hz bridge over an audio thread has to get \
         one whether or not the screen is moving"
    );
}

/// ...and it must be able to *shorten* one, which is not the same
/// assertion and is not implied by the one above.
///
/// **The `(Some, Some)` arm was sampled only where `paced` was already the
/// smaller of the two**, so `a.min(b)` and plain `a` agreed and the
/// mutation that drops `polls_due` entirely from the animating case
/// survived a green suite. Sample it from the other side: the direction a
/// comparison chooses is invisible from whichever side happens to win.
#[test]
fn a_poll_due_sooner_than_the_frame_wins() {
    assert_eq!(
        poll_timeout(
            true,
            true,
            false,
            Duration::ZERO,
            FRAME,
            Some(Duration::from_millis(2)),
        ),
        Some(Duration::from_millis(2)),
        "an animating screen still owes a 2ms bridge its sample; the \
         sooner of the two deadlines wins in *both* directions"
    );
}

/// Both reasons to pace at once is a state the loop reaches constantly —
/// a frame presented while a cross-thread callback landed during the paint
/// — and nothing sampled it, so `||` and `^` agreed everywhere the fixture
/// looked. An exclusive-or here would send the busiest possible iteration
/// to sleep until an unrelated event.
#[test]
fn a_presented_frame_with_a_wake_already_pending_still_paces() {
    assert_eq!(
        poll_timeout(true, true, true, Duration::ZERO, FRAME, None),
        Some(FRAME),
        "presenting and having work queued are two reasons to come back, \
         not two halves of one"
    );
}

/// **No surface, no work, no reason to wake** — and the flag that says
/// otherwise cannot clear itself.
///
/// `run_loop`'s `surface.is_none()` bail `continue`s above every drain and
/// above the frame clock, so `REDRAW_PENDING`'s only clear — the
/// `swap(false)` below it — is unreachable while the surface is gone. A
/// redraw requested in that window latches for as long as the app is
/// backgrounded, and `WindowFocus(false)` requests one from the block
/// immediately above the bail, on the very iteration the surface is
/// dropped (`LostFocus` and `TerminateWindow` arrive together).
///
/// Paced on that latch, with `spent` near zero because the iteration does
/// nothing, every one of those iterations would ask for a whole frame
/// interval — a background spin at the panel's rate. This is the
/// "armed by one event, cleared only by a second that may never arrive"
/// shape, and the second clearing condition is simply that a loop which
/// can do no work does not schedule itself to try.
#[test]
fn a_loop_with_no_surface_sleeps_however_much_work_is_queued() {
    assert_eq!(
        poll_timeout(false, false, true, Duration::ZERO, FRAME, None),
        None,
        "a redraw queued while the surface is gone cannot be served and \
         cannot be cleared; pacing on it is a spin that lasts as long as \
         the app is in the background"
    );
    assert_eq!(
        poll_timeout(false, true, false, Duration::ZERO, FRAME, None),
        None,
        "and a frame that reached the glass before the surface went away \
         is not a reason to come back to a loop that has none"
    );
}

/// The same hole, through the argument added for `poll_signal`, where it
/// is worse: `drain_polls` is below the bail too, so a timed poll never
/// advances its `last_fired` and `next_poll_due` saturates to zero. A
/// zero-length timeout is a non-blocking poll, so this one does not spin
/// at the refresh rate — it spins as fast as the CPU allows.
#[test]
fn a_loop_with_no_surface_sleeps_through_an_overdue_poll() {
    assert_eq!(
        poll_timeout(
            false,
            false,
            false,
            Duration::ZERO,
            FRAME,
            Some(Duration::ZERO)
        ),
        None,
        "the sample cannot be taken without a surface, so waking to take \
         it is a busy-wait with nothing at the end of it"
    );
}

/// ...and the poll must never *lengthen* a sleep. A one-second poll on a
/// screen that is mid-animation is not a reason to wait a second.
#[test]
fn a_slow_poll_does_not_delay_an_animating_frame() {
    assert_eq!(
        poll_timeout(
            true,
            true,
            false,
            Duration::ZERO,
            FRAME,
            Some(Duration::from_secs(1)),
        ),
        Some(FRAME),
        "the sooner of the two deadlines wins, always"
    );
}

// ── The owed frame (issue #563) ──────────────────────────────────────

/// The loop's pacing state between two iterations: what iteration *N*
/// leaves behind for iteration *N+1* to block on.
#[derive(Default)]
struct LoopState {
    /// `android_runtime`'s local of the same name.
    presented: bool,
    /// Its `REDRAW_PENDING`.
    redraw_pending: bool,
    /// The surface's GPU device is lost.
    device_lost: bool,
}

/// One iteration of that state machine, in the order
/// `android_runtime::run_loop` performs it, returning the timeout the loop
/// then blocks for.
///
/// **Why the fixtures below need a state machine at all**, rather than one
/// more `poll_timeout` assertion: the loop swaps `REDRAW_PENDING` to false
/// *before* it paints, the present sets `presented`, and the timeout is
/// computed at the top of the *next* iteration out of what this one left
/// behind. A frame that was owed and not delivered is a fact about the
/// hand-off between two iterations, so a single call cannot see it — which
/// is how #563 survived a suite that pins `poll_timeout` twelve ways.
///
/// `mounted` is true throughout: the `surface.is_none()` bail `continue`s
/// above this block, and the only assignment to `mounted` sits beside the
/// one that creates the surface, so every iteration that reaches the
/// present has both.
fn iterate(
    state: &mut LoopState,
    // The frame is owed for a reason that is not `REDRAW_PENDING`: a
    // running CSS transition, scroll momentum, a pending layout.
    owed: bool,
    // Whether the present this iteration attempts reaches the glass.
    present_succeeds: bool,
    // How long this iteration's work took.
    spent: Duration,
) -> Option<Duration> {
    let redraw = std::mem::replace(&mut state.redraw_pending, false);
    let needs_paint = redraw || owed;
    // `presented = false` at the top of the iteration; the present block
    // below it runs only when the frame is wanted.
    state.presented = needs_paint && present_succeeds;
    // What `frame_start.elapsed()` will read at the top of the next
    // iteration.
    let mut clock = spent;
    if retry_owed_frame(needs_paint, state.presented, !state.device_lost) {
        state.redraw_pending = true;
        // `frame_start = Instant::now()` beside the store. The two are one
        // action in the loop and are one action here; see `BACK_EDGE`.
        clock = BACK_EDGE;
    }
    poll_timeout(
        true,
        state.presented,
        state.redraw_pending,
        clock,
        FRAME,
        None,
    )
}

/// What `frame_start.elapsed()` reads on the retry, once the arm has
/// restarted the clock: the loop's back edge and nothing else, because the
/// arm is the last statement in the body and the `poll_timeout` call is the
/// first in the next iteration.
///
/// Deliberately **not** `Duration::ZERO`. Zero is where "the clock was
/// restarted" and "`spent` was hard-coded away" give the same answer, and
/// a fixture sitting there could not tell a reset from a constant.
const BACK_EDGE: Duration = Duration::from_micros(80);

/// **Issue #563.** A CSS transition is running, the present fails, and at
/// HEAD there is nothing left that could ask for the frame again: the
/// transition marks its node dirty rather than queueing a redraw action,
/// `REDRAW_PENDING` was swapped out before the paint, and `presented` is
/// false — so the loop sleeps on the looper and the animation freezes
/// where the failure left it, until a touch or a waker happens by.
#[test]
fn a_present_that_failed_mid_transition_asks_for_the_frame_again() {
    let spent = Duration::from_millis(4);
    let mut state = LoopState::default();

    assert_eq!(
        iterate(&mut state, true, false, spent),
        Some(FRAME - BACK_EDGE),
        "a frame that was owed and did not reach the glass is still owed; \
         the loop has to come back for it within the display's frame — and \
         a whole one, measured from the arm rather than from the 4ms that \
         the failed paint had already spent"
    );

    // The control, and exactly what HEAD computes for this state: with
    // nothing arming the flag, the same iteration answers "sleep until
    // something happens" — which is the freeze.
    assert_eq!(
        poll_timeout(true, false, false, spent, FRAME, None),
        None,
        "the state #563 describes, with the repair taken out"
    );
}

/// One frame, and the arming clears itself on the first success.
///
/// The three iterations are the whole life of the repair: a failure arms
/// it, the retry delivers the frame that was owed *even though the
/// transition has ended in the meantime*, and the iteration after that
/// sleeps on the looper exactly as an idle loop did before #563. A retry
/// that did not clear would be card K37's battery regression wearing this
/// fix's clothes.
#[test]
fn the_retry_is_one_frame_and_clears_on_the_first_success() {
    let spent = Duration::from_millis(4);
    let mut state = LoopState::default();

    assert_eq!(
        iterate(&mut state, true, false, spent),
        Some(FRAME - BACK_EDGE),
        "the failure arms the retry, and restarts the clock it is paced by"
    );
    assert_eq!(
        iterate(&mut state, false, true, spent),
        Some(FRAME - spent),
        "the retry is the only thing asking for this frame now, and it is \
         delivered — paced on `presented` from the top of its own iteration, \
         so the 4ms it spent counts against the next deadline as usual"
    );
    assert_eq!(
        iterate(&mut state, false, true, spent),
        None,
        "and then nothing is owed: a still screen must go back to sleeping \
         on the looper, not wake at the refresh rate for ever"
    );
}

/// A present that keeps failing keeps retrying — and the retry stays
/// bounded by the display's interval, one frame each time.
///
/// This is the cost #563 accepts and the property that makes it
/// acceptable: it is **not** the busy-wait that `present_pixels` returns a
/// `bool` to prevent. Treating the attempt as a present would pace on a
/// `presented` that is never true and come straight back as fast as the
/// CPU allows; this sleeps a whole display frame between attempts.
///
/// **`spent` is 40ms on purpose.** This fixture shipped in PR #664 with
/// `spent = 1ms`, where `FRAME - spent` is comfortably non-zero however the
/// clock is handled — so the one value at which its own name could be false
/// was the one value it did not try, which is this repository's fixed-point
/// trap in its prose form. 40ms overruns the frame, which is where the
/// claim has to be earned.
#[test]
fn a_present_that_keeps_failing_retries_at_the_panel_rate_not_the_cpu_s() {
    let overran = Duration::from_millis(40);
    let mut state = LoopState::default();
    for round in 0..4 {
        assert_eq!(
            iterate(&mut state, true, false, overran),
            Some(FRAME - BACK_EDGE),
            "round {round}: a repeated failure still costs a whole display \
             frame of sleep, never a zero-length poll"
        );
    }
}

/// **The bound has to be real, not arithmetic** — the finding that sent
/// PR #664 back.
///
/// `poll_timeout` subtracts `spent` from the display's interval, and
/// `spent` is the whole iteration, paint included. An overrunning paint —
/// "the common one on the software path", per the fixture above this
/// module's #563 section, and 85.2ms against an 8.33ms panel in K37's own
/// software `sheet` row — saturates that to zero, so arming alone buys an
/// *immediate* retry that fails again at once: the busy-wait the repair was
/// supposed to avoid, arriving through the repair. Restarting the frame
/// clock beside the arm is what makes the whole frame real.
///
/// **What each assertion actually protects**, since the two are not
/// symmetric. The *first* goes red if `iterate`'s `clock = BACK_EDGE`
/// beside the arm is removed — that is the model's half of the reset, and
/// it is the half a host test can observe. The *second* records what the
/// same arm answers without it, and passes either way by construction,
/// because it asserts the broken answer directly rather than through the
/// model.
///
/// **The loop's own `frame_start = Instant::now()` is pinned by reading and
/// by nothing else.** `android_runtime` is
/// `cfg(all(feature = "android", target_os = "android"))`, so no host test
/// compiles it: delete that line and this module still answers 17 passed.
/// The comment beside it in the loop, and the one in `iterate` saying the
/// store and the reset are one action, are the whole of its protection.
#[test]
fn a_retry_after_an_overrunning_paint_still_sleeps_a_whole_frame() {
    let overran = Duration::from_millis(40);
    let mut state = LoopState::default();

    assert_eq!(
        iterate(&mut state, true, false, overran),
        Some(FRAME - BACK_EDGE),
        "a paint that overran the frame and then failed to present must \
         still wait a frame before trying again — the overrun is a reason \
         the retry will fail too, not a reason to hurry"
    );

    assert_eq!(
        poll_timeout(true, false, true, overran, FRAME, None),
        Some(Duration::ZERO),
        "and this is what the same arm answers without the clock reset: a \
         zero-length poll, i.e. retry as fast as the CPU allows"
    );
}

/// A frame that *reached the glass* and overran is not the same case, and
/// must keep K37's answer.
///
/// The asymmetry is the justification for the clock reset existing at all:
/// coming straight back after a success is catching up with a display that
/// is waiting, and coming straight back after a failure is failing faster.
/// A reset applied to both would delay every frame of an animation the
/// software painter is already losing.
#[test]
fn a_successful_frame_that_overran_still_comes_straight_back() {
    let overran = Duration::from_millis(40);
    let mut state = LoopState::default();
    assert_eq!(
        iterate(&mut state, true, true, overran),
        Some(Duration::ZERO),
        "the work was real and the display is waiting; this is the \
         pre-existing `a_frame_that_overran_its_deadline_does_not_sleep_at_\
         all` seen through the loop, and the retry must not change it"
    );
}

/// The log limiter: one `error` per fault, not one per attempt.
///
/// At ~120 retries a second a permanent window-format fault would
/// otherwise write ~120 `error` lines a second for as long as the app runs.
/// `reported` must answer without claiming the report, because a single
/// failed acquire emits a line before its own error.
#[test]
fn a_repeating_present_fault_is_reported_once_until_a_present_succeeds() {
    let mut log = PresentFaultLog::default();
    assert!(log.failed(), "the first failure is news");
    assert!(!log.failed(), "the second is not");
    assert!(!log.failed(), "nor the hundredth");
    assert!(log.reported(), "reading the flag must not clear it");
    assert!(!log.failed(), "and reading it must not re-arm it either");

    log.presented();
    assert!(!log.reported(), "a present that worked clears the fault");
    assert!(
        log.failed(),
        "a window that recovers and breaks again must shout the second \
         time — the limiter is per fault, not per process"
    );
}

/// A lost GPU device fails every frame until it is replaced, so the loop
/// sleeps instead of failing one per display frame, and the replacement's own
/// redraw request starts it again. (What wakes the loop to replace it under a
/// window on screen is `android_gpu_recovery`'s, not this policy's.)
#[test]
fn a_lost_device_puts_the_loop_to_sleep_until_it_is_replaced() {
    let spent = Duration::from_millis(4);
    let mut state = LoopState {
        redraw_pending: true,
        device_lost: true,
        ..LoopState::default()
    };
    assert_eq!(iterate(&mut state, true, false, spent), None);
    // Another device, and `REDRAW_PENDING` stored.
    state.device_lost = false;
    state.redraw_pending = true;
    assert_eq!(iterate(&mut state, false, true, spent), Some(FRAME - spent));
}

/// The truth table, because each wrong cell is a different bug.
#[test]
fn only_an_attempted_present_that_did_not_happen_arms_a_retry() {
    assert!(
        retry_owed_frame(true, false, true),
        "the owed frame — #563, the whole point"
    );
    assert!(
        !retry_owed_frame(true, true, true),
        "a frame that reached the glass is paid for; `presented` paces the \
         next one and arming here would never clear"
    );
    assert!(
        !retry_owed_frame(false, false, true),
        "a still screen attempted nothing and owes nothing — arming here \
         is card K37's battery regression, which is the worse bug"
    );
    assert!(
        !retry_owed_frame(false, true, true),
        "the loop cannot reach this (it assigns `presented` only inside \
         the block `attempted` gates), and arming on it would never clear"
    );
    assert!(
        !retry_owed_frame(true, false, false),
        "the GPU device is lost: every retry fails until it is replaced, \
         so arming would fail frames at the panel's rate"
    );
}
