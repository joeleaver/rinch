//! The app-level half of one Android frame: turn the frame clock, then say
//! what the frame still needs before the surface is presented.
//!
//! `android_runtime` compiles only for `target_os = "android"`, but what a
//! frame *is* costs nothing to run on a host, and it is the part that has to be
//! pinned down by tests — so it lives here and is compiled for the host test
//! build too, the way `touch_gesture` and `android_ime` are.

use std::time::Duration;

use rinch_platform::{AppAction, PlatformEvent};

use crate::app::RinchApp;

/// What one frame asked of the shell.
pub(crate) struct Frame {
    /// What `RinchApp` wants done — a redraw request, an exit, and so on.
    /// Read by the loop in `android_runtime`, which the host test build does
    /// not compile.
    #[cfg_attr(not(all(feature = "android", target_os = "android")), allow(dead_code))]
    pub actions: Vec<AppAction>,
    /// Layout the shell still has to resolve before it paints.
    pub pending_layout: bool,
    /// Pixels the shell still has to present.
    ///
    /// A transition on a paint-only property — `opacity`, `transform`, a
    /// colour — marks its node `PAINT`-dirty and nothing else, so
    /// `has_pending_layout` stays false and the loop's other two reasons to
    /// present (a `RequestRedraw` action, scroll momentum) never fire either.
    /// Turning the clock without this is turning it in private: the sheet
    /// slides in the tree and the surface still shows the frame from before
    /// the tap, until something unrelated forces a present — the next tap,
    /// which by then is landing on a sheet that is logically already open.
    pub needs_paint: bool,
}

/// Turn the frame clock and report what the frame needs.
///
/// [`PlatformEvent::AboutToWait`] *is* the clock. It is the one place
/// `RinchApp` advances CSS transitions and CSS animations, marks the scene
/// dirty when either moved, resolves the dirty state that the input handlers
/// deliberately leave for it to batch, and drains the pending focus requests
/// effects raise.
///
/// A shell that never sends it has no clock at all, and the failure is quiet
/// rather than obviously frozen: a transitioned property is sampled once, at
/// the instant the transition starts — which is its *old* value — and stays
/// there for ever, while every un-transitioned property on the same element
/// applies immediately. A bottom sheet written the ordinary way (a full-screen
/// root whose `pointer-events` flips, a scrim whose opacity fades, a panel that
/// slides up from below the fold) then answers a tap by going pointer-active
/// and not moving: the sheet is logically open, invisible, and covering the
/// screen, so the next tap anywhere lands on its scrim and closes it again.
/// Nothing about the app looks broken — every screen still paints, every
/// un-animated control still works — which is why this was found by tapping a
/// chip on a phone rather than by anything in CI.
///
/// The Android loop calls this once per iteration, and paces those iterations
/// against the display's own frame interval (see [`poll_timeout`]), so
/// transitions and animations get a clock that runs at whatever the panel
/// runs at — the same arrangement the winit shell has, where
/// `ActiveEventLoop::about_to_wait` fires per redraw and `ControlFlow::Wait`
/// holds the loop still in between. Card K37 is where that stopped being a
/// hard-coded 16ms: on the moto g stylus 5G, a 120Hz panel, 16ms was a 2x cap
/// on how often this could be called at all.
pub(crate) fn pump_frame(app: &mut RinchApp, window_size: (u32, u32), scale_factor: f64) -> Frame {
    let actions = app.handle_event(PlatformEvent::AboutToWait, window_size, scale_factor);
    Frame {
        pending_layout: app.has_pending_layout(),
        needs_paint: app.scene_dirty,
        actions,
    }
}

// ── Pacing ───────────────────────────────────────────────────────────────────

