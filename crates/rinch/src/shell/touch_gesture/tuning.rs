//! The recogniser's thresholds, timeouts and fling tuning, each with the
//! measurement or argument behind its number.

use super::*;

/// How far the finger may travel before the press stops being a press.
///
/// Coordinates reach the recogniser already divided by the display's scale
/// factor, so this is 8 *CSS* pixels — the same number Android itself uses for
/// `ViewConfiguration.getScaledTouchSlop()` (8dp).
pub(crate) const SCROLL_THRESHOLD: f32 = 8.0;

/// How much of its speed a fling keeps across one [`MOMENTUM_TICK`], and the
/// speed below which it has stopped. Both are in pixels per *reference tick*,
/// not per second and not per frame — see [`MOMENTUM_TICK`] for why that
/// distinction is the whole point of this trio of constants.
pub(super) const MOMENTUM_FRICTION: f32 = 0.95;
pub(super) const MOMENTUM_MIN_VELOCITY: f32 = 0.5;

/// The tick these numbers were tuned against: 60Hz.
///
/// **The failure that put this here.** Until card K39 there was no such
/// constant, because there did not need to be one:
/// [`TouchGesture::tick_momentum`] was
/// called once per turn of the event loop, the Android loop turned every 16ms
/// because its poll said so, and "per tick" and "per 60Hz frame" were the same
/// sentence. Card K37 then paced that loop to the panel instead of to a
/// hard-coded 16ms, the moto g stylus 5G it was measured on runs at 120Hz, and
/// every fling in every app on this framework silently started travelling the
/// same distance in half the time.
///
/// That is not a subtle effect and it does not show up in a frame-rate number,
/// which is why K37 shipped without noticing it and K39 was raised as "119fps
/// that does not feel like 120". Measured on that handset, three identical
/// flicks of the library list, counting frames and milliseconds from the last
/// touch to the last frame the fling produced:
///
/// ```text
///            coast frames   coast duration
///   120Hz      106/87/81     1206/717/679 ms
///    60Hz      104/85/86    2111/1429/1449 ms
/// ```
///
/// The frame counts are the same and the durations are exactly doubled, which
/// is the signature of a curve measured in ticks rather than in time: the
/// friction had been applied 85 times either way, and all that changed was how
/// long 85 of them took. A list that stops in 700ms instead of 1.4s reads as
/// grabby and abrupt next to the system's own scrollers, at any frame rate.
///
/// So the tick is now a duration and the decay is raised to the power of how
/// many of them have actually elapsed. 60Hz is the reference because that is
/// the rate `MOMENTUM_FRICTION = 0.95` was chosen at; picking any other number
/// here would re-tune the fling as a side effect of describing it.
pub(super) const MOMENTUM_TICK: Duration = Duration::from_nanos(16_666_667);

/// The most ticks one call is allowed to *move* the list by.
///
/// A frame that took 200ms — a stall, a sheet rasterising — would otherwise
/// resolve twelve ticks at once and jump the list a screenful in a single
/// frame. Four is a 15fps frame: past that the fling is already visibly broken
/// and the honest thing is to under-shoot rather than to teleport.
///
/// **Distance only, since issue #557.** It used to clamp the *decay* by the
/// same factor, and that is what made a fling immortal: the clock moved five
/// seconds and the curve was told about 67ms of it, so a stall of any length
/// cost the fling the same 18% of its speed and the remaining 82% was spent in
/// front of a user who had looked away. The decay is charged the true elapsed
/// time now. Under-shooting the distance while paying the whole of the time is
/// exactly the trade the paragraph above argues for; clamping both was the
/// trade nobody argued for. A gap too long to be a hitch at all is ended
/// rather than clamped — see [`MOMENTUM_MAX_STALL`], which is what decides
/// where this clamp stops applying.
///
/// **Four is a judgement, not a measurement**, and since issue #559 it is
/// pinned against a literal rather than derived from itself. For the suite's
/// 5000px/s flick four ticks is 333px in one frame and eight would be 667px —
/// a quarter of a 1080x2460 handset appearing between two pictures.
/// `a_stalled_frame_pays_at_most_four_ticks_of_fling` asserts that literal from
/// above and `a_gap_below_the_clamp_is_paid_in_full` asserts the clamp does not
/// bite below it.
///
/// **What that pins is a tolerance, not the point 4.0**, and the width of it is
/// deliberate rather than slack. The ceiling is four ticks of the *launch*
/// speed while the frame it measures is four ticks of the *once-decayed* speed,
/// which is about 5% lower, so the band admits anything in **[3.55, 4.2]** —
/// swept by the reviewer of #649 one hundredth at a time, not inferred: 3.5 and
/// 4.3 fail, 3.55 and 4.2 pass. 8.0 and 2.0, the two directions #559 asks
/// about, are both caught. Tightening it further would mean asserting the
/// decayed value, which pins [`MOMENTUM_FRICTION`] into a test about the clamp.
pub(super) const MOMENTUM_MAX_STEPS: f32 = 4.0;

