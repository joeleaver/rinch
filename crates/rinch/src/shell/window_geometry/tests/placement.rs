use super::*;

/// The grip is capped at the window's height as at its width: a 400x4
/// bar wholly on screen at the bottom edge is reachable, one half off it
/// is not.
#[test]
fn a_window_shorter_than_the_grip_needs_its_whole_height_on_screen() {
    let one = [monitor(0, 0, 1920, 1080, 1.0)];
    let bar = logical(400.0, 4.0);
    assert!(reachable(at(300, 1076), bar, &one));
    assert!(!reachable(at(300, 1078), bar, &one));
}

/// 12 logical pixels of the top must be on screen: 13 rows are, 9 are
/// not (a threshold of 6 would take them).
#[test]
fn twelve_rows_of_the_top_must_be_on_screen() {
    let one = [monitor(0, 0, 1920, 1080, 1.0)];
    let size = logical(400.0, 300.0);
    assert!(reachable(at(300, 1080 - 13), size, &one));
    assert!(!reachable(at(300, 1080 - 9), size, &one));
    // Above the top, 24 pixels down the window: 13 rows on screen are
    // enough, 9 are not.
    assert!(reachable(at(300, -11), size, &one));
    assert!(!reachable(at(300, -15), size, &one));
}

/// The grip is in the monitor's scale: at scale 2 it is 128 desktop
/// pixels wide, so 100 on screen is not enough (64 unscaled would be),
/// and 24 rows are not either (12 unscaled would be).
#[test]
fn the_grip_is_scaled_by_the_monitor() {
    let hidpi = [monitor(0, 0, 3840, 2160, 2.0)];
    let size = logical(400.0, 300.0);
    assert!(!reachable(at(3840 - 100, 100), size, &hidpi));
    assert!(reachable(at(3840 - 130, 100), size, &hidpi));
    assert!(!reachable(at(300, 2160 - 20), size, &hidpi));
    assert!(reachable(at(300, 2160 - 26), size, &hidpi));
}

/// The top only has to be on the desktop, not on one monitor: a 100 px
/// window split 40 / 60 over two adjacent monitors is reachable, and so
/// is one across two monitors stacked vertically. A gap between two
/// monitors is not desktop.
#[test]
fn a_window_across_adjacent_monitors_is_reachable() {
    let side = [
        monitor(0, 0, 1920, 1080, 1.0),
        monitor(1920, 0, 1920, 1080, 1.0),
    ];
    let narrow = logical(100.0, 300.0);
    assert!(reachable(at(1880, 100), narrow, &side));
    let stacked = [
        monitor(0, 0, 1920, 1080, 1.0),
        monitor(0, 1080, 1920, 1080, 1.0),
    ];
    assert!(reachable(at(300, 1074), logical(400.0, 300.0), &stacked));
    let apart = [
        monitor(0, 0, 1920, 1080, 1.0),
        monitor(1960, 0, 1920, 1080, 1.0),
    ];
    assert!(!reachable(at(1880, 100), narrow, &apart));
    // 64 columns on one side of the gap are enough.
    assert!(reachable(at(1880, 100), logical(200.0, 300.0), &apart));
}

/// A logical position on a mixed-scale desktop names the desktop pixels
/// of the monitor it is on: (5000, 100) next to a scale-2 primary is
/// (5000, 100) on the scale-1 monitor, which winit is given as such; X11
/// would convert it with the scale under the pointer (2) and put the
/// window at (10000, 200), on no monitor. Off every monitor in every
/// scale, it is left to the system.
#[test]
fn a_requested_position_is_resolved_in_the_scale_of_its_monitor() {
    let mixed = [
        monitor(0, 0, 3840, 2160, 2.0),
        monitor(3840, 0, 1920, 1080, 1.0),
    ];
    let size = Size::Logical(LogicalSize::new(400.0, 300.0));
    let expected = if cfg!(target_os = "macos") {
        Position::Logical(LogicalPosition::new(5000.0, 100.0))
    } else {
        at(5000, 100)
    };
    let place = |x, y, m: &[MonitorRect]| place_requested((x, y), size, None, m).map(|p| p.at);
    assert_eq!(place(5000.0, 100.0, &mixed), Some(expected));
    // On the primary: its scale.
    if !cfg!(target_os = "macos") {
        assert_eq!(place(500.0, 100.0, &mixed), Some(at(1000, 200)));
    }
    assert_eq!(place(9000.0, 100.0, &mixed), None);
    assert_eq!(
        place(9000.0, 100.0, &[]),
        Some(Position::Logical(LogicalPosition::new(9000.0, 100.0))),
        "unknown monitors: kept"
    );
}