/// How long the loop should block in `poll_events` before its next iteration.
///
/// `None` means "until something happens": no timeout at all, sleep on the
/// looper until Android delivers input, a lifecycle event, or one of this
/// crate's own producers rings the waker.
///
/// **The 16ms this replaces, and what it cost.** The Android loop used to call
/// `poll_events(Some(Duration::from_millis(16)))` unconditionally, and
/// `poll_events` blocks for its whole timeout when nothing arrives. So 16ms
/// was two different decisions wearing one number: it was the frame clock's
/// tick *and* it was the polling interval for every queue a Java thread
/// writes. Both jobs were done badly.
///
/// It was too *long* while something was animating. Card K35 left the GPU path
/// painting a frame in 4.1 / 18.8 / 7.4 ms on three screens of SetListArray,
/// while frame-to-frame on the same traces was 20.4 / 36.0 / 24.0 — four to
/// seventeen milliseconds of every frame was this timeout, not work. The
/// software path paid it identically, because it is not a property of either
/// renderer. Two rounds of paint optimisation (K24, K35) were therefore
/// invisible: the app ran at ~42-50fps whichever painter was compiled in,
/// because the loop had decided in advance how often it was allowed to try.
///
/// And it was too *short* while nothing was. A still screen woke sixty-two
/// times a second to discover that it was still still — a full iteration each
/// time, with a frame-clock tick, six queue drains and a `has_pending_images`
/// scan that takes a process-global mutex — and then went back to sleep. That
/// is battery spent on asking.
///
/// **So the loop asks what state it is in, which it already knows.** The
/// predicate is `presented`: did this iteration actually put pixels on the
/// glass? That is exactly the loop's existing `needs_paint` — a running
/// transition or animation (via [`Frame::needs_paint`] and K23's `had_running`
/// guard), pending layout, a decoding image, scroll momentum, a requested
/// redraw — narrowed by whether the present really happened. Narrowed,
/// because the alternative is a spin: a predicate that says "keep going" while
/// nothing blocks is a busy-wait, and the surface is the only thing in the
/// iteration that blocks. If the paint was skipped or the present failed, the
/// loop must not come straight back to try it again as fast as the CPU allows.
///
/// **A present that failed is still a frame that is owed, though**, and that
/// narrowness used to lose it (issue #563). `presented` false with nothing
/// pending is answered `None` here — sleep until something happens — so a CSS
/// transition whose present failed froze where the failure left it until an
/// unrelated event happened by. The loop now arms `REDRAW_PENDING` when a
/// present it attempted did not happen, which arrives here as `wake_pending`
/// and buys the frame back. It is **not** the busy-wait the paragraph above
/// refuses, but that is not arithmetic this function does on its own — see the
/// next paragraph, which is the half a reviewer had to construct a counter-case
/// for.
///
/// **`spent` is the whole iteration, paint included, and that is what makes
/// the retry need a clock reset.** A paint that overran the display's frame —
/// "the common one on the software path", per `a_frame_that_overran_its_
/// deadline_does_not_sleep_at_all` just below, and 85.2ms against an 8.33ms
/// panel in the software `sheet` row of the table above — saturates
/// `frame_interval - spent` to `Duration::ZERO`. For a frame that *reached the
/// glass* that is right and deliberate: the work was real, the display is
/// waiting, and the loop should come straight back. For a frame that **failed**
/// it is the opposite, because coming straight back means failing again
/// immediately, at whatever rate the CPU allows — exactly the spin this
/// function exists to refuse, reintroduced by the repair for #563. So the loop
/// restarts its frame clock as it arms (`frame_start = Instant::now()` beside
/// the store), and `spent` on the retry is the loop's own back edge rather than
/// the paint that just failed. Only then is the answer a whole frame.
///
/// See `retry_owed_frame` below for the sequence and for what the retry costs.
///
/// `wake_pending` is the second half, and it closes a race rather than
/// describing a state. `REDRAW_PENDING` is swapped to false early in the
/// iteration, but a cross-thread callback that lands *after* that swap, or an
/// effect that sets a signal during the paint, sets it again — and would then
/// wait for the next unrelated event. Reading it once more, immediately before
/// the poll, means the only way to lose a wake is for it to arrive during
/// `ALooper_pollAll` itself, which is the case the waker's counted eventfd
/// already handles.
///
/// **When it is animating, the timeout is what is left of the frame.**
/// Not zero. Zero would be correct in the sense that the present blocks —
/// `Fifo` on the GPU path, `ANativeWindow_lock` waiting for a free buffer on
/// the software one — but it would put the loop's speed entirely in the hands
/// of how many buffers the compositor happens to have spare, and "render
/// frames nobody sees" is the thing K35 refused Mailbox for. Subtracting the
/// time already spent from one display frame gives back the slack when the
/// frame was cheap and gives back nothing when it was not, so a paint that
/// overruns is never delayed by its own pacing. Input still cuts the sleep
/// short: this is a poll timeout, not a sleep.
///
/// **What it measured**, on the moto g stylus 5G at 1080x2460, release build,
/// with the probe K24 established and K35 reused — a `log::info!` per
/// presented frame through `adb logcat`, medians over the frames of a
/// sixteen-second scripted trace on three screens of SetListArray: the library
/// list flicked and left to coast, the sort and group sheet sliding open and
/// shut, and a PDF page on song detail flicked the same way. `paint` is
/// resolve, build and present together; `f2f` is the interval between one
/// presented frame and the next. Both builds ran the identical `adb shell
/// input` script, minutes apart, on the same handset.
///
/// ```text
/// software, the shipping path      paint    f2f     fps   frames
/// 16ms poll     library              7.5   25.2    39.6      434
///               sheet               87.8  115.9     8.6       64
///               pdf                  7.3   24.1    41.6      613
/// this          library              7.5    8.4   119.0     1083
///               sheet               85.2   95.5    10.5       64
///               pdf                  7.9    8.3   119.9     1293
///
/// android-gpu                      paint    f2f     fps   frames
/// 16ms poll     library              3.5   21.0    47.6      794
///               sheet               21.5   39.8    25.1      104
///               pdf                  7.3   24.0    41.7      688
/// this          library             15.0   16.3    61.3     1000
///               sheet               37.4   40.9    24.5      104
///               pdf                 22.2   23.0    43.4      715
/// ```
///
/// The `frames` column is the point restated: on the software path the same
/// sixteen seconds of the same gestures carried two and a half times as many
/// frames to the glass, and nothing in the painter changed to do it.
///
/// **120fps is not a typo and this panel is why.** The moto g stylus 5G offers
/// 60, 90 and 120Hz and runs this app at 120 — `dumpsys display` says
/// `mActiveSfDisplayMode ... refreshRate=120.00001` while the app is
/// foreground, and the loop's own `InitWindow` line agrees: `frame=8.33ms`,
/// asked of the display rather than assumed. (The same command answers
/// `refreshRate=60.000004` with the app in the background, which is the mode
/// change `RATE_RECHECK` in the runtime exists to catch.) A 16ms poll on a
/// 120Hz panel is not a rough approximation of a frame, it is two of them, and
/// the software path was therefore capped at half the display's rate on both
/// screens where the paint was cheap enough to matter. Both land on 8.3-8.4ms,
/// which is the panel's frame, against paints of 7.5 and 7.9: the loop is now
/// doing the work the whole frame is made of and almost nothing else.
///
/// The sheet moved by exactly one poll's worth — 115.9ms to 95.5 — and should
/// not have moved by more: 85ms of software rasterisation is not a frame this
/// or any pacing decision can shorten, and the 20ms that did come off is the
/// timeout that used to be waited out on top of it. It is in the table to show
/// the difference between the two kinds of gap. Where paint is the cost, K37
/// removes one poll and no more; where waiting was the cost, it removes the
/// wait.
///
/// **The GPU column needs reading with K35's warning in hand**, which is that a
/// probe around a `Fifo` present measures the display's back-pressure and not
/// work. `paint` rises there — 3.5 to 15.0 on the library — while `f2f` falls,
/// which is what "the wait moved from the poll into the present" looks like
/// from inside the paint block. Broken out with a second probe on the same
/// traces, the acquire is **under 0.1ms** on all three screens (0.08 / 0.07 /
/// 0.06) and everything after it — blit, submit, `frame.present()` — is 12.5 /
/// 31.1 / 4.9. So on the library and the sheet the loop is not waiting to be
/// given an image, it is waiting for the queue to take one back, and its 16.3ms
/// frame-to-frame is two of the panel's 8.33ms vsyncs rather than the loop's
/// own deadline.
///
/// **Card K42 went and found out why the queue will not take one back, and it
/// is not the display.** Waiting on vello's own submission — before the
/// acquire, so no swapchain image is in the picture at all — the library
/// frame takes 17.8ms of GPU time on this handset, against the 8.33ms the
/// panel gives it. Nothing in this function or in the swapchain configuration
/// can make a frame land on every vsync when rasterising it costs two of
/// them, and K42 measured the three obvious swapchain knobs to prove it: two
/// swapchain images, four, and `Mailbox` all come out at 57.6-58.1fps, the
/// same as today. The two vsyncs are the GPU's, and the loop is already
/// pacing itself correctly against them — `poll_timeout` subtracts a 17ms
/// spent frame from an 8.33ms interval, gets `Duration::ZERO`, and comes
/// straight back round. See the table on `android_runtime::GpuSurface` for
/// the whole of it, including what does move the number (pixels) and what
/// cannot be moved from this repository (the blit, which wgpu (27 to 30) will not let
/// vello skip).
///
/// The PDF screen is the exception that keeps the reading honest: 4.9ms after
/// the acquire against a 22.2ms paint means seventeen of those milliseconds are
/// `build_scene` and vello's `render_to_texture`, which is work and not
/// back-pressure. Nothing about pacing can move it, and nothing about pacing
/// did — 24.0ms to 23.0ms. Frame-to-frame is what the user sees, and it
/// improves or holds on all three.
///
/// **And on a still screen it does nothing at all**, which was the other half
/// of the card and the half that could have been a worse bug than the one being
/// fixed. A loop that spins when nothing is happening does not show up in any
/// frame-time trace; it shows up in the battery. Measured on the same handset,
/// app foreground on the library list, ten seconds after launch to let the
/// first paint settle, then sixty seconds of nobody touching anything:
///
/// ```text
///                    loop iterations   android_main   android_main
///                        in 60.2s      utime+stime    voluntary ctxt
/// software
///   16ms poll                  3534    +137 jiffies   642 ->  4161
///   this                          0      +0 jiffies    13 ->    13
/// android-gpu
///   16ms poll                  3539    +133 jiffies   638 ->  4163
///   this                          0      +0 jiffies    89 ->    89
/// ```
///
/// The first column is a counter in the loop itself logged per iteration, so it
/// is the loop counting its own wake-ups; 3534 in 60.2 seconds is 58.7 a
/// second, which is the 16ms timeout expiring and finding nothing, over and
/// over. The other two columns come from
/// `/proc/<pid>/task/<android_main>/{stat,status}` and are the same fact told
/// by the kernel instead of by the app: 137 jiffies is 1.37 seconds of CPU
/// burned in a minute of doing nothing, and 3519 voluntary context switches is
/// the thread going to sleep 3519 times.
///
/// After the change all three are zero. Not "small" — zero: **the thread that
/// runs this loop did not wake once in a minute**, which is the strongest form
/// the claim can take, and it is the same on both renderers because the poll
/// was never a property of either.
///
/// The counterpart check, that the loop still wakes when it should, is
/// SetListArray's own attachment viewer: its chrome auto-hides through a
/// `set_timeout(4000, ..)` that fires on the timer crate's shared thread and
/// hops back through `run_on_main_thread`. Opened full-screen and then left
/// alone — no touches, nothing else on the screen moving — the bar still
/// disappears four seconds later. That is the whole waker chain (background
/// thread, `dispatch_to_main_thread`, `wake_main`, `ALooper_wake`, an iteration
/// of a loop with no timeout) demonstrated by a feature nobody wrote for the
/// purpose.
///
/// **Why this is not `AChoreographer`**, which is the obvious answer and was
/// the card's first suggestion. It is Android's real vsync signal and it would
/// be the right clock; at this dependency pin it is not reachable without
/// building the plumbing for it, and the plumbing fights the event loop:
///
/// - `android-activity` 0.6 exposes no choreographer API of any kind. What it
///   does expose is `AndroidApp::create_waker()`, which is what
///   `rinch_android::wake` is built on and what makes the untimed sleep above
///   safe.
/// - `ndk` 0.9 — the pin — has no `choreographer` module. The safe wrapper
///   exists upstream but landed after this release.
/// - `ndk-sys` 0.6 *does* declare the raw entry points
///   (`AChoreographer_getInstance`, `postFrameCallback64`, `postVsyncCallback`
///   and the rest), but `ndk` 0.9 does not re-export it, so reaching them means
///   taking a second, version-locked direct dependency and writing the `unsafe`
///   ourselves.
/// - And then the shape is wrong. `AChoreographer_getInstance()` binds to the
///   *calling thread's* looper, which for `android_main` is the same looper
///   `poll_events` polls, so a frame callback is dispatched from inside
///   `ALooper_pollAll` (which is what the native-activity backend this crate
///   builds against actually calls) as a looper callback — and its
///   `poll_events` answers `ALOOPER_POLL_CALLBACK` with
///   `error!("Spurious ALOOPER_POLL_CALLBACK from ALopper_pollAll()
///   (ignored)")`, typo and all. Every vsync would print that. The honest way
///   in is a choreographer on a looper of its own that rings the waker, which
///   is a thread and a synchronisation problem in exchange for a signal the
///   display is already giving us through the present.
///
/// **`polls_due` is the one thing the loop cannot work out for itself.**
/// `rinch_core::reactive::poll_signal` bridges an external source — an audio
/// thread's atomic, a network flag — into a signal by being *sampled once per
/// frame*, and `drain_polls` does that sampling from this loop. A loop that
/// sleeps until an event never iterates, so it never drains, so a
/// `PollRate::Hz(60)` bridge silently stops the moment the screen goes still.
/// Nothing wakes it, because there is no producer to do the waking: the value
/// is sitting in an atomic that nobody has been asked to look at. This is the
/// only queue in the process that works that way, and it is why the argument
/// exists rather than another waker. See `reactive::next_poll_due` for why
/// `PollRate::EveryFrame` is excluded from the answer, and note that the
/// answer is `None` — no constraint at all — for every app that has not called
/// `poll_signal`, which is all of them today.
///
/// Which is the substantive point: the surface *is* a vsync signal here. Under
/// `Fifo` the swapchain blocks, and on the software path `ANativeWindow_lock`
/// blocks for a free buffer — K27 measured that and called it "the display's
/// back-pressure rather than work". (K42 adds the caveat that on a screen
/// whose frame costs more than a refresh, what the swapchain is actually
/// signalling is the *renderer's* back-pressure wearing the display's
/// clothes. It still blocks, so it still paces; it just stops being a vsync
/// signal and becomes a "the GPU is behind" signal, which for this loop's
/// purposes calls for the same behaviour.) The deadline below is the belt to
/// that braces, and the reason for having both is that neither is sufficient
/// alone:
/// the back-pressure only appears once the queue is full, which is one or two
/// frames of running flat out, and the deadline alone would not notice a panel
/// that changed mode after `InitWindow` read its rate.
pub(crate) fn poll_timeout(
    has_surface: bool,
    presented: bool,
    wake_pending: bool,
    spent: Duration,
    frame_interval: Duration,
    polls_due: Option<Duration>,
) -> Option<Duration> {
    // Nothing this loop can do without a surface, so nothing to come back for.
    // The `surface.is_none()` bail in `run_loop` `continue`s before the input
    // drain, before all six queue drains, before `drain_main_callbacks`,
    // before `drain_polls`, and before the frame clock — so an iteration with
    // no surface does **no work that a later wake could do**, and any deadline
    // set here buys a wake-up that accomplishes nothing.
    //
    // Not *no work*: two things do run above the bail, the pending
    // `window_focus_change` dispatch and the `backgrounded` composition flush.
    // Neither is a reason to come back later, because both latches are set only
    // inside the `poll_events` closure — so the iteration the looper delivers
    // the event on is the iteration that consumes it, nothing accumulates, and
    // nothing falls due in between. That is the whole of what a self-scheduled
    // wake could serve here, and it is empty.
    //
    // It is not merely wasteful, it is unclearable, which is the shape this
    // repository keeps getting bitten by. `REDRAW_PENDING`'s only clear is the
    // `swap(false)` below that bail, so a redraw requested while the surface
    // is gone latches — and `WindowFocus(false)` requests one
    // (`window_focus_change.rs`, `AppAction::RequestRedraw`) from the block
    // immediately *above* the bail, on the very iteration the activity
    // backgrounds, because `LostFocus` and the `TerminateWindow` that drops
    // the surface arrive together. Read as `wake_pending`, that latch would
    // pace every subsequent iteration at a full frame interval with `spent`
    // near zero: a background spin for as long as the app is away, at the
    // panel's rate rather than the old timeout's.
    //
    // `polls_due` is gated for the same reason and is the worse of the two:
    // `drain_polls` is below the bail too, so a timed `poll_signal` never
    // advances its `last_fired`, `next_poll_due` saturates to
    // `Duration::ZERO`, and the loop stops blocking entirely. Nothing is lost
    // by sleeping instead — the work could not have been done — and
    // `InitWindow` arrives through the looper, so the wake-up is guaranteed.
    if !has_surface {
        return None;
    }

    let paced = if presented || wake_pending {
        Some(frame_interval.saturating_sub(spent))
    } else {
        None
    };
    match (paced, polls_due) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, b) => b,
    }
}

