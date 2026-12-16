//! Whether a window's position can be reached on the desktop, and where a
//! requested position puts it.

use winit::dpi::{LogicalPosition, PhysicalPosition, PhysicalSize, Position, Size};

use super::MonitorRect;

/// The part of a window's top that must be on the desktop for the person to
/// reach it (to grab its title bar and move it), logical pixels: this wide
/// (or the whole width of a narrower window) and this tall (or the whole
/// height of a shorter one), anywhere in the top [`GRIP_STRIP`] of the window.
const GRIP: (f64, f64) = (64.0, 12.0);

/// How far down the window's top the [`GRIP`] may sit, logical pixels: a
/// frame a few pixels above the monitor (Windows' invisible outer border)
/// leaves the title bar below it reachable.
const GRIP_STRIP: f64 = 24.0;

/// Whether a window at `position` (outer top-left) of `size` can be reached
/// on `monitors`: its [`GRIP`] is on the desktop (the union of the monitors,
/// so a window across two adjacent monitors counts). A window that merely
/// overlaps a monitor with its bottom edge, or a sliver of its side, cannot
/// be moved back by hand. `true` when the monitors are unknown (an empty
/// list), so a platform that lists none keeps the position. See [`landing`]
/// for a logical position.
pub(crate) fn reachable(position: Position, size: Option<Size>, monitors: &[MonitorRect]) -> bool {
    monitors.is_empty() || landing(position, size, monitors).is_some()
}

/// Where [`place_requested`] puts a window.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Placed {
    /// What winit is given.
    pub at: Position,
    /// The monitor whose scale the position was read in, by its name.
    pub monitor: Option<String>,
}

/// Where to create a window that `WindowProps::x`/`y` asks for at `logical`,
/// or `None` when it would be out of reach there (the system places it).
///
/// A logical desktop position is the outer position over the scale of the
/// monitor the window is on (what `current_window_position` publishes), so
/// on a desktop whose monitors have different scales it is resolved here,
/// against the monitors, into the desktop pixels it names, and winit gets
/// those: winit itself converts a logical position with a *guessed* scale
/// (X11: the monitor under the pointer; Windows: the scale the new window
/// starts with), which can put it on no monitor at all. On macOS, where
/// points are the desktop's own unit, the logical position is kept.
///
/// Such a position can name a reachable point on two monitors (a window at
/// desktop (2100, 100) on a scale-2 monitor right of a 1920-wide scale-1 one
/// publishes (1050, 50), which is also on the scale-1 one). `monitor` — the
/// name `current_window_restore` gave with it (`WindowProps::monitor`) —
/// settles it: the monitors of that name are tried first, in the platform's
/// order (two of one name: the first on which the window is reachable), then
/// every monitor in that order, as without a name.
pub(crate) fn place_requested(
    logical: (f64, f64),
    size: Size,
    monitor: Option<&str>,
    monitors: &[MonitorRect],
) -> Option<Placed> {
    let position = Position::Logical(LogicalPosition::new(logical.0, logical.1));
    if monitors.is_empty() {
        return Some(Placed {
            at: position,
            monitor: None,
        });
    }
    let named = monitors
        .iter()
        .filter(|m| monitor.is_some() && m.name.as_deref() == monitor);
    let (at, m) = named
        .chain(monitors.iter())
        .find_map(|m| lands_on(position, Some(size), m, monitors).map(|p| (p, m)))?;
    Some(Placed {
        at: if cfg!(target_os = "macos") {
            position
        } else {
            Position::Physical(at)
        },
        monitor: m.name.clone(),
    })
}

/// The desktop pixels a window at `position` of `size` lands on, when its
/// [`GRIP`] is on the desktop there. A logical position names a point in the
/// scale of the monitor the window is on, so each monitor in turn is tried
/// as that monitor ([`lands_on`]). On a mixed-scale desktop a logical
/// position can name a reachable point on two monitors; the first in the
/// platform's monitor order wins. A physical position is the same on every
/// monitor; the grip is sized in the scale of a monitor its top is on.
fn landing(
    position: Position,
    size: Option<Size>,
    monitors: &[MonitorRect],
) -> Option<PhysicalPosition<i32>> {
    monitors
        .iter()
        .find_map(|m| lands_on(position, size, m, monitors))
}

