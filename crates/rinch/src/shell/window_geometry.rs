//! Where the main window is and how big it is (issue #1546).
//!
//! Two jobs:
//!
//! - **Keep the geometry across hide / show.** `hide_current_window` destroys
//!   the OS window (Wayland has no invisible toplevel, and on macOS winit's
//!   `set_visible(true)` is `makeKeyAndOrderFront`, which would activate a
//!   non-activating panel — #1525), and `show_current_window` creates a new
//!   one. The new one used to take `WindowProps::width`/`height` and a
//!   system-chosen position, so a window the user had moved and resized came
//!   back somewhere else at its configured size. [`SavedGeometry::record`]
//!   reads the outgoing window and [`SavedGeometry::apply`] puts it on the
//!   attributes of the incoming one.
//! - **Publish it**, so an app can read it from any thread
//!   ([`crate::windows::current_window_position`] /
//!   [`crate::windows::current_window_size`]) and persist it.
//!
//! The outer position is kept in the unit the platform positions windows in:
//! physical pixels on X11 and Windows (desktop coordinates, which do not
//! depend on any monitor's scale), logical points on macOS (where winit
//! converts a physical position with a guessed scale). The inner size is kept
//! in logical pixels everywhere, so a window that comes back on a display with
//! another scale keeps its apparent size. Wayland gives a client no position
//! (`outer_position` is an error), so only the size comes back there and the
//! compositor places the window.

use winit::dpi::{PhysicalPosition, PhysicalSize, Position, Size};
use winit::window::{Window, WindowAttributes};

/// The main window's geometry, recorded when it is hidden and applied when it
/// is created again.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct SavedGeometry {
    /// Outer (frame) position; `None` where the platform reports none
    /// (Wayland), or nothing was recorded yet.
    pub position: Option<Position>,
    /// Inner (surface) size, logical.
    pub size: Option<Size>,
    /// Whether the window was maximized: it comes back maximized, and
    /// `position` / `size` keep the geometry it had before.
    pub maximized: bool,
}

/// What the shell reads off the live window to keep [`SavedGeometry`]
/// current. Separate from the window so the rules are tested without one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WindowReading {
    pub maximized: bool,
    /// `Some(true)` only where the platform says so. A minimized window's
    /// position is no place to come back to: Windows reports
    /// (-32000, -32000) for it.
    pub minimized: bool,
    pub scale: f64,
    /// Outer position in desktop pixels, `None` on Wayland.
    pub position: Option<PhysicalPosition<i32>>,
    pub surface: PhysicalSize<u32>,
}

impl WindowReading {
    pub(crate) fn of(window: &dyn Window) -> Self {
        WindowReading {
            maximized: window.is_maximized(),
            minimized: window.is_minimized() == Some(true),
            scale: window.scale_factor(),
            position: super::event_host::platform::outer_position(window),
            surface: window.surface_size(),
        }
    }

    /// Whether this is the window's normal (restore) geometry.
    fn is_normal(&self) -> bool {
        !self.maximized && !self.minimized
    }
}

impl SavedGeometry {
    /// Keep the normal geometry current while the window is live: called on
    /// creation, `Moved`, `SurfaceResized` and `ScaleFactorChanged`. A
    /// maximized or minimized window's geometry is not the one to come back
    /// to, so it changes nothing; the geometry from before it was maximized
    /// stays, which is what an un-maximize after hide / show restores.
    pub(crate) fn note(&mut self, r: &WindowReading) {
        if !r.is_normal() {
            return;
        }
        if let Some(pos) = r.position {
            self.position = Some(if cfg!(target_os = "macos") {
                Position::Logical(pos.to_logical::<f64>(r.scale))
            } else {
                Position::Physical(pos)
            });
        }
        if r.surface.width > 0 && r.surface.height > 0 {
            // Logical, so a window shown again on a display with another
            // scale keeps its apparent size.
            self.size = Some(Size::Logical(r.surface.to_logical::<f64>(r.scale)));
        }
    }

    /// At hide: the last normal geometry, and whether the window is
    /// maximized (it comes back maximized).
    pub(crate) fn record(&mut self, r: &WindowReading) {
        self.note(r);
        self.maximized = r.maximized;
    }

    /// The attributes for a (re-)creation of the main window: the saved
    /// geometry where there is one, otherwise `requested` — the
    /// `WindowProps::x`/`y` position as [`place_requested`] resolved it, which
    /// only a first appearance takes (`first`); a later show without a
    /// recorded position is placed by the system, as before. A first
    /// appearance is maximized when `WindowProps::maximized` asks
    /// (`requested_maximized`).
    pub(crate) fn apply(
        &self,
        mut attrs: WindowAttributes,
        requested: Option<Position>,
        requested_maximized: bool,
        first: bool,
    ) -> WindowAttributes {
        if let Some(size) = self.size {
            attrs = attrs.with_surface_size(size);
        }
        let requested = requested.filter(|_| first);
        if let Some(position) = self.position.or(requested) {
            attrs = attrs.with_position(position);
        }
        if self.maximized || (first && requested_maximized) {
            attrs = attrs.with_maximized(true);
        }
        attrs
    }
}

/// A connected monitor, in the unit the platform positions windows in:
/// desktop pixels on X11 and Windows, points on macOS (where
/// `connected_monitors` gives every monitor scale 1, so a logical position is
/// compared as the points it is).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MonitorRect {
    pub position: PhysicalPosition<i32>,
    pub size: PhysicalSize<u32>,
    pub scale: f64,
    /// The platform's name for it (winit's `MonitorHandle::name`).
    pub name: Option<String>,
}

impl MonitorRect {
    /// A monitor as winit lists it: at `position`, `mode` (its current video
    /// mode's size) wide and tall, unless the platform gave its real desktop
    /// rectangle (`native`, position and size), which wins. winit-x11's video
    /// mode is the RandR mode, unrotated, so a portrait monitor's mode reads
    /// landscape; the CRTC's rectangle is the real one.
    pub(crate) fn of(
        position: PhysicalPosition<i32>,
        mode: PhysicalSize<u32>,
        scale: f64,
        name: Option<String>,
        native: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>,
    ) -> MonitorRect {
        let (position, size) = native.unwrap_or((position, mode));
        MonitorRect {
            position,
            size,
            scale,
            name,
        }
    }
}

mod maximize;
mod placement;
mod published;

pub(crate) use maximize::MaximizeWait;
pub(crate) use placement::{place_requested, reachable};
#[cfg(test)]
pub(crate) use published::published_test_guard;
pub(crate) use published::{
    PublishedGeometry, WindowOf, current_window, forget, publish_created, publish_hidden,
    publish_window, published, published_of,
};

#[cfg(test)]
mod tests;