/// Whether a frame the loop owed, and could not put on the glass, has to ask
/// to be drawn again.
///
/// This is the other half of [`poll_timeout`]'s `presented`, and it exists
/// because that argument is deliberately narrow (issue #563). `presented`
/// means the pixels reached the window, not that a paint was attempted —
/// which is what stops a failing present from becoming a busy-wait — but on
/// its own it leaves a state with no way out:
///
/// 1. `needs_paint` is true because a CSS transition is running. A transition
///    marks its node dirty; it does not queue a redraw *action*.
/// 2. The present fails, so `presented` is false.
/// 3. `REDRAW_PENDING` was swapped to false earlier in the same iteration and
///    nothing has set it again.
/// 4. `poll_timeout(true, false, false, …)` therefore answers `None`, and the
///    loop sleeps on the looper.
///
/// The frame is still owed and nothing is going to ask for it. The transition
/// is logically still running, so whenever an unrelated event does arrive the
/// loop jumps straight to the transition's correct position — the failure is a
/// freeze, not corruption, and any touch or waker recovers it, which is
/// exactly why it could sit here unnoticed. It is this repository's recurring
/// shape (#189, #463, #315, #479) inverted: **asleep until an event that may
/// never be delivered**, rather than armed until one. The standing cure is the
/// same one — a second, independent condition, not a more careful teardown.
///
/// It is not only the transition. `needs_paint` is `redraw || pending_layout
/// || momentum || frame.needs_paint`, and the `redraw` in it has already been
/// swapped out of `REDRAW_PENDING` by the time the present runs, while
/// `pending_layout` has been resolved by `resolve_and_repaint` just above it.
/// So a failed present drops a cross-thread callback's redraw request and a
/// finished image decode as surely as it drops a transition frame; the
/// transition is merely the case that keeps *asking*, which is what makes the
/// stall visible as a frozen animation rather than as one late pixel.
///
/// So the loop arms `REDRAW_PENDING` when a present it attempted did not
/// happen, and `poll_timeout` reads that as `wake_pending`. **"Once" in this
/// function's name means one frame at a time, not one attempt ever**: the
/// retry repeats for as long as the present keeps failing, and what bounds it
/// is the interval between attempts, never a count.
///
/// **That interval is not free — the loop has to restart its frame clock to
/// get it.** `poll_timeout` answers `frame_interval - spent`, and `spent` is
/// the whole iteration including the paint, so a paint that overran the
/// display's frame saturates it to `Duration::ZERO`: an immediate retry, at
/// whatever rate the CPU allows, which is precisely the spin
/// `SoftSurface::present_pixels` returns a `bool` to prevent. Overrun is not a
/// contrived case — this module's own `a_frame_that_overran_its_deadline_does_
/// not_sleep_at_all` calls it "the common one on the software path", and the
/// software `sheet` row of K37's table is an 85.2ms paint against an 8.33ms
/// panel. So the loop pairs the store with `frame_start = Instant::now()`, and
/// the retry is measured from the arm rather than from the frame that never
/// reached the glass. The two are one action; separating them gives back the
/// busy-wait, which is why they are one `if` and why
/// `a_retry_after_an_overrunning_paint_still_sleeps_a_whole_frame` exists.
///
/// A *presented* frame that overran still gets `Duration::ZERO` and should:
/// the work was real and the display is waiting. The asymmetry is the whole
/// point — coming straight back after a success is catching up, and coming
/// straight back after a failure is failing faster.
///
/// The cost, stated here rather than discovered: a present that keeps failing
/// retries at the panel's rate (~120/s on the moto g stylus 5G) instead of the
/// ~62/s of the 16ms poll card K37 replaced. `PresentFaultLog` is what keeps
/// that from also being ~120 log lines a second — the fault is reported once
/// at `error` and at `debug` thereafter, until a present succeeds.
///
/// **It self-clears**, which is the second half of the cure. The retry
/// iteration swaps `REDRAW_PENDING` back to false before it paints, so one
/// successful present re-paces the loop on `presented` and nothing arms it
/// again. `attempted` is what keeps it from arming anything else: a still
/// screen presents nothing and owes nothing, and dropping that guard would put
/// the loop back to waking at the refresh rate for ever — the battery half of
/// card K37, and a worse bug than the one this fixes.
pub(crate) fn retry_owed_frame(attempted: bool, presented: bool) -> bool {
    attempted && !presented
}

