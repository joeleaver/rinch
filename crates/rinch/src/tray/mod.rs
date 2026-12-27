//! System tray icon support.
//!
//! On Linux, uses `ksni` (StatusNotifierItem D-Bus protocol). On other
//! platforms, uses the `tray-icon` crate with push-based event delivery (no
//! polling thread).
//!
//! Uses the unified `Menu` / `MenuItem`
//! types shared with native window menus, checkbox and radio items included.
//! Menu callbacks are dispatched to the main thread.
//!
//! Everything about a built tray can change while it runs (issue #1520): its
//! icon ([`TrayIcon::set_icon`]), its tooltip ([`TrayIcon::set_tooltip`]) and
//! its whole menu ([`TrayIcon::set_menu`]); a checkbox or radio item's mark
//! follows the signal it was built with. What a primary click on the icon does
//! is [`TrayIconBuilder::on_activate`]'s, and shows the window by default.
//!
//! An icon needs somewhere to be shown, and that can come and go while the app
//! runs: [`TrayIcon::available`] says whether it has it (issue #3114).
//!
//! # Example
//!
//! ```ignore
//! use rinch::tray::{TrayIconBuilder, TrayIconImage};
//! use rinch::menu::{Menu, MenuItem};
//!
//! let muted = Signal::new(false);
//! let menu = Menu::new()
//!     .item(MenuItem::checkbox("Mute", muted))
//!     .item(MenuItem::new("Show Window").on_click(show_current_window))
//!     .separator()
//!     .item(MenuItem::new("Quit").on_click(close_current_window));
//!
//! let busy = TrayIconImage::from_png(include_bytes!("busy.png"))?;
//! let tray = TrayIconBuilder::new()
//!     .with_tooltip("My App")
//!     .with_icon_png(include_bytes!("icon.png"))?
//!     .with_menu(menu)
//!     .on_activate(move || muted.update(|m| *m = !*m))
//!     .build()?;
//!
//! // Later, from any main-thread code:
//! tray.set_icon(&busy)?;
//! tray.set_tooltip("Working…")?;
//! ```

mod activate;
mod availability;
#[cfg(freedesktop)]
mod bounded;
mod builder;
#[cfg(any(not(freedesktop), test))]
mod host;
mod icon;
mod image;
#[cfg(freedesktop)]
mod item;
#[cfg(freedesktop)]
mod menu;
#[cfg(not(freedesktop))]
mod native;
#[cfg(any(not(freedesktop), test))]
mod reentry;
#[cfg(freedesktop)]
mod runtime;
#[cfg(freedesktop)]
mod service;
#[cfg(all(test, freedesktop))]
mod tests;
#[cfg(freedesktop)]
mod token;
#[cfg(freedesktop)]
mod update;

pub use builder::TrayIconBuilder;
pub use icon::TrayIcon;
pub use image::TrayIconImage;
#[cfg(freedesktop)]
pub(crate) use token::set_event_loop_on_wayland;

/// Error type for tray operations.
///
/// Non-exhaustive since #2474 added [`NoHost`](TrayError::NoHost): match it
/// with a `_` arm.
#[derive(Debug)]
#[non_exhaustive]
pub enum TrayError {
    /// Failed to create tray icon.
    CreateFailed(String),
    /// No tray host is running (Linux: nothing owns the
    /// `org.kde.StatusNotifierWatcher` name, or no StatusNotifierHost is
    /// registered with it). Returned only by a builder told
    /// [`wait_for_host(false)`](TrayIconBuilder::wait_for_host); by default
    /// the build succeeds and the icon appears when a host starts (#2474).
    NoHost(String),
    /// Failed to load icon.
    IconLoadFailed(String),
    /// Menu error.
    MenuError(String),
}

impl std::fmt::Display for TrayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrayError::CreateFailed(msg) => write!(f, "failed to create tray icon: {}", msg),
            TrayError::NoHost(msg) => write!(f, "no tray host is running: {}", msg),
            TrayError::IconLoadFailed(msg) => write!(f, "failed to load icon: {}", msg),
            TrayError::MenuError(msg) => write!(f, "menu error: {}", msg),
        }
    }
}

impl std::error::Error for TrayError {}

/// Result type for tray operations.
pub type TrayResult<T> = Result<T, TrayError>;