/// The longest gap between two momentum ticks that a fling survives.
///
/// **A gap is one of two things and they want opposite answers.** A hitch — a
/// sheet rasterising, a slow paint, a collection — interrupts a fling the user
/// is *watching*; the honest answer is to keep going and pay for the time that
/// passed, which is what [`MOMENTUM_MAX_STEPS`] and the elapsed decay do
/// together. An absence — the app backgrounded mid-flick, the loop away for
/// seconds — is a fling nobody watched, and a list that starts moving on its
/// own when the user comes back is motion they cannot connect to anything they
/// did. Past this bound the fling is therefore abandoned outright: velocity to
/// zero, no wheel event, nothing left to resume.
///
/// **Charging the decay honestly is not enough on its own**, which is the
/// measurement that put a second bound here rather than only fixing the first.
/// [`MOMENTUM_FRICTION`] is geometric, so a one-second gap takes `0.95^60` =
/// 4.6% of the velocity — leaving 3.8px per tick of an 83.3px flick, seven
/// times [`MOMENTUM_MIN_VELOCITY`], and a measured 0.65s of coast still to run.
/// A gap of 1.7s is the first that decays an ordinary flick below the stop
/// threshold on its own, and by then the case for resuming at all is long
/// gone. (Issue #557 read that
/// 4.6% as the resulting velocity rather than the factor and concluded the
/// fling "simply ends". It does not, and the number is written down here so
/// that the next reader does not have to re-derive it.)
///
/// What the honest decay *does* buy, and it is most of the fix: for every
/// stall short enough to keep its fling, the coast now finishes at the instant
/// it would have finished undisturbed — 1712 to 1724ms across every stall this
/// bound lets through, and across stalls up to 1.5s with the bound lifted,
/// against 1696ms rising to 3132ms before. That is
/// `a_stall_does_not_extend_the_fling`.
///
/// **Half a second, and why that number.** It is the same order as
/// [`MAX_EVENT_AGE`], which already means "the loop was away" in this file, for
/// the same cause — an app backgrounded mid-gesture. (Only that one. The other
/// cause `MAX_EVENT_AGE` names is a clock jump, which cannot be a cause here: a
/// jump is not a gap between two momentum ticks.) Thirty dropped frames at 60Hz
/// is not a stutter,
/// it is a freeze, and every gap short enough to read as a stutter is well
/// inside this and keeps its fling.
///
/// The boundary is discontinuous — a 499ms stall leaves 1.15s of coast and a
/// 501ms one leaves none — and that is not an artefact waiting to be smoothed
/// away. Any bound has it, and moving the bound only moves the size of the
/// step: measured with this bound lifted and the decay charged honestly, the
/// residue is 1.55s at 100ms of stall, 1.15s at 500ms and 0.16s at 1.5s. What
/// the bound really separates is whether the user watched the gap happen, so a
/// step at the point where that stops being true is the honest shape for it
/// rather than a defect in it.
pub(super) const MOMENTUM_MAX_STALL: Duration = Duration::from_millis(500);