/// Where a window at `position` of `size` lands when the position is read in
/// the scale of `m`: there, if its top strip is on `m` and its grip on the
/// desktop (`monitors`).
fn lands_on(
    position: Position,
    size: Option<Size>,
    m: &MonitorRect,
    monitors: &[MonitorRect],
) -> Option<PhysicalPosition<i32>> {
    let p: PhysicalPosition<i32> = position.to_physical(m.scale);
    let (w, h) = match size {
        Some(s) => {
            let s: PhysicalSize<u32> = s.to_physical(m.scale);
            (s.width.max(1) as i64, s.height.max(1) as i64)
        }
        // Unknown: one column, and as tall as anything.
        None => (1, i64::MAX),
    };
    let grip_w = ((GRIP.0 * m.scale) as i64).clamp(1, w);
    let grip_h = ((GRIP.1 * m.scale) as i64).clamp(1, h);
    let strip_h = ((GRIP_STRIP * m.scale) as i64).clamp(grip_h, h);
    let (x, y) = (p.x as i64, p.y as i64);
    let strip = Span {
        x0: x,
        x1: x.saturating_add(w),
        y0: y,
        y1: y.saturating_add(strip_h),
    };
    (strip.overlaps(m) && grip_on_desktop(strip, grip_w, grip_h, monitors)).then_some(p)
}

/// A rectangle in desktop pixels, `[x0, x1) x [y0, y1)`.
#[derive(Debug, Clone, Copy)]
struct Span {
    x0: i64,
    x1: i64,
    y0: i64,
    y1: i64,
}

impl Span {
    fn of(m: &MonitorRect) -> Span {
        let (x, y) = (m.position.x as i64, m.position.y as i64);
        Span {
            x0: x,
            x1: x + m.size.width as i64,
            y0: y,
            y1: y + m.size.height as i64,
        }
    }

    fn overlaps(&self, m: &MonitorRect) -> bool {
        let o = Span::of(m);
        self.x0.max(o.x0) < self.x1.min(o.x1) && self.y0.max(o.y0) < self.y1.min(o.y1)
    }
}

/// Whether a `w` x `h` rectangle inside `strip` is wholly covered by the
/// union of `monitors`. Its top can be taken at the strip's top or at a
/// monitor's top edge (moving a covered rectangle up keeps it covered until
/// it meets one of those), and for each such row band the longest run of
/// covered columns is measured over the slabs between monitor edges.
fn grip_on_desktop(strip: Span, w: i64, h: i64, monitors: &[MonitorRect]) -> bool {
    let rects: Vec<Span> = monitors.iter().map(Span::of).collect();
    let mut xs: Vec<i64> = vec![strip.x0, strip.x1];
    for r in &rects {
        for x in [r.x0, r.x1] {
            if x > strip.x0 && x < strip.x1 {
                xs.push(x);
            }
        }
    }
    xs.sort_unstable();
    xs.dedup();
    let tops = std::iter::once(strip.y0).chain(
        rects
            .iter()
            .map(|r| r.y0)
            .filter(|&t| t > strip.y0 && t.saturating_add(h) <= strip.y1),
    );
    for top in tops {
        let bottom = top.saturating_add(h);
        if bottom > strip.y1 {
            continue;
        }
        let mut run = 0;
        for slab in xs.windows(2) {
            let (a, b) = (slab[0], slab[1]);
            let mut ys: Vec<(i64, i64)> = rects
                .iter()
                .filter(|r| r.x0 <= a && r.x1 >= b)
                .map(|r| (r.y0, r.y1))
                .collect();
            ys.sort_unstable();
            let mut reach = top;
            for (y0, y1) in ys {
                if y0 > reach {
                    break;
                }
                reach = reach.max(y1);
            }
            if reach >= bottom {
                run += b - a;
                if run >= w {
                    return true;
                }
            } else {
                run = 0;
            }
        }
    }
    false
}
