//! A window's software presentation, apart from softbuffer itself: when its
//! surface is made and dropped (the idle trim, #2843, and the shrink rule),
//! which frame it shows ([`ShownFrame`], #2698), and the idle timer.
//!
//! Everything here is generic over the [`PresentTarget`], so the tests drive
//! it with a stand-in for softbuffer's surface.

use std::time::{Duration, Instant};

use super::damage::Changes;
use crate::app::pixels_log::PixelsLog;

/// What presents a frame's pixels: a softbuffer surface
/// ([`SoftSurface`](super::SoftSurface)), or a test's stand-in.
pub(crate) trait PresentTarget {
    /// Present `pixels` (`width * height * 4` bytes, RGBA8, tightly packed),
    /// resizing first if the target has another size. `changes` says what
    /// the frame changed, for a target that copies only that (#3312).
    fn present(&mut self, pixels: &[u8], width: u32, height: u32, changes: Changes<'_>);

    /// Configure the target at `width` x `height` ahead of a present.
    fn resize(&mut self, width: u32, height: u32);

    /// Ask for a frame callback for the commit the next [`Self::present`]
    /// makes (#3317): on Wayland, winit then holds the window's next
    /// `RedrawRequested` until the compositor shows the frame
    /// ([`super::super::soft_pacing`]). Called right before every present.
    fn request_frame_callback(&self) {}
}

/// The shrink rule: a target configured at most `1 / SHRINK_REMAKE_RATIO` of
/// the area it has been configured at (its high-water) is made again.
///
/// softbuffer keeps one target's buffers at the largest size it was ever
/// configured at, rounded up to a power of two of the bytes, and never
/// shrinks them: on Wayland its two `wl_shm` pools (`WaylandBuffer::configure`
/// only grows a pool), on X11 its MIT-SHM segment (`alloc_segment` only
/// reallocates to grow) or the `Vec` it sends over the wire. The pages a
/// large frame wrote stay resident in the pool's memfd (`RssShmem`) after the
/// window is small again: measured, 45 MB at 4K that stayed at 800x600.
///
/// A new target sized for `n` bytes gets less than `2n` (the power of two at
/// or above it). At `n` at most a quarter of the high-water `h`, that is under
/// `h / 2`, at most half the pool the old target holds, which is at least `h`:
/// a remake always gives back at least half of every buffer, so none is paid
/// for a small gain. Relative to the high-water, a drag-resize that only
/// shrinks a little each frame remakes nothing until the window is down to a
/// quarter of its area (half of each side), once; the remake resets the
/// high-water to that size, so the next needs another quarter. A grow never
/// remakes.
pub(crate) const SHRINK_REMAKE_RATIO: u64 = 4;

/// A window's presentation (#2843): the target it presents to while it has
/// one, which frame that shows ([`ShownFrame`]), and when the target is
/// dropped for idleness.
///
/// The target is made by `make` at a present that finds none: the first, and
/// the first after an idle trim. A present (or [`Self::resize`]) at a size far
/// below the target's high-water makes it again too ([`SHRINK_REMAKE_RATIO`]):
/// the old target is dropped first, so the two never hold buffers at once,
/// and the new one presents in the same call, so the window is never left
/// without one (on macOS dropping the surface takes its layer off the
/// window). A new target loses no history: its buffers are new (softbuffer's
/// age 0), so its first presents copy the whole frame and damage the whole
/// surface, whatever the painter repainted for it; only a buffer that holds
/// an earlier frame is given just what changed since (#3312).
///
/// Dropping a softbuffer surface on Wayland destroys both its `wl_buffer`s
/// and their pools and unmaps them. The compositor keeps showing what it was
/// last given: "Destroying the wl_buffer after wl_buffer.release does not
/// change the surface contents", and before the release it is allowed too,
/// the storage never being written again (`wl_surface.attach`).
pub(crate) struct Presenter<T> {
    target: Option<T>,
    make: Box<dyn FnMut(u32, u32) -> T>,
    /// The largest area, in pixels, the target has been configured at
    /// (presented or resized to) since it was made: what its buffers hold.
    high_water: u64,
    /// Which frame the surface shows, and the size it was presented at.
    shown: ShownFrame,
    size: (u32, u32),
    /// How long the window draws nothing before the target is dropped;
    /// `None`, never. Only a surface that keeps its contents
    /// ([`ShownFrame::retains`], a Wayland one) is trimmed: elsewhere an
    /// expose has to present again anyway, and on macOS dropping the surface
    /// takes its layer, and the picture, off the window.
    idle_period: Option<Duration>,
    /// When the target last presented.
    last_present: Option<Instant>,
    /// How many presents the target has made: what tells the shell's frame
    /// pacing that a redraw presented ([`Self::presents`], #3317).
    presents: u64,
    /// The target was dropped by an idle trim, and none has been made since.
    trimmed: bool,
    /// An idle trim dropped the target, and [`Self::take_trimmed`] has not
    /// been asked since (#2852). One-shot, wherever the trim ran: at a wake,
    /// or inside a redraw that presented nothing.
    trim_unreported: bool,
    /// A present made the target again after a trim, and
    /// [`Self::take_untrimmed`] has not been asked since (#2852).
    untrimmed: bool,
}

impl<T: PresentTarget> Presenter<T> {
    /// A presentation with no target yet; `make(width, height)` makes one.
    /// `idle_period` as [`Self::idle_period`]; ignored unless `retains`.
    pub(crate) fn new(
        retains: bool,
        idle_period: Option<Duration>,
        make: impl FnMut(u32, u32) -> T + 'static,
    ) -> Self {
        Self {
            target: None,
            make: Box::new(make),
            high_water: 0,
            shown: ShownFrame::new(retains),
            size: (0, 0),
            idle_period: idle_period.filter(|_| retains),
            last_present: None,
            presents: 0,
            trimmed: false,
            trim_unreported: false,
            untrimmed: false,
        }
    }

