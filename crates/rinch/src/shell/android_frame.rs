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

#[cfg(test)]
mod pacing_tests;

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
///
/// `can_present` is false when no retry can succeed: the surface's GPU device
/// is lost, and only a new window brings another. Retrying then would rebuild
/// and fail a frame at the panel's rate for as long as the app is on screen.
pub(crate) fn retry_owed_frame(attempted: bool, presented: bool, can_present: bool) -> bool {
    attempted && !presented && can_present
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
