//! Whether the app asked for its windows to be presented by threads of their
//! own ([`App::presenter_thread`](crate::App::presenter_thread), #3894).

use std::sync::atomic::{AtomicBool, Ordering};

static WANTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_presenter_threads(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
}

/// Asked for by the app, for the windows that can have one.
pub(crate) fn presenter_threads_wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

/// Why a window of an app that asked is presented on the event loop's thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InLine {
    Software,
    /// winit commits a layer surface itself, whenever the compositor
    /// configures it, which cannot be ordered against another thread's present.
    #[cfg_attr(not(feature = "gpu-renderer"), allow(dead_code))]
    LayerSurface,
}

/// Say, once for each reason, that a window has no presenter thread.
pub(crate) fn note_in_line(why: InLine) {
    static SAID: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
    let (said, reason) = match why {
        InLine::Software => (&SAID[0], "the software renderer has none"),
        InLine::LayerSurface => (&SAID[1], "a layer-shell window is presented in line"),
    };
    if !said.swap(true, Ordering::Relaxed) {
        tracing::warn!("rinch: App::presenter_thread changes nothing for a window: {reason}");
    }
}