    /// Present the painter's frame `generation`, unless the surface already
    /// shows it ([`ShownFrame`], #2698). Returns whether it presented.
    /// `log`, when given, says what each recent frame changed ([`Changes`]).
    pub(crate) fn present_frame(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
        generation: u64,
        log: Option<&PixelsLog>,
        now: Instant,
    ) -> bool {
        // A size the surface does not have is always presented: the frame
        // of a resize moved the generation on, so this only guards it.
        if (width, height) != self.size {
            self.shown = ShownFrame::new(self.shown.retains);
        }
        if !self.shown.take(generation) {
            return false;
        }
        let changes = log.map_or(Changes::Unknown, |log| Changes::Frame { generation, log });
        self.present_changes(pixels, width, height, changes, now);
        true
    }

    /// Present `pixels`, whatever the surface shows, making the target first
    /// if there is none.
    pub(crate) fn present_pixels(&mut self, pixels: &[u8], width: u32, height: u32, now: Instant) {
        self.present_changes(pixels, width, height, Changes::Unknown, now);
    }

    /// [`Self::present_pixels`] of a frame that changed `changes`.
    fn present_changes(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
        changes: Changes<'_>,
        now: Instant,
    ) {
        if self.target.is_none() && std::mem::take(&mut self.trimmed) {
            self.untrimmed = true;
        }
        self.drop_if_shrunk(width, height);
        if self.target.is_none() {
            self.target = Some((self.make)(width, height));
            self.high_water = 0;
        }
        self.note_configured(width, height);
        let target = self.target.as_mut().expect("made above");
        // In the commit the present makes: a frame callback asked for after
        // it would wait for the next one.
        target.request_frame_callback();
        target.present(pixels, width, height, changes);
        self.size = (width, height);
        self.last_present = Some(now);
        self.presents += 1;
    }

    /// How many presents the target has made.
    pub(crate) fn presents(&self) -> u64 {
        self.presents
    }

    /// Configure the target at `width` x `height` ahead of a present. With
    /// no target there is nothing to configure: the next present makes one
    /// at its frame's size. A size the shrink rule ([`SHRINK_REMAKE_RATIO`])
    /// remakes the target for is left to that present, which makes the new
    /// target and presents to it at once; resizing the old one first would
    /// configure buffers about to be dropped.
    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        if self.target.is_none() || self.shrunk(width, height) {
            return;
        }
        self.note_configured(width, height);
        if let Some(target) = self.target.as_mut() {
            target.resize(width, height);
        }
    }

    /// Whether the target is to be made again for `width` x `height`: there
    /// is one, and that area is at most `1 / SHRINK_REMAKE_RATIO` of its
    /// high-water.
    fn shrunk(&self, width: u32, height: u32) -> bool {
        self.target.is_some() && area(width, height) * SHRINK_REMAKE_RATIO <= self.high_water
    }

    /// Drop the target if the shrink rule remakes it for `width` x `height`:
    /// before the new one is made, so the two never hold buffers at once.
    fn drop_if_shrunk(&mut self, width: u32, height: u32) {
        if self.shrunk(width, height) {
            self.target = None;
        }
    }

    /// The target is configured at `width` x `height` from now on.
    fn note_configured(&mut self, width: u32, height: u32) {
        self.high_water = self.high_water.max(area(width, height));
    }

