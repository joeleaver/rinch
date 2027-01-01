//! Window-level facts and acts that work the same on the desktop and in the
//! browser (issue #1770): opening a URL in the system browser, the window's
//! title, its display scale, its size and whether it has focus.
//!
//! The facts are **reactive**: [`scale_factor`], [`window_size`],
//! [`window_physical_size`] and [`window_focused`] read a signal, so a `{|| …}` expression, a [`Memo`] or an
//! [`Effect`] that reads one runs again when it changes — that is how an app
//! subscribes to a resize, a blur or a move to a display with another scale.
//! A value equal to the last one wakes nothing.
//!
//! ```ignore
//! use rinch::prelude::*;
//!
//! #[component]
//! fn status() -> NodeHandle {
//!     rsx! {
//!         p { {|| format!("{:?} at {}x", window_size(), scale_factor())} }
//!         p { {|| if window_focused() { "focused" } else { "in the background" }} }
//!         button { onclick: || { let _ = open_url("https://example.com"); }, "Docs" }
//!     }
//! }
//! ```
//!
//! Where the values come from:
//!
//! - **Desktop**: the current window — published by the runtime at mount and
//!   on every resize, scale change and focus change (`RinchApp`'s
//!   [`set_publishes_window_state`](crate::app::RinchApp::set_publishes_window_state)).
//!   The physical size is the surface's own, as the shell configures it.
//!   The code of a window's document reads that window's facts; code outside
//!   any document reads the main window's. A window hidden to the tray reads
//!   as not focused.
//! - **Web**: the page — `innerWidth`/`innerHeight` (and, for the physical
//!   size, each times `devicePixelRatio`, rounded), `devicePixelRatio` and the
//!   window's own `focus`/`blur`, read by listeners installed on the first read.
//! - **Android**: published by the Android runtime as on the desktop.
//! - **Native embed** (`RinchContext`): nothing publishes — the host owns the
//!   window — so the getters answer their defaults (`1.0`, `(0.0, 0.0)`,
//!   `(0, 0)`, `false`) unless the host's `RinchApp` turns publishing on.
//!   Turning it on publishes the scale, the logical size and the physical
//!   size, the host's own (the size `RinchContext` is given, in physical
//!   pixels); then `resize` publishes the logical and physical sizes, and
//!   `set_scale_factor` the scale, the new logical size and the physical
//!   size, each in one batch. The focus stays the host's to publish.
//!
//! The getters are for the UI thread (they read signals, which belong to the
//! thread): read on another thread they answer that thread's defaults, and
//! say so once per thread in a `tracing` warning. [`set_window_title`] may be
//! called from any thread on the desktop.
//!
//! [`Memo`]: rinch_core::Memo
//! [`Effect`]: rinch_core::Effect
//!
//! # Pointer lock (#2092)
//!
//! `request_pointer_lock` / `request_pointer_lock_on` hide the pointer
//! and keep it in the window, `on_pointer_motion` hears the mouse's raw
//! motion as deltas, `pointer_lock` says reactively whether (and how) the
//! pointer is locked, and `exit_pointer_lock` lets it go. A host that does
//! the grabbing itself (a native embed) installs a `PointerLockHost`.
//!
//! # The composited frame (#2215, desktop GPU)
//!
//! `on_frame_composited` (with the `gpu-renderer` feature, which `gpu`
//! implies) hands the app every frame
//! the window presents, as a GPU texture on the window's device
//! (`CompositedFrame`), for recording or streaming the whole window without a
//! CPU readback.
//!
//! # Zoom
//!
//! [`set_zoom`] / [`zoom()`]: the user's zoom, everything drawn larger or
//! smaller as a browser zooms a page (see `zoom` in the crate source for
//! where it applies).
//!
//! # Window roles (#2659)
//!
//! `window_roles` / `layer_shell_available` say, before any window is
//! opened, whether a window asked for a Wayland layer surface would get one.

use std::cell::Cell;

use rinch_core::Signal;

#[cfg(feature = "gpu-renderer")]
pub use crate::composited_frame::{
    CompositedFrame, FrameAlpha, FrameSubscription, on_frame_composited,
    on_frame_composited_on_presenter,
};

pub use crate::pointer_lock::{
    PointerLockError, PointerLockHost, PointerLockMode, PointerLockTarget, PointerMotion,
    PointerMotionSubscription, dispatch_pointer_motion, exit_pointer_lock, on_pointer_motion,
    pointer_lock, pointer_lock_changed, request_pointer_lock, request_pointer_lock_on,
    set_pointer_lock_host,
};
pub use crate::window_roles::{WindowRoles, layer_shell_available, window_roles};
pub use crate::zoom::{ZOOM_MAX, ZOOM_MIN, set_zoom, zoom};