/// Whether a repeating present fault is still news.
///
/// A present that keeps failing is now retried at the panel's rate rather than
/// slept through (see `retry_owed_frame`), and every failing path in
/// `android_runtime`'s two surfaces that logs anything logs at `error` — three
/// of the four. (The fourth, `SoftSurface`'s `native.lock(None)` returning
/// `Err`, logs nothing and is left alone: per issue #563's table that is the
/// window going away, and `TerminateWindow` follows it through the looper.)
/// Left alone that is **~120
/// `log::error!` lines a second, for ever**, for a fault that by construction
/// is not going to change on its own: `guard.lines()` answering `None` is a
/// permanent window-format fault, and issue #563's own table calls it that.
/// Before the repair the loop slept and the line appeared once; the wake rate
/// is the cost #563 accepted, a log flood on top of it is not.
///
/// So the first failure since the last success is reported at `error` — with
/// the fault named, which is the whole value of the line — and the repeats at
/// `debug`. A successful present makes the next failure news again, so a
/// window that recovers and breaks later still shouts the second time.
///
/// It lives here, beside the decision that causes the repeats, rather than in
/// either surface: `SoftSurface` and `GpuSurface` are on complementary `cfg`s
/// and would otherwise each grow their own copy, and only one of them is ever
/// compiled, so a divergence between the two could not be caught by building.
#[derive(Default)]
pub(crate) struct PresentFaultLog {
    reported: bool,
}