    /// How long the window draws nothing before its target is dropped:
    /// `None` when it never is (`IdleTrim::Never`, or a surface that does not
    /// keep its contents).
    pub(crate) fn idle_period(&self) -> Option<Duration> {
        self.idle_period
    }

    /// When the target is dropped if nothing presents before then: `None`
    /// while there is no target, or when none is ever dropped.
    pub(crate) fn idle_deadline(&self) -> Option<Instant> {
        self.target.as_ref()?;
        Some(self.last_present? + self.idle_period?)
    }

    /// Drop the target if the window has presented nothing for its idle
    /// period at `now`. Returns whether it did. What the surface shows is
    /// unchanged.
    pub(crate) fn trim_if_idle(&mut self, now: Instant) -> bool {
        if self.idle_deadline().is_none_or(|deadline| now < deadline) {
            return false;
        }
        self.target = None;
        self.trimmed = true;
        self.trim_unreported = true;
        true
    }

    /// Whether an idle trim dropped the target since the last call: the
    /// window's buffers were given back (#2852).
    pub(crate) fn take_trimmed(&mut self) -> bool {
        std::mem::take(&mut self.trim_unreported)
    }

    /// Whether a present made the target again after an idle trim since the
    /// last call: the window's buffers are allocated again (#2852).
    pub(crate) fn take_untrimmed(&mut self) -> bool {
        std::mem::take(&mut self.untrimmed)
    }

    /// The target, while there is one.
    #[cfg(test)]
    pub(crate) fn target(&self) -> Option<&T> {
        self.target.as_ref()
    }
}

/// A [`Presenter`] and the timer that wakes the event loop at its idle
/// deadline (#2843).
///
/// One timer at a time. A frame presented while it is armed does not touch
/// it: the timer's wake ([`Self::service_idle_trim`]) finds the window drew
/// since, and arms one for the later deadline. So a window that animates
/// pays one wake per idle period, not a timer per frame, and a window that
/// has stopped pays the one at its deadline and then none (a cleared timer
/// wakes nothing, #2832).
pub(crate) struct IdleTrimmed<T> {
    presenter: Presenter<T>,
    /// The armed timer, and the deadline it was armed for.
    timer: Option<(rinch_core::TimeoutHandle, Instant)>,
    timers: TimerOps,
}

/// How [`IdleTrimmed`] arms and clears its timer: `rinch_core`'s timers,
/// or a test's that records them.
#[derive(Clone, Copy)]
pub(crate) struct TimerOps {
    /// Arm a timer `delay_ms` from now whose callback runs nothing.
    pub(crate) set: fn(u32) -> rinch_core::TimeoutHandle,
    pub(crate) clear: fn(rinch_core::TimeoutHandle),
}

impl TimerOps {
    /// `rinch_core::set_timeout` with a no-op callback, and
    /// `rinch_core::clear_timeout`.
    pub(crate) const CORE: Self = Self {
        set: |delay_ms| rinch_core::set_timeout(delay_ms, || {}),
        clear: rinch_core::clear_timeout,
    };
}

impl<T: PresentTarget> IdleTrimmed<T> {
    pub(crate) fn new(presenter: Presenter<T>) -> Self {
        Self::with_timers(presenter, TimerOps::CORE)
    }

    /// [`Self::new`] with `timers` in place of `rinch_core`'s.
    pub(crate) fn with_timers(presenter: Presenter<T>, timers: TimerOps) -> Self {
        Self {
            presenter,
            timer: None,
            timers,
        }
    }

    /// [`Presenter::present_frame`] at `now`, arming the idle timer if it
    /// presented. A redraw that presents nothing (its surface shows the
    /// frame already) is served as a wake ([`Self::service_idle_trim`]):
    /// the timer's own wake can ask for a frame too, and the runtime then
    /// leaves the trim to that frame, which presents nothing.
    pub(crate) fn present_frame(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
        generation: u64,
        log: Option<&PixelsLog>,
        now: Instant,
    ) -> bool {
        let presented = self
            .presenter
            .present_frame(pixels, width, height, generation, log, now);
        if presented {
            self.arm(now);
        } else {
            self.service_idle_trim(now);
        }
        presented
    }

    /// [`Presenter::present_pixels`] at `now`, arming the idle timer.
    pub(crate) fn present_pixels(&mut self, pixels: &[u8], width: u32, height: u32, now: Instant) {
        self.presenter.present_pixels(pixels, width, height, now);
        self.arm(now);
    }

    /// Drop the target if the window has drawn nothing for its idle period
    /// at `now`, and keep a timer armed for the deadline while it has not.
    /// Returns whether it dropped the target. Called at every wake of the
    /// event loop; the timer's is one of them.
    pub(crate) fn service_idle_trim(&mut self, now: Instant) -> bool {
        let trimmed = self.presenter.trim_if_idle(now);
        // After a trim there is no deadline, and the timer is cleared; else
        // a timer that has fired is replaced by one for the deadline the
        // frames since it was armed moved on to.
        self.arm(now);
        trimmed
    }