mod open_url;
mod presentation;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod native;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use native as platform;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web as platform;

pub use open_url::{OpenUrlError, open_url};
#[cfg(all(test, feature = "windowing"))]
pub(crate) use presentation::VSYNC_TEST_LOCK;
#[cfg(feature = "gpu-renderer")]
pub(crate) use presentation::vsync_requested;
#[cfg(all(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "windowing"
))]
use presentation::{PACING, VSYNC_OFF};
#[cfg(all(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "windowing"
))]
pub(crate) use presentation::{PacingOutcomes, clear_pacing, publish_pacing};
pub use presentation::{Presentation, presentation, set_vsync, vsync};

/// Set the title of the current window: the main window's title bar (and
/// taskbar entry) on the desktop, `document.title` on the web. Replaces the
/// title given at startup (`App::title`), and is kept when a window hidden to
/// the tray is shown again.
///
/// On the desktop it may be called from any thread and is applied on the event
/// loop's next turn (before the loop starts: when the window is created). The
/// title is stored, not queued: with no desktop window to apply it to (an embed
/// host, which owns its window and its title) it only replaces the stored
/// one. A no-op on Android.
pub fn set_window_title(title: &str) {
    platform::set_window_title(title);
}

/// The current window's display scale — physical pixels per logical (CSS)
/// pixel: `2.0` on a typical HiDPI display, the page's `devicePixelRatio` on
/// the web (browser zoom included). On the desktop it includes the app's
/// [`zoom`] too: the scale the document is drawn at, the display's times the
/// zoom (from the event loop's turn after [`set_zoom`], when the windows
/// apply it). Reactive: a reader re-runs when the window
/// moves to a display with another scale or the scale is changed.
///
/// `1.0` until something publishes it (see the [module docs](self)).
pub fn scale_factor() -> f64 {
    signals().scale.get()
}

/// The current window's content-area size in logical (CSS) pixels, `(width,
/// height)` — the viewport the document is laid out in. Reactive: a reader
/// re-runs when the window is resized.
///
/// `(0.0, 0.0)` until something publishes it (see the [module docs](self)).
/// On the desktop, [`current_window_size`](crate::windows::current_window_size)
/// answers the same size from any thread, without subscribing.
pub fn window_size() -> (f64, f64) {
    signals().size.get()
}

/// The current window's surface size in physical (device) pixels, `(width,
/// height)`: the size of the buffer the window is drawn into, for code that
/// makes pixels to be shown at exactly one per device pixel (a picture
/// scaled in advance to cover the window). Reactive: a reader re-runs when
/// the surface is resized, which a move to a display with another scale also
/// does.
///
/// It is the surface's own size, not [`window_size`] times [`scale_factor`]
/// recomputed: at a fractional scale the two can differ by a pixel, and only
/// this one is the buffer's.
///
/// - **Desktop**: the size winit reports for the window's surface
///   (`surface_size`), published when the window is created and on each
///   resize: the size the GPU renderer configures its swapchain at and the
///   size of the software renderer's buffer.
/// - **Web**: there is no buffer of rinch's (the browser draws the page), so
///   it is `innerWidth` and `innerHeight` each times `devicePixelRatio`,
///   rounded.
/// - **Android**: the native window's size.
/// - **Native embed** (`RinchContext`): the host's size, as it gives it
///   to `RinchContext::new` and `resize`, once the host turns publishing on.
///
/// `(0, 0)` until something publishes it (see the [module docs](self)). A
/// surface of no size, a minimized window's on some platforms, is reported
/// as `(1, 1)`: the smallest the renderers configure.
pub fn window_physical_size() -> (u32, u32) {
    signals().physical.get()
}

/// The parts of a window its system draws over, or cuts away, in logical (CSS)
/// pixels in from each edge ([`safe_area_insets`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SafeAreaInsets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl SafeAreaInsets {
    /// What is left of these with the keyboard over `keyboard` pixels of the
    /// bottom edge: the strip it covers is no longer the app's to keep clear.
    #[cfg_attr(not(feature = "windowing"), allow(dead_code))]
    pub(crate) fn above_keyboard(self, keyboard: f64) -> Self {
        Self {
            bottom: (self.bottom - keyboard).max(0.0),
            ..self
        }
    }
}