impl PresentFaultLog {
    /// A present failed. `true` the first time since the last success — report
    /// it at `error` — and `false` for every repeat after that.
    pub(crate) fn failed(&mut self) -> bool {
        let first = !self.reported;
        self.reported = true;
        first
    }

    /// Whether a fault has already been reported, **without** claiming the
    /// report.
    ///
    /// For the second line a single failed attempt can emit — `acquire`'s
    /// "swapchain Outdated, reconfiguring" sits in front of its own `error` —
    /// which must not consume the one `error` the fault itself is owed.
    ///
    /// `acquire` is the only caller and it is `cfg(feature = "android-gpu")`,
    /// so the software build has no use for this; the host test build does,
    /// which is why the `allow` is conditional rather than blanket.
    #[cfg_attr(not(feature = "android-gpu"), allow(dead_code))]
    pub(crate) fn reported(&self) -> bool {
        self.reported
    }

    /// A present reached the glass. The next failure is news again.
    pub(crate) fn presented(&mut self) {
        self.reported = false;
    }
}

#[cfg(test)]
mod pacing_tests {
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
        if retry_owed_frame(needs_paint, state.presented) {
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

    /// The truth table, because each wrong cell is a different bug.
    #[test]
    fn only_an_attempted_present_that_did_not_happen_arms_a_retry() {
        assert!(
            retry_owed_frame(true, false),
            "the owed frame — #563, the whole point"
        );
        assert!(
            !retry_owed_frame(true, true),
            "a frame that reached the glass is paid for; `presented` paces the \
             next one and arming here would never clear"
        );
        assert!(
            !retry_owed_frame(false, false),
            "a still screen attempted nothing and owes nothing — arming here \
             is card K37's battery regression, which is the worse bug"
        );
        assert!(
            !retry_owed_frame(false, true),
            "the loop cannot reach this (it assigns `presented` only inside \
             the block `attempted` gates), and arming on it would never clear"
        );
    }
}