/// How many finger positions are kept behind the fling's launch speed.
///
/// This is storage, not policy: [`VELOCITY_WINDOW`] is the horizon that decides
/// what the speed is measured over, and this only bounds how far back the
/// storage can reach. Eight samples span seven intervals, which is 117ms at
/// 60Hz — longer than the horizon, so the horizon does the trimming — and 58ms
/// at the 120Hz Android actually feeds this app (see [`EventClock`] for why 120
/// and not the 238 the panel's digitiser is capable of). A shorter span is a
/// noisier speed, not a wrong one, and the reason the fling does not care about
/// the report rate is that the estimate divides a distance by the duration it
/// took: halve the rate and both halves halve together.
///
/// It does have to be more than two. A speed read off the newest pair alone is
/// measured across a single reporting interval — 8.3ms of finger, or 4.2ms if
/// the normalisation is ever switched off — and that little travel is mostly the
/// digitiser's own quantisation rather than the flick.
///
/// Small enough to be a fixed array in the recogniser rather than an allocation
/// on the input path.
pub(super) const SAMPLE_WINDOW: usize = 8;

/// The trailing window the fling's launch speed is measured over.
///
/// **Velocity used to be measured in pixels per move event**, which is a unit
/// with no time in it. `velocity = (x - last_x) * 0.8 + velocity * 0.2` is an
/// exponential average of per-*sample* distances, and it was then handed to
/// [`TouchGesture::tick_momentum`] as though it were pixels per 60Hz tick — true
/// only on a digitiser that happens to report at exactly 60Hz, which is a
/// digitiser nobody has shipped in a decade. On one reporting twice that, every
/// sample covers half the distance, so the same flick of the same list left
/// behind half the fling. That is the same mistake card K39 found in the *decay*
/// — a curve written in ticks rather than in seconds — one term earlier in the
/// same expression, and K39 fixed only the half that a frame-rate number could
/// show.
///
/// **The measurement, on the moto g stylus 5G.** The same scripted flick,
/// injected at two touch report rates, coast distance from the lift to the frame
/// the list stopped on:
///
/// ```text
///                     pixels per event     pixels per second
///   120Hz touch             283px                596px
///   240Hz touch             233px                594px
/// ```
///
/// 21% apart before and 0.3% apart after. A flick is a speed, and a speed does
/// not know what the digitiser's polling interval is; the left-hand column is
/// what it costs to write one down in a unit that does.
///
/// **Re-measured after the resampler was taken back out**, because a number
/// taken alongside a mechanism that has since been deleted is a number about
/// something else. Same handset, same GPU build, a scripted 1600px/s flick fed
/// through the recogniser at three report rates, coast distance from the lift
/// to the frame the fling settled on: 523.9px at 60Hz, 523.4px at 120Hz,
/// 524.0px at 240Hz — 0.1% across the three. The correction did not depend on
/// the resampler and did not leave with it.
///
/// So the launch speed is a distance over a duration, taken across the real
/// samples inside this window. `VelocityTracker`'s horizon in Android is 100ms
/// and there is no reason to disagree with it. One property comes with the
/// window rather than with the arithmetic, and it matters more than the
/// arithmetic does: **a finger that stopped does not fling.** If the digitiser
/// kept reporting while the finger sat still, the window fills with samples that
/// do not move and the speed goes to zero. If it stopped reporting altogether,
/// the newest sample falls out of the window and the speed goes to zero that way
/// instead. The old per-event average did neither — it held the speed of a
/// gesture that had been over for the better part of a second, and the list took
/// off from under a stationary finger the moment it lifted.
/// `a_press_that_became_a_scroll_never_becomes_a_context_menu` is where that is
/// pinned.
///
/// **This replaced the estimator, not only its unit, and that is a change of
/// feel at 60Hz too.** Worth stating flatly, because the rest of this comment
/// is about a unit conversion and it would be easy to read the whole change as
/// one. The old `(x - last_x) * 0.8 + velocity * 0.2` weights its samples
/// 0.8 / 0.16 / 0.032 — effectively the last three, dominated by the final one —
/// where this takes a plain chord across the whole window. For a finger moving
/// at a *constant* speed the two agree exactly, which is why the reference
/// configuration is untouched; for any finger whose speed varies they do not,
/// at 60Hz as much as anywhere. Measured on the host at a 60Hz panel and a 60Hz
/// digitiser, coast distance before against after:
///
/// ```text
///   constant speed, no jitter            657px -> 657px     +0.0%  (exact)
///   decelerating 3000 -> 1000px/s        356px -> 457px    +28.4%
///   accelerating 1000 -> 3000px/s        954px -> 856px    -10.2%
/// ```
///
/// The two shape rows use `v(u) = 2000 * (1 - shape * (u/0.25 - 0.5))` over a
/// 250ms drag; the magnitude is a function of that ramp, so read the sign and
/// the order of magnitude rather than the digits.
///
/// **Jittered sampling is deliberately not a row in that table**, because it is
/// not a shift — it is noise, and quoting a single draw of it as a percentage
/// would misdescribe it. Over 300 seeds at a 60Hz digitiser with each sample
/// displaced by up to a quarter of an interval:
///
/// ```text
///   old (per-event average)    mean 654px   sd 102px   range -27% .. +58%
///   new (chord over the window) mean 657px   sd   0px
/// ```
///
/// The signed difference straddles zero — the new estimate is the *larger* one
/// in 52% of seeds — so the honest statement is not "jitter makes flicks 5%
/// longer" but the stronger one: **the old estimate carried ±100px of coast
/// that was purely an artefact of when the digitiser happened to sample, and
/// this one carries none.** That is the same property as the noise-rejection
/// argument below, measured a second way.
///
/// Intended, and the reason is **noise rejection** — which is worth stating
/// carefully, because the obvious-sounding reason is false.
///
/// It is tempting to credit the window with "a finger that stopped does not
/// fling". It does not own that property:
/// [`TouchGesture::sample_velocity`]'s staleness
/// guard does, and the guard is in front of the window and independent of its
/// width. Measured — a finger at 2000px/s that stops dead, then the same
/// estimator narrowed to the newest *pair*:
///
/// ```text
///                                       window       newest pair
///   digitiser goes silent, 17ms         2000px/s        2000px/s
///   digitiser goes silent, 150ms           0px/s           0px/s
///   still reporting, 17ms of stillness  1667px/s           0px/s
///   still reporting, 50ms of stillness  1000px/s           0px/s
/// ```
///
/// The pair is *identical* when the digitiser falls silent — both are the
/// guard — and strictly **better** when it keeps reporting a stationary finger,
/// where the window is still averaging in motion that has stopped. So the
/// narrow estimator has the stopped-finger property too, and has it sooner.
///
/// What the window actually buys is immunity to sampling noise, which is large
/// and is the honest justification. One 6px blip on the final report costs a
/// 2000px/s estimate 5% across eight samples and **36%** across the newest pair
/// (`one_noisy_sample_cannot_own_the_launch_speed`), and over 300 jittered
/// seeds the old per-event average carries a standard deviation of 102px of
/// coast where this carries **zero** (see the table above). A flick should not
/// depend on which microsecond the digitiser happened to sample.
///
/// The old average failed for a different reason again: it had no time in it at
/// all, so it held the speed of a gesture that had been over for the better
/// part of a second.
///
/// **Where this does disagree with `VelocityTracker`**, since the horizon is
/// borrowed from it: AOSP fits a curve across the horizon to estimate the
/// velocity *at the last sample*, where this takes a first-to-last chord, which
/// is the window's *mean*. So a finger decelerating into the lift launches at
/// more than the speed it was actually going — measured, 397px of coast where
/// its terminal 933px/s warrants about 311px. That is a knowingly cruder
/// estimator, not an oversight; a least-squares fit is a change of its own
/// shape and would re-tune the feel a second time in the same PR.
///
/// It changes what a flick does on any digitiser not reporting at 60Hz as well,
/// and it is supposed to. [`MOMENTUM_FRICTION`] is the knob if the corrected
/// flings overshoot.
pub(super) const VELOCITY_WINDOW: Duration = Duration::from_millis(100);

