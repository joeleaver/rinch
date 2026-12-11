//! The app's animation-rate policy: an optional cap on how often CSS
//! animations and transitions draw (#3329), and whether they keep running in
//! a window that cannot be seen (#3328).
//!
//! Both belong to the UI thread and apply to every window (and every
//! embedded `RinchContext`) on it, read on each turn of the event loop, so a
//! change takes effect on the next turn. [`App::max_animation_rate`] and
//! [`App::animate_while_hidden`] set them at start; the functions here change
//! them while the app runs (a battery-saver mode, say).
//!
//! rinch-web does not apply either: the browser runs CSS animations itself,
//! and already throttles a hidden tab.
//!
//! [`App::max_animation_rate`]: crate::App::max_animation_rate
//! [`App::animate_while_hidden`]: crate::App::animate_while_hidden

use std::cell::Cell;

thread_local! {
    /// The cap, in frames a second; `None` draws every changed frame.
    static MAX_RATE: Cell<Option<f64>> = const { Cell::new(None) };
    /// Whether a window that cannot be seen keeps ticking its animations.
    static WHILE_HIDDEN: Cell<bool> = const { Cell::new(false) };
}

/// Draw CSS animations and transitions at most `hz` times a second, or with
/// `None` (the default) every time their output changes, as Chrome does.
///
/// With a cap, a turn of the event loop ticks the animation clock only when
/// `1 / hz` has passed since the last turn whose tick drew something; the
/// turns between leave the frame on screen as it is, and the loop sleeps
/// until the next frame is allowed rather than waking at the display's rate.
/// It is a ceiling, not a rate: an animation that changes less often (one
/// moving a fraction of a pixel a second, #3318) still draws only when it
/// changes. The end of an animation's run and of a transition are never
/// held back: the tick that writes a fill, or hands back the cascaded
/// value, happens on time.
///
/// For an app that sits open in the background (a dashboard, a monitor) or a
/// battery-saver mode, at the cost of smoothness: a spinner capped at 20
/// draws 20 frames a second whatever the display's rate.
///
/// `hz` must be a positive, finite number; anything else turns the cap off.
/// Call it on the UI thread; from another thread it is ignored, with a
/// `tracing` warning. Not applied on the web, where the browser runs the
/// animations.
pub fn set_max_animation_rate(hz: Option<f64>) {
    if !rinch_core::is_main_thread() {
        tracing::warn!("rinch::set_max_animation_rate was called off the UI thread; ignored");
        return;
    }
    MAX_RATE.set(hz.filter(|hz| hz.is_finite() && *hz > 0.0));
}

/// The cap set with [`set_max_animation_rate`], in frames a second; `None`
/// when there is none.
pub fn max_animation_rate() -> Option<f64> {
    MAX_RATE.get()
}

/// The shortest time between two animation frames under the cap, in
/// milliseconds on the animation clock.
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub(crate) fn min_frame_interval_ms() -> Option<f64> {
    MAX_RATE.get().map(|hz| 1000.0 / hz)
}

/// Keep ticking CSS animations and transitions in a window that cannot be
/// seen (`true`), or stop until it is shown again (`false`, the default).
///
/// A window that is minimized, fully covered, on another workspace or hidden
/// by the app (`WindowHandle::hide`) does not tick its animation clock and
/// does not wake the event loop for it. The clock is not paused: as in
/// Chrome, where a hidden tab's animations run on its document timeline
/// without drawing, the time spent hidden still passes, so an animation is
/// where it would have been when the window is shown again, and one that
/// ended while it was hidden has its end (its fill, or the cascaded values
/// back) applied in the first frame. Turn this on only for an app that reads
/// an animation's progress, or waits for its end, while it cannot be seen.
///
/// Which systems say a window cannot be seen: Wayland (a compositor that
/// sends `xdg_toplevel`'s `suspended` state: minimized, another workspace,
/// fully covered), X11 (minimized; fully covered without a compositor),
/// Windows (minimized), macOS (its occlusion state), Android (the app in the
/// background), and an embedding host that calls
/// `RinchContext::set_occluded`.
///
/// Call it on the UI thread; from another thread it is ignored, with a
/// `tracing` warning.
pub fn set_animate_while_hidden(on: bool) {
    if !rinch_core::is_main_thread() {
        tracing::warn!("rinch::set_animate_while_hidden was called off the UI thread; ignored");
        return;
    }
    WHILE_HIDDEN.set(on);
}

/// Whether animations keep running in a window that cannot be seen (see
/// [`set_animate_while_hidden`]).
pub fn animate_while_hidden() -> bool {
    WHILE_HIDDEN.get()
}

/// The policy an [`App`](crate::App) starts with
/// ([`App::max_animation_rate`](crate::App::max_animation_rate),
/// [`App::animate_while_hidden`](crate::App::animate_while_hidden)), applied
/// when it runs.
#[cfg(any(feature = "windowing", feature = "android"))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct AnimationSettings {
    pub(crate) max_rate: Option<f64>,
    pub(crate) while_hidden: bool,
}

#[cfg(any(feature = "windowing", feature = "android"))]
impl AnimationSettings {
    /// Install it for the UI thread.
    pub(crate) fn apply(self) {
        set_max_animation_rate(self.max_rate);
        set_animate_while_hidden(self.while_hidden);
    }
}