    /// Arm the timer for the presenter's deadline, unless one is armed
    /// already that has yet to fire: that one wakes first, and its wake arms
    /// the next.
    fn arm(&mut self, now: Instant) {
        if self.timer.is_some_and(|(_, at)| at > now) {
            return;
        }
        // One that has fired is spent (clearing it is a no-op, #2832).
        self.cancel();
        let Some(deadline) = self.presenter.idle_deadline() else {
            return;
        };
        let delay = deadline.saturating_duration_since(now);
        // Rounded up, so the wake finds the deadline passed.
        let delay_ms = u32::try_from(delay.as_micros().div_ceil(1000)).unwrap_or(u32::MAX);
        // The callback runs nothing: its wake is what the runtime serves
        // (`RinchRuntime::proxy_wake_up` calls `service_idle_trim`).
        let timer = (self.timers.set)(delay_ms);
        self.timer = Some((timer, deadline));
    }

    /// [`Presenter::resize`]. Arms nothing: a resize presents nothing.
    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        self.presenter.resize(width, height);
    }

    /// [`Presenter::idle_period`].
    pub(crate) fn idle_period(&self) -> Option<Duration> {
        self.presenter.idle_period()
    }

    /// [`Presenter::take_trimmed`]. Covers the trim served by a redraw that
    /// presented nothing ([`Self::present_frame`]) as well as a wake's.
    pub(crate) fn take_trimmed(&mut self) -> bool {
        self.presenter.take_trimmed()
    }

    /// [`Presenter::take_untrimmed`].
    pub(crate) fn take_untrimmed(&mut self) -> bool {
        self.presenter.take_untrimmed()
    }

    fn cancel(&mut self) {
        if let Some((timer, _)) = self.timer.take() {
            (self.timers.clear)(timer);
        }
    }

    /// The deadline the armed timer wakes at, if one is armed.
    #[cfg(test)]
    pub(crate) fn timer_deadline(&self) -> Option<Instant> {
        self.timer.map(|(_, at)| at)
    }

    pub(crate) fn presenter(&self) -> &Presenter<T> {
        &self.presenter
    }
}

impl<T> Drop for IdleTrimmed<T> {
    fn drop(&mut self) {
        // A hidden or closed window's timer wakes nothing (#2832).
        if let Some((timer, _)) = self.timer.take() {
            (self.timers.clear)(timer);
        }
    }
}

/// Which painted frame a window's surface shows (#2698), by the painter's
/// [`pixels_generation`](crate::app::RinchApp::pixels_generation).
///
/// A software present converts and copies every pixel of the frame, so a
/// redraw that changed none of them and presents anyway pays that copy for
/// nothing. Redraws like that come at a show: winit asks for one at every
/// configure (a layer surface's or a toplevel's, its size changed or not),
/// and an input method enabled for a focused field asks for one; each that
/// lands after the show's first present presented the same pixels again.
///
/// Only a surface that keeps what it was given skips: a Wayland surface
/// shows its last committed buffer until it is given another. An X11
/// window's contents can be lost (an `Expose` is a redraw that has to
/// present), so elsewhere every redraw presents.
#[derive(Debug)]
pub(crate) struct ShownFrame {
    /// Whether the surface keeps its contents between presents.
    retains: bool,
    /// The frame last presented to it, if any.
    shown: Option<u64>,
}

impl ShownFrame {
    /// A new surface, showing nothing yet; `retains` as [`Self::retains`].
    pub(crate) fn new(retains: bool) -> Self {
        Self {
            retains,
            shown: None,
        }
    }

    /// Whether the frame of pixels `generation` is to be presented: not
    /// when the surface keeps its contents and already shows it. When it
    /// is, it is the frame shown from now on.
    pub(crate) fn take(&mut self, generation: u64) -> bool {
        if self.retains && self.shown == Some(generation) {
            return false;
        }
        self.shown = Some(generation);
        true
    }
}

/// The area of a `width` x `height` target, in pixels: a dimension of `0` is
/// configured as `1`, as [`SoftSurface`](super::SoftSurface) does.
fn area(width: u32, height: u32) -> u64 {
    u64::from(width.max(1)) * u64::from(height.max(1))
}

#[cfg(test)]
#[path = "softbuffer_idle_trim_2843_tests.rs"]
mod idle_trim_2843_tests;

#[cfg(test)]
#[path = "softbuffer_shrink_tests.rs"]
mod shrink_tests;