/// How long a still finger must stay down to mean "context menu".
///
/// `ViewConfiguration.getLongPressTimeout()`, which every Android widget has
/// used since API 1 and which is therefore the only duration a phone user has
/// been taught. Shortening it would steal presses from taps that happen to
/// linger; lengthening it would make the menu feel unreachable.
pub(super) const LONG_PRESS_TIMEOUT: Duration = Duration::from_millis(500);
/// How old an event may map before [`EventClock`] stops believing its anchor.
///
/// Half a second is far longer than any plausible input latency, so an event
/// that maps further back than this says the *anchor* has stopped describing
/// the offset between the two clocks — the loop was away (the app was
/// backgrounded mid-gesture), or the device's clock jumped. Re-anchoring is the
/// answer to both, and it is the only thing this constant does.
///
/// **It does not detect a wrong unit, and no threshold could.** [`EventClock`]
/// uses only *differences* between event timestamps — that is the whole of why
/// it is safe without asserting what base the device counts in — so the
/// absolute epoch is invisible to it by construction, and a coarser unit
/// (milliseconds read as nanoseconds) makes those differences 10⁶ times
/// *smaller*, not larger. There is no unit mismatch that dates two samples
/// further apart than they really are.
///
/// What a coarser unit actually does is collapse the span the launch speed
/// divides by, which is why [`MAX_FLING_VELOCITY`] exists: measured, a 64ms
/// flick whose timestamps are milliseconds read as nanoseconds asked for a
/// single 41,666,668px frame before that clamp was added. See
/// `a_clock_running_in_the_wrong_unit_cannot_teleport_the_list`.
pub(super) const MAX_EVENT_AGE: Duration = Duration::from_millis(500);

