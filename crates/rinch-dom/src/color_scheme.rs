//! `prefers-color-scheme` and the colour scheme `light-dark()` and the system
//! colours resolve in (#3277).
//!
//! Stylo's servo `Device` carries the preferred colour scheme itself: it
//! answers `@media (prefers-color-scheme: …)` from it, and, for an element
//! whose `color-scheme` allows both schemes (`light dark`), picks the arm of
//! `light-dark()` and the palette of the system colours (`Canvas`,
//! `CanvasText`, `Field`, …) by it. Until #3277 every document's Device was
//! built with `Light`, so none of that ever saw a dark preference.
//!
//! The scheme a new document starts with is the process's
//! ([`prefers_dark_color_scheme`]); rinch's shell sets it from the desktop's
//! setting or the app's override (`rinch::color_scheme`) and applies a change
//! to every open document (`RinchDocument::set_prefers_dark_color_scheme`).
//!
//! **`color-scheme: normal` stays light.** Servo's Device answers "use the
//! preference" for an element whose `color-scheme` names neither scheme,
//! where Chrome treats `normal` as light only. So the UA stylesheet declares
//! `:root { color-scheme: light }`: a page that never names a scheme paints
//! its `light-dark()` and system colours light under a dark preference, as
//! in Chrome, and one that declares `color-scheme: light dark` (or `dark`)
//! follows it. The media query itself answers the preference either way, as
//! it does in every browser.

use std::sync::atomic::{AtomicBool, Ordering};

static DARK: AtomicBool = AtomicBool::new(false);

/// Set the process's preferred colour scheme (`true` for dark): what a
/// document created from now on starts with, and what rinch's shell applies
/// to the open ones.
pub fn set_prefers_dark_color_scheme(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

/// Whether the process prefers the dark colour scheme (`false`, light, until
/// set).
pub fn prefers_dark_color_scheme() -> bool {
    DARK.load(Ordering::Relaxed)
}
