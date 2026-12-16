use std::time::{Duration, Instant};

use winit::dpi::{LogicalPosition, LogicalSize};

use super::maximize::MAXIMIZE_GRACE;
use super::published::{created_into, created_on, read_into, read_on};
use super::*;

fn attrs() -> WindowAttributes {
    WindowAttributes::default().with_surface_size(LogicalSize::new(560.0, 280.0))
}

fn req() -> Option<Position> {
    Some(Position::Logical(LogicalPosition::new(40.0, 50.0)))
}

fn reading(scale: f64, pos: (i32, i32), size: (u32, u32)) -> WindowReading {
    WindowReading {
        maximized: false,
        minimized: false,
        scale,
        position: Some(PhysicalPosition::new(pos.0, pos.1)),
        surface: PhysicalSize::new(size.0, size.1),
    }
}

fn monitor(x: i32, y: i32, w: u32, h: u32, scale: f64) -> MonitorRect {
    MonitorRect {
        position: PhysicalPosition::new(x, y),
        size: PhysicalSize::new(w, h),
        scale,
        name: None,
    }
}

fn named(name: &str, m: MonitorRect) -> MonitorRect {
    MonitorRect {
        name: Some(name.to_string()),
        ..m
    }
}

fn at(x: i32, y: i32) -> Position {
    Position::Physical(PhysicalPosition::new(x, y))
}

fn logical(w: f64, h: f64) -> Option<Size> {
    Some(Size::Logical(LogicalSize::new(w, h)))
}

fn maxed(size: (u32, u32)) -> WindowReading {
    WindowReading {
        maximized: true,
        ..reading(1.0, (0, 0), size)
    }
}

/// A wait for a window created maximized at 560x280 at `t0`, and the
/// instant `ms` milliseconds after.
fn waiting() -> (MaximizeWait, impl Fn(u64) -> Instant) {
    let t0 = Instant::now();
    let wait = MaximizeWait::after_create(&attrs().with_maximized(true), false, t0);
    (wait, move |ms| t0 + Duration::from_millis(ms))
}

/// Feeds `readings` (each with its milliseconds after the creation)
/// through `wait` into the published geometry of a window created
/// maximized at (40, 50), 560x280.
fn feed(
    wait: &mut MaximizeWait,
    t: &impl Fn(u64) -> Instant,
    readings: &[(u64, WindowReading)],
) -> PublishedGeometry {
    let mut g = created_into(
        PublishedGeometry::default(),
        Some((40.0, 50.0)),
        (560.0, 280.0),
        true,
    );
    for (ms, r) in readings {
        g = read_into(g, &wait.filter(*r, t(*ms)));
    }
    g
}

mod maximize;
mod placement;
mod saved;
