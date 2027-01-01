//! The preferred colour scheme: the desktop's light/dark setting, the app's
//! override, and the reactive getter (#3277).
//!
//! The scheme the app uses is the app's override ([`set_color_scheme`],
//! [`App::color_scheme`](crate::app_builder::App::color_scheme)) where it
//! gives one, else the system's setting, else light. It drives:
//!
//! - **`@media (prefers-color-scheme)`** and, where an element's
//!   `color-scheme` allows both schemes, `light-dark()` and the system colours
//!   (`rinch_dom::color_scheme`). Every open window adopts a change on its next
//!   frame (`App::adopt_color_scheme`). The browser does this itself on the web.
//! - **The theme**, when its
//!   [`follow_color_scheme`](rinch_core::element::ThemeProviderProps::follow_color_scheme)
//!   is on: it is generated again, dark or light, on each change.
//! - **[`color_scheme`](color_scheme())**, reactive, for the app's own code.
//!
//! The system's setting, read at start and followed while the app runs:
//!
//! - **Linux and the BSDs**: the XDG desktop portal's `org.freedesktop.appearance`
//!   `color-scheme` (`org.freedesktop.portal.Settings`, its `ReadOne` or `Read`
//!   and the `SettingChanged` signal), which GNOME and KDE Plasma publish. A
//!   thread of its own listens for the life of the process; the first answer
//!   is waited for (at most `portal::FIRST_READ_WAIT`) before the first window,
//!   so a dark desktop's app does not open light.
//! - **macOS, Windows**: winit's system theme when the event loop starts, and
//!   its `ThemeChanged` window event.
//! - **Android**: the configuration's night mode, at the window and on each
//!   configuration change.
//! - **The web**: `matchMedia("(prefers-color-scheme: dark)")` and its
//!   `change` event, from the first read.
//!
//! A host rinch does not run (an engine embedding a
//! [`RinchContext`](crate::embed::RinchContext)) tells rinch the system's
//! scheme with [`set_system_color_scheme`].

use std::sync::atomic::{AtomicU8, Ordering};

use rinch_core::Signal;

#[cfg(all(feature = "windowing", freedesktop))]
pub(crate) mod portal;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;

/// A colour scheme: light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorScheme {
    /// Dark text on a light background.
    Light,
    /// Light text on a dark background.
    Dark,
}

impl ColorScheme {
    /// Whether this is [`ColorScheme::Dark`].
    pub fn is_dark(self) -> bool {
        self == ColorScheme::Dark
    }
}

const UNSET: u8 = 0;
const LIGHT: u8 = 1;
const DARK: u8 = 2;

static OVERRIDE: AtomicU8 = AtomicU8::new(UNSET);
static SYSTEM: AtomicU8 = AtomicU8::new(UNSET);

fn encode(v: Option<ColorScheme>) -> u8 {
    match v {
        None => UNSET,
        Some(ColorScheme::Light) => LIGHT,
        Some(ColorScheme::Dark) => DARK,
    }
}

fn decode(v: u8) -> Option<ColorScheme> {
    match v {
        LIGHT => Some(ColorScheme::Light),
        DARK => Some(ColorScheme::Dark),
        _ => None,
    }
}

thread_local! {
    /// Bumped on the main thread whenever the effective scheme may have
    /// changed, so [`color_scheme`](color_scheme()) can be read reactively.
    static CHANGED: Signal<u64> = Signal::new(0).leak();
}

/// The scheme an override and the system's setting give: the override wins,
/// and neither means light, as in Chrome.
pub(crate) fn effective_of(
    override_: Option<ColorScheme>,
    system: Option<ColorScheme>,
) -> ColorScheme {
    override_.or(system).unwrap_or(ColorScheme::Light)
}

/// The effective scheme, untracked.
pub(crate) fn current() -> ColorScheme {
    #[cfg(test)]
    if let Some(scheme) = this_thread::get() {
        return scheme;
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    web::ensure_watching();
    effective_of(
        color_scheme_override(),
        decode(SYSTEM.load(Ordering::Relaxed)),
    )
}

/// The colour scheme the app uses now: the override, else the system's
/// setting, else light. Reactive: an effect or a `{|| …}` closure that reads it
/// runs again when it changes.
///
/// ```ignore
/// let label = || match rinch::color_scheme() {
///     ColorScheme::Dark => "dark",
///     ColorScheme::Light => "light",
/// };
/// ```
pub fn color_scheme() -> ColorScheme {
    CHANGED.with(|s| s.get());
    current()
}

/// Force the colour scheme (`Some`), or follow the system again (`None`, the
/// default). [`App::color_scheme`](crate::app_builder::App::color_scheme) sets
/// it before the first window; calling it later restyles every open window,
/// and regenerates a theme that follows the scheme, on the next frame.
pub fn set_color_scheme(value: Option<ColorScheme>) {
    let old = OVERRIDE.swap(encode(value), Ordering::Relaxed);
    if old != encode(value) {
        publish();
    }
}

/// The app's override, if it set one.
pub fn color_scheme_override() -> Option<ColorScheme> {
    decode(OVERRIDE.load(Ordering::Relaxed))
}

/// The system's setting as last read: `None` before the first read, where it
/// cannot be read, and where the system states no preference.
pub fn system_color_scheme() -> Option<ColorScheme> {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    web::ensure_watching();
    decode(SYSTEM.load(Ordering::Relaxed))
}

/// Tell rinch the system's colour scheme (`None`: no preference).
///
/// rinch's own readers call this on every change they see, so an app run by
/// rinch's shell never needs it. It is for a host rinch does not run — an
/// engine embedding a [`RinchContext`](crate::embed::RinchContext) that knows
/// the platform's setting — and for tests, which must not depend on the
/// desktop they run on. Callable from any thread; what follows the scheme
/// updates on each interface thread, at its next drain.
pub fn set_system_color_scheme(value: Option<ColorScheme>) {
    if store_system(value) {
        publish();
    }
}

/// Store the system's scheme; whether it changed.
fn store_system(value: Option<ColorScheme>) -> bool {
    SYSTEM.swap(encode(value), Ordering::Relaxed) != encode(value)
}

/// [`set_system_color_scheme`] from an interface thread, applied to it before
/// this returns rather than on its next drain (the others' as ever): the
/// event-loop start reads the system's scheme just before the first window is
/// made, which must open in it.
#[cfg_attr(
    not(any(
        feature = "windowing",
        all(target_arch = "wasm32", target_os = "unknown")
    )),
    allow(dead_code)
)]
#[doc(hidden)]
pub fn set_system_color_scheme_here(value: Option<ColorScheme>) {
    if store_system(value) {
        hand_to_documents();
        changed_on_this_thread();
        rinch_core::HostThread::run_on_others(changed_on_this_thread);
    }
}