/// The fastest a fling may leave the finger, in pixels per second.
///
/// `ViewConfiguration.getScaledMaximumFlingVelocity()` — 8000dp/s, the number
/// Android has clamped its own flings to since API 1. Coordinates reach this
/// module already divided by the display's scale factor, so 8000 here is 8000
/// *dp* and the two agree.
///
/// **Defence in depth, not a live bug.** The launch speed is now a distance
/// divided by a measured duration ([`VELOCITY_WINDOW`]), and a quotient is
/// unbounded when its denominator is wrong: on `main` the estimate was a
/// per-event distance and could never exceed a screen's width, whereas this one
/// is as large as the span is small. `MotionEvent::event_time()` is documented
/// as `java.lang.System.nanoTime()` nanoseconds and the `ndk` crate says so
/// too, so on a conforming device the span is tens of milliseconds and the
/// estimate stays in the low thousands of dp/s.
///
/// It is **not** claimed that no one can flick this fast — AOSP picked 8000
/// precisely because people can, and a hard flick on a large screen is exactly
/// the gesture that gets there. A flick at or past the ceiling is clamped to it
/// on Android too, which is the behaviour being matched rather than a corner
/// being written off. The clamp is
/// here because the cost of being wrong about a platform contract should be a
/// fast fling rather than the list teleporting to its end, and because
/// [`MOMENTUM_MAX_STEPS`] already spends four lines making exactly that
/// argument about a stalled frame. A clamp that is never reached costs one
/// comparison per lift.
pub(super) const MAX_FLING_VELOCITY: f32 = 8000.0;