/// How far in from each edge of the current window its content is clear of
/// what the system puts there: on iOS the status bar, the notch or Dynamic
/// Island, the rounded corners and the home indicator. The document still
/// covers the whole window; pad what must stay visible and tappable by these.
/// Reactive: a reader re-runs when they change, which rotating a phone does.
/// While the on-screen keyboard is up `bottom` is what it leaves of the strip,
/// zero as a rule ([`keyboard_inset`]).
///
/// - **Desktop and iOS**: what winit reports for the window
///   (`Window::safe_area`), all zero for an ordinary desktop window.
/// - **Web**: zero; a page reads CSS's own `env(safe-area-inset-top)`.
/// - **Android**: zero; `rinch_android::display::safe_area_insets` answers.
/// - **Native embed** (`RinchContext`): zero, the host knows its own.
pub fn safe_area_insets() -> SafeAreaInsets {
    signals().safe_area.get()
}

/// How much of the current window's bottom edge the on-screen keyboard covers,
/// in logical (CSS) pixels; zero while it is down. Reactive: a reader re-runs
/// as the keyboard comes, changes its height and goes.
///
/// The document keeps its size under the keyboard. rinch scrolls the focused
/// field clear of it by itself; pad by this what must stay in sight besides,
/// a bar at the bottom or a list of results:
///
/// ```ignore
/// div { style: {|| format!("padding-bottom: {}px", keyboard_inset())}, {rows} }
/// ```
///
/// It is measured from the window's edge, so it takes in the home indicator's
/// strip; [`safe_area_insets`]' `bottom` is less by it meanwhile, and the two
/// added up count nothing twice.
///
/// - **iOS**: where UIKit says the keyboard is going, as it starts to move.
///   Zero with a hardware keyboard, and with a keyboard floating on an iPad.
/// - **Desktop and web**: zero.
/// - **Android**: zero; `rinch_android::display::ime_inset` answers.
/// - **Native embed** (`RinchContext`): zero, the host knows its own.
pub fn keyboard_inset() -> f64 {
    signals().keyboard.get()
}

/// Whether the current window has the keyboard focus of the system — `false`
/// once the user switches to another window or tab. Reactive: a reader re-runs
/// on every focus change, which is how an app hears that the window lost focus
/// (to pause, to save).
///
/// This is the window's focus, not an element's: moving focus between fields
/// inside the window does not change it.
pub fn window_focused() -> bool {
    signals().focused.get()
}

#[derive(Clone, Copy)]
struct WindowSignals {
    scale: Signal<f64>,
    size: Signal<(f64, f64)>,
    physical: Signal<(u32, u32)>,
    focused: Signal<bool>,
    safe_area: Signal<SafeAreaInsets>,
    keyboard: Signal<f64>,
}

thread_local! {
    static SIGNALS: Cell<Option<WindowSignals>> = const { Cell::new(None) };
    /// The facts of the desktop runtime's other windows (#2416), by their
    /// document's key: what the code of that document reads. Each window's
    /// signals are owned by a scope of their own, disposed when the window
    /// goes ([`forget_window`]).
    static WINDOWS: std::cell::RefCell<Vec<(u64, WindowSignals, rinch_core::Scope)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The signals the code running now reads: its own window's, when it is the
/// code of a window that publishes facts of its own (a desktop window other
/// than the main one, #2416), and the thread's otherwise.
fn signals() -> WindowSignals {
    if let Some(doc) = rinch_core::current_dispatching_doc()
        && let Some(s) = WINDOWS.with(|w| w.borrow().iter().find(|e| e.0 == doc).map(|e| e.1))
    {
        return s;
    }
    thread_signals()
}

/// The thread's window signals, made on first use. They belong to no scope
/// (`unowned`): they live as long as the thread, whichever component first
/// asked.
fn thread_signals() -> WindowSignals {
    if let Some(s) = SIGNALS.with(Cell::get) {
        return s;
    }
    if !rinch_core::is_main_thread() {
        tracing::warn!(
            "rinch::window was read off the UI thread: the window facts belong to the \
             UI thread, so this thread sees its own defaults"
        );
    }
    let initial = platform::initial_state();
    let s = rinch_core::unowned(|| WindowSignals {
        scale: Signal::new(initial.scale),
        size: Signal::new(initial.size),
        physical: Signal::new(initial.physical),
        focused: Signal::new(initial.focused),
        safe_area: Signal::new(SafeAreaInsets::default()),
        keyboard: Signal::new(0.0),
    });
    SIGNALS.with(|c| c.set(Some(s)));
    platform::watch();
    s
}

// Unused only in a native build with no runtime to publish (no `desktop`,
// `android` or `embed`): nothing there has a window.
#[cfg_attr(
    not(any(
        feature = "windowing",
        feature = "android",
        feature = "embed",
        all(target_arch = "wasm32", target_os = "unknown")
    )),
    allow(dead_code)
)]
/// A window state to publish; `None` fields are left as they are.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct WindowFacts {
    pub scale: Option<f64>,
    pub size: Option<(f64, f64)>,
    /// The surface's size in physical pixels ([`window_physical_size`]).
    pub physical_size: Option<(u32, u32)>,
    pub focused: Option<bool>,
    /// What the system covers of the window ([`safe_area_insets`]).
    pub safe_area: Option<SafeAreaInsets>,
    /// What the on-screen keyboard covers of it ([`keyboard_inset`]).
    pub keyboard: Option<f64>,
}