/// #1884 third review: monitor A (scale 1) at x 0..1920, B (scale 2) at
/// 1920..5760. A window on B at desktop (2100, 100) publishes (1050, 50),
/// which is also on A: without a name it went to A, listed first. The
/// name published with it puts it back on B.
#[test]
fn the_monitor_name_settles_a_mixed_scale_position() {
    let a = named("A", monitor(0, 0, 1920, 1080, 1.0));
    let b = named("B", monitor(1920, 0, 3840, 2160, 2.0));
    let mons = [a.clone(), b.clone()];
    let g = read_on(
        PublishedGeometry::default(),
        &reading(2.0, (2100, 100), (1600, 1200)),
        Some("B".to_string()),
    );
    assert_eq!(g.normal_monitor.as_deref(), Some("B"));
    let (x, y) = g.normal_position.unwrap();
    let size = Size::Logical(LogicalSize::new(800.0, 600.0));
    let placed = place_requested((x, y), size, g.normal_monitor.as_deref(), &mons).unwrap();
    assert_eq!(placed.monitor.as_deref(), Some("B"));
    if !cfg!(target_os = "macos") {
        assert_eq!(placed.at, at(2100, 100));
        // No name, or a name no monitor has now: the first that fits.
        for hint in [None, Some("C")] {
            let p = place_requested((x, y), size, hint, &mons).unwrap();
            assert_eq!((p.at, p.monitor.as_deref()), (at(1050, 50), Some("A")));
        }
        // A named monitor on which it is out of reach: the others.
        let p = place_requested((2500.0, 50.0), size, Some("A"), &mons).unwrap();
        assert_eq!((p.at, p.monitor.as_deref()), (at(5000, 100), Some("B")));
    }
}

/// Two monitors of one name (two of the same model, where the platform
/// names them by model): the first of them on which the window is
/// reachable.
#[test]
fn of_two_monitors_of_one_name_the_first_that_fits_wins() {
    let left = named("Dell", monitor(0, 0, 1920, 1080, 1.0));
    let other = named("Lenovo", monitor(1920, 0, 1920, 1080, 1.0));
    let right = named("Dell", monitor(3840, 0, 3840, 2160, 2.0));
    let mons = [left, other, right];
    let size = Size::Logical(LogicalSize::new(400.0, 300.0));
    if !cfg!(target_os = "macos") {
        // (2000, 100): on "Lenovo" at scale 1 and on the right "Dell" at
        // scale 2 (4000, 200); the left "Dell" has no such point. The
        // name picks the right "Dell".
        let p = place_requested((2000.0, 100.0), size, Some("Dell"), &mons).unwrap();
        assert_eq!(p.at, at(4000, 200));
        // (100, 100) is on the left "Dell" first.
        let p = place_requested((100.0, 100.0), size, Some("Dell"), &mons).unwrap();
        assert_eq!(p.at, at(100, 100));
    }
}

/// The name goes with the position: kept through a maximize as the
/// normal monitor, dropped with no position (Wayland) and by a position
/// set by the app.
#[test]
fn the_published_monitor_follows_the_normal_position() {
    let g = read_on(
        PublishedGeometry::default(),
        &reading(1.0, (120, 140), (600, 300)),
        Some("A".to_string()),
    );
    let g = read_on(g, &maxed((1920, 1050)), Some("B".to_string()));
    assert_eq!(
        (g.monitor.as_deref(), g.normal_monitor.as_deref()),
        (Some("B"), Some("A"))
    );
    let wayland = WindowReading {
        position: None,
        ..reading(1.0, (0, 0), (600, 300))
    };
    let g2 = read_on(
        PublishedGeometry::default(),
        &wayland,
        Some("eDP-1".to_string()),
    );
    assert_eq!(g2.normal_monitor, None);
    let g3 = created_on(
        PublishedGeometry::default(),
        Some((10.0, 20.0)),
        Some("A".to_string()),
        (800.0, 600.0),
        true,
    );
    assert_eq!(g3.normal_monitor.as_deref(), Some("A"));
}

/// #1884 re-review: an X11 portrait monitor. winit-x11's video mode is
/// the RandR mode, 1920x1080 unrotated; the CRTC is 1080x1920. Built
/// from the CRTC's rectangle, a window in its lower half is reachable;
/// from the mode alone it was refused. Without a native rectangle the
/// mode is used, as before.
#[test]
fn a_portrait_monitor_takes_its_native_rectangle() {
    let mode = PhysicalSize::new(1920, 1080);
    let crtc = (PhysicalPosition::new(0, 0), PhysicalSize::new(1080, 1920));
    let portrait = MonitorRect::of(
        PhysicalPosition::new(0, 0),
        mode,
        1.0,
        Some("DP-2".into()),
        Some(crtc),
    );
    assert_eq!(portrait.size, PhysicalSize::new(1080, 1920));
    let size = Size::Logical(LogicalSize::new(800.0, 400.0));
    assert!(place_requested((100.0, 1400.0), size, Some("DP-2"), &[portrait]).is_some());
    // Beside it, below its bottom: still out of reach.
    let portrait = MonitorRect::of(PhysicalPosition::new(0, 0), mode, 1.0, None, Some(crtc));
    assert!(place_requested((100.0, 1915.0), size, None, &[portrait]).is_none());
    assert!(
        place_requested(
            (1200.0, 100.0),
            size,
            None,
            &[MonitorRect::of(
                PhysicalPosition::new(0, 0),
                mode,
                1.0,
                None,
                Some(crtc)
            )]
        )
        .is_none()
    );
    let unrotated = MonitorRect::of(PhysicalPosition::new(0, 0), mode, 1.0, None, None);
    assert_eq!(unrotated.size, mode);
    // A native rectangle moves the position too.
    let moved = MonitorRect::of(
        PhysicalPosition::new(0, 0),
        mode,
        1.0,
        None,
        Some((
            PhysicalPosition::new(1920, 0),
            PhysicalSize::new(1080, 1920),
        )),
    );
    assert_eq!(moved.position, PhysicalPosition::new(1920, 0));
}
