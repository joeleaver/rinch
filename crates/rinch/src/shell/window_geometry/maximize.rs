//! The wait for a window created maximized until the platform reports the
//! maximize.

use std::time::{Duration, Instant};

use winit::dpi::{PhysicalSize, Size};
use winit::window::WindowAttributes;

use super::WindowReading;

/// How long after its creation a window created maximized may report a
/// maximize it has not yet said it has (see [`MaximizeWait`]). The X11 window
/// manager maximizes a window as it maps it, within milliseconds; a reading
/// after this is believed.
pub(crate) const MAXIMIZE_GRACE: Duration = Duration::from_secs(2);

/// A window created maximized, until the platform says it is: the window
/// manager of X11 maximizes it some time after the creation, and the resize
/// that does it can arrive while `is_maximized` still answers `false` (winit
/// reads the `_NET_WM_STATE` property, and no event follows when it
/// changes). Believed, that reading would record the full-screen size as the
/// normal geometry and the window as not maximized.
///
/// So for [`MAXIMIZE_GRACE`] after the creation, a reading that does not say
/// maximized is taken as maximized while the window is at its created size
/// (before the maximize) or at the first other size it reached (the
/// maximize). The wait ends — every reading believed from then on — at the
/// first reading that says maximized, at the end of the grace, or at a
/// reading at yet another size, or back at the created one, after that first
/// other size: an un-maximize (to the created size, or to a smaller one the
/// window manager chose because the created size does not fit the screen),
/// or a resize by the person. Windows and macOS maximize at creation, so
/// their first reading ends the wait.
///
/// A window manager that refuses the maximize (a tiling one, or none) leaves
/// the window reported maximized for the grace; the shell reads the window
/// once more when it ends ([`MaximizeWait::deadline`], a timed wake) and at
/// close, so a move made inside it and followed by no event is still
/// recorded. What it does not see through: a maximize the
/// window manager makes in two resizes of different sizes, both before the
/// property says so, ends the wait at the second. A window that cannot be
/// maximized (not resizable: winit gives it equal minimum and maximum sizes;
/// a layer surface) never waits.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum MaximizeWait {
    #[default]
    Done,
    /// Created maximized at this (normal) inner size, at `since`; no reading
    /// at another size yet.
    Created { size: Size, since: Instant },
    /// A reading at another size came (the maximize, not yet reported): the
    /// window is taken as maximized while it stays at `at`.
    Resized {
        at: PhysicalSize<u32>,
        since: Instant,
    },
}

/// Whether two surface sizes are the same, to a rounding pixel.
fn same_size(a: PhysicalSize<u32>, b: PhysicalSize<u32>) -> bool {
    a.width.abs_diff(b.width) <= 1 && a.height.abs_diff(b.height) <= 1
}

impl MaximizeWait {
    /// For a window created with `attrs` at `now`; `layer_surface` for a
    /// Wayland layer surface, which has no maximize.
    pub(crate) fn after_create(
        attrs: &WindowAttributes,
        layer_surface: bool,
        now: Instant,
    ) -> Self {
        match attrs.surface_size {
            Some(size) if attrs.maximized && attrs.resizable && !layer_surface => {
                MaximizeWait::Created { size, since: now }
            }
            _ => MaximizeWait::Done,
        }
    }

    /// When the grace ends while the wait is on: the shell takes one more
    /// reading then ([`MaximizeWait`]: a window nothing re-reads would keep
    /// what the last reading inside the grace left).
    pub(crate) fn deadline(&self) -> Option<Instant> {
        match *self {
            MaximizeWait::Done => None,
            MaximizeWait::Created { since, .. } | MaximizeWait::Resized { since, .. } => {
                Some(since + MAXIMIZE_GRACE)
            }
        }
    }

    /// `r`, read at `now`, as the geometry rules should take it.
    pub(crate) fn filter(&mut self, mut r: WindowReading, now: Instant) -> WindowReading {
        let since = match *self {
            MaximizeWait::Done => return r,
            MaximizeWait::Created { since, .. } | MaximizeWait::Resized { since, .. } => since,
        };
        if r.maximized || now.saturating_duration_since(since) >= MAXIMIZE_GRACE {
            *self = MaximizeWait::Done;
            return r;
        }
        if r.minimized {
            // No geometry to judge by (Windows reports 0x0); the rules
            // record nothing of a minimized window anyway.
            return r;
        }
        match *self {
            MaximizeWait::Created { size, since } => {
                let created: PhysicalSize<u32> = size.to_physical(r.scale);
                if !same_size(created, r.surface) {
                    *self = MaximizeWait::Resized {
                        at: r.surface,
                        since,
                    };
                }
            }
            MaximizeWait::Resized { at, .. } => {
                // A scale change since is another size too.
                if !same_size(at, r.surface) {
                    *self = MaximizeWait::Done;
                    return r;
                }
            }
            MaximizeWait::Done => return r,
        }
        r.maximized = true;
        r
    }
}