/// Hand the effective scheme to rinch-dom: what a new document starts from,
/// and what every window's frame compares its own document against.
fn hand_to_documents() {
    #[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
    rinch_dom::color_scheme::set_prefers_dark_color_scheme(current().is_dark());
}

/// Publish a change made on any thread: rinch-dom at once, the reactive getter
/// and a following theme on each interface thread, with a wake of it.
fn publish() {
    hand_to_documents();
    rinch_core::HostThread::run_on_all(changed_on_this_thread);
}

/// Tell the reactive getter, and regenerate a theme that follows the scheme.
fn changed_on_this_thread() {
    CHANGED.with(|s| s.update(|n| *n += 1));
    #[cfg(feature = "theme")]
    crate::theme_css::follow_color_scheme();
}

/// Start reading the system's scheme, and following it, where rinch reads it
/// off the main loop (the desktop portal on Linux and the BSDs). Called when the app starts.
#[cfg(feature = "windowing")]
pub(crate) fn start_following_os() {
    #[cfg(freedesktop)]
    portal::start();
}

/// The system's appearance on iOS, which winit does not report there: no
/// theme, and no event when it changes. The shell asks on every turn of its
/// loop (`about_to_wait`), and changing the appearance runs one. `None` off
/// the main thread, or if UIKit does not say.
#[cfg(all(feature = "windowing", target_os = "ios"))]
pub(crate) fn ios_system() -> Option<ColorScheme> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};

    objc2::MainThreadMarker::new()?;
    // SAFETY: on the main thread, as `UIScreen` asks; each selector takes
    // nothing and returns what is declared here, and a nil receiver gives 0.
    let style: isize = unsafe {
        let screen: *mut AnyObject = msg_send![class!(UIScreen), mainScreen];
        let traits: *mut AnyObject = msg_send![screen, traitCollection];
        if traits.is_null() {
            return None;
        }
        msg_send![traits, userInterfaceStyle]
    };
    // `UIUserInterfaceStyle`: unspecified 0, light 1, dark 2.
    match style {
        1 => Some(ColorScheme::Light),
        2 => Some(ColorScheme::Dark),
        _ => None,
    }
}

/// A winit theme as a scheme.
#[cfg(feature = "windowing")]
pub(crate) fn from_winit(theme: winit::window::Theme) -> ColorScheme {
    match theme {
        winit::window::Theme::Light => ColorScheme::Light,
        winit::window::Theme::Dark => ColorScheme::Dark,
    }
}

/// A scheme for the windows of one test thread alone, ahead of the
/// process-wide one: the process's scheme is shared by every test in the
/// binary, and a change of it would restyle the windows of the tests running
/// beside the one that made it. A unit test that needs a change of scheme
/// (the frame counters of #3430) sets this instead.
#[cfg(test)]
pub(crate) mod this_thread {
    use super::ColorScheme;
    use std::cell::Cell;

    thread_local! {
        static SCHEME: Cell<Option<ColorScheme>> = const { Cell::new(None) };
    }

    pub(super) fn get() -> Option<ColorScheme> {
        SCHEME.with(Cell::get)
    }

    /// Answer `scheme` on this thread until the guard goes. Its one user,
    /// the following-theme frame test, needs the `theme` feature and the
    /// software shell.
    #[cfg(all(feature = "theme", software_shell))]
    pub(crate) fn set(scheme: ColorScheme) -> Guard {
        SCHEME.with(|s| s.set(Some(scheme)));
        Guard
    }

    /// Back to the process's scheme when dropped, a panic's unwinding
    /// included.
    #[cfg(all(feature = "theme", software_shell))]
    pub(crate) struct Guard;

    #[cfg(all(feature = "theme", software_shell))]
    impl Drop for Guard {
        fn drop(&mut self) {
            SCHEME.with(|s| s.set(None));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_wins_and_neither_means_light() {
        use ColorScheme::{Dark, Light};
        assert_eq!(effective_of(None, None), Light);
        assert_eq!(effective_of(None, Some(Dark)), Dark);
        assert_eq!(effective_of(Some(Light), Some(Dark)), Light);
        assert_eq!(effective_of(Some(Dark), Some(Light)), Dark);
        assert_eq!(effective_of(Some(Dark), None), Dark);
    }

    #[test]
    fn the_encoding_round_trips() {
        for v in [None, Some(ColorScheme::Light), Some(ColorScheme::Dark)] {
            assert_eq!(decode(encode(v)), v);
        }
    }
}