// Unused only in a native build with no runtime to publish (no `desktop`,
// `android` or `embed`): nothing there has a window.
#[cfg_attr(
    not(any(
        feature = "windowing",
        feature = "android",
        feature = "embed",
        all(target_arch = "wasm32", target_os = "unknown")
    )),
    allow(dead_code)
)]
/// Write `state` into the thread's window signals, as one batch: readers of
/// several of them run once. Equal values wake nothing.
pub(crate) fn publish(state: WindowFacts) {
    write(thread_signals(), state);
}

// Used by the desktop runtime's other windows only.
#[cfg_attr(not(feature = "windowing"), allow(dead_code))]
/// Write `state` into the signals of the window whose document is `doc`,
/// made on its first publish (#2416): what that document's code reads.
pub(crate) fn publish_for_window(doc: u64, state: WindowFacts) {
    let existing = WINDOWS.with(|w| w.borrow().iter().find(|e| e.0 == doc).map(|e| e.1));
    let s = existing.unwrap_or_else(|| {
        let initial = platform::initial_state();
        let scope = rinch_core::Scope::new();
        let s = scope.run(|| WindowSignals {
            scale: Signal::new(initial.scale),
            size: Signal::new(initial.size),
            physical: Signal::new(initial.physical),
            focused: Signal::new(initial.focused),
            safe_area: Signal::new(SafeAreaInsets::default()),
            keyboard: Signal::new(0.0),
        });
        WINDOWS.with(|w| w.borrow_mut().push((doc, s, scope)));
        s
    });
    write(s, state);
}

/// Whether facts of its own are kept for the window whose document is
/// `doc`: for the harness's test that a closed window's are gone.
#[cfg(all(test, feature = "testing", feature = "windowing"))]
pub(crate) fn window_facts_kept(doc: u64) -> bool {
    WINDOWS.with(|w| w.borrow().iter().any(|e| e.0 == doc))
}

// Used by the desktop runtime's other windows only.
#[cfg_attr(not(feature = "windowing"), allow(dead_code))]
/// Drop the signals of the window whose document is `doc`: it is gone.
pub(crate) fn forget_window(doc: u64) {
    let gone = WINDOWS.with(|w| {
        let mut w = w.borrow_mut();
        w.iter().position(|e| e.0 == doc).map(|i| w.remove(i))
    });
    // Disposed outside the borrow: a disposal can run code that reads here.
    if let Some((_, _, scope)) = gone {
        scope.dispose();
    }
}

fn write(s: WindowSignals, state: WindowFacts) {
    rinch_core::batch(|| {
        if let Some(scale) = state.scale {
            s.scale.set_if_changed(scale);
        }
        if let Some(size) = state.size {
            s.size.set_if_changed(size);
        }
        if let Some(physical) = state.physical_size {
            s.physical.set_if_changed(physical);
        }
        if let Some(focused) = state.focused {
            s.focused.set_if_changed(focused);
        }
        if let Some(insets) = state.safe_area {
            s.safe_area.set_if_changed(insets);
        }
        if let Some(inset) = state.keyboard {
            s.keyboard.set_if_changed(inset);
        }
    });
}

struct Initial {
    scale: f64,
    size: (f64, f64),
    physical: (u32, u32),
    focused: bool,
}

/// The titles [`set_window_title`] stored on the desktop (#1770), each with
/// the document whose code set it (`None` from outside any, #2416): taken by
/// the shell's window for that document when it is created and on each
/// `ApplyWindowTitle`. One per document, the last set.
#[cfg(all(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "windowing"
))]
static STORED_TITLE: std::sync::Mutex<Vec<(Option<u64>, String)>> =
    std::sync::Mutex::new(Vec::new());

/// Take the last title [`set_window_title`] stored by a document `owns`
/// answers true for (`None`: code outside any document), and forget every
/// such title.
#[cfg(all(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "windowing"
))]
pub(crate) fn take_stored_title(owns: impl Fn(Option<u64>) -> bool) -> Option<String> {
    let mut stored = STORED_TITLE.lock().unwrap_or_else(|e| e.into_inner());
    let title = stored
        .iter()
        .rev()
        .find(|(doc, _)| owns(*doc))
        .map(|(_, t)| t.clone());
    stored.retain(|(doc, _)| !owns(*doc));
    title
}

#[cfg(test)]
mod tests;
