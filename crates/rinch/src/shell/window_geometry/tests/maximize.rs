use super::*;

/// Only a window that can be maximized waits: not one created
/// un-maximized, not a fixed-size one (winit gives it equal minimum and
/// maximum sizes, which window managers refuse to maximize), not a layer
/// surface.
#[test]
fn only_a_window_that_can_be_maximized_waits() {
    let now = Instant::now();
    let max = attrs().with_maximized(true);
    assert!(matches!(
        MaximizeWait::after_create(&max, false, now),
        MaximizeWait::Created { .. }
    ));
    assert_eq!(
        MaximizeWait::after_create(&attrs(), false, now),
        MaximizeWait::Done
    );
    assert_eq!(
        MaximizeWait::after_create(&max.clone().with_resizable(false), false, now),
        MaximizeWait::Done
    );
    assert_eq!(
        MaximizeWait::after_create(&max, true, now),
        MaximizeWait::Done
    );
}

/// X11: the window manager maximizes after the creation, and the resize
/// can come before `is_maximized` says so. Until a reading says
/// maximized, the full-screen size is not taken as the normal geometry
/// and the window stays maximized.
#[test]
fn a_window_created_maximized_waits_for_the_platform_to_say_so() {
    let (mut wait, t) = waiting();
    let mut saved = SavedGeometry::default();
    for (ms, r) in [
        (5, reading(1.0, (40, 50), (560, 280))),
        (30, reading(1.0, (0, 0), (1920, 1050))),
        (40, reading(1.0, (0, 0), (1920, 1050))),
    ] {
        saved.note(&wait.filter(r, t(ms)));
    }
    assert_eq!(saved.size, None, "no normal geometry recorded yet");
    let (mut wait, t) = waiting();
    let g = feed(
        &mut wait,
        &t,
        &[
            (5, reading(1.0, (40, 50), (560, 280))),
            (30, reading(1.0, (0, 0), (1920, 1050))),
        ],
    );
    assert!(g.maximized, "a reading before the property is not believed");
    assert_eq!(g.normal_size, Some((560.0, 280.0)));
    // The property arrives: from here on, readings are believed.
    let g = read_into(g, &wait.filter(maxed((1920, 1050)), t(60)));
    assert_eq!(wait, MaximizeWait::Done);
    let g = read_into(g, &wait.filter(reading(1.0, (40, 50), (560, 280)), t(70)));
    assert!(!g.maximized, "an un-maximize after it is believed");
}

/// Un-maximized back to the created size before any reading saw it
/// maximized: that is an un-maximize, and the wait ends.
#[test]
fn back_at_the_created_size_after_another_ends_the_wait() {
    let (mut wait, t) = waiting();
    assert!(
        wait.filter(reading(1.0, (40, 50), (560, 280)), t(5))
            .maximized
    );
    assert!(
        wait.filter(reading(1.0, (0, 0), (1920, 1050)), t(30))
            .maximized
    );
    assert!(
        wait.filter(reading(1.0, (0, 0), (1920, 1050)), t(40))
            .maximized
    );
    let back = wait.filter(reading(1.0, (40, 50), (560, 280)), t(900));
    assert!(!back.maximized);
    assert_eq!(wait, MaximizeWait::Done);
    // In logical pixels: the created size at scale 2.
    let t0 = Instant::now();
    let mut hidpi = MaximizeWait::after_create(&attrs().with_maximized(true), false, t0);
    assert!(
        hidpi
            .filter(reading(2.0, (0, 0), (3840, 2100)), t0)
            .maximized
    );
    assert!(
        !hidpi
            .filter(reading(2.0, (80, 100), (1120, 560)), t0)
            .maximized
    );
}

/// #1884 second review: the window manager refuses the maximize (a
/// tiling one, or none at all). Every reading is at the created size,
/// and none says maximized: the move to (700, 400) is recorded once the
/// grace is over, and the window is not maximized.
#[test]
fn a_maximize_the_window_manager_refuses_ends_at_the_grace() {
    let (mut wait, t) = waiting();
    let g = feed(
        &mut wait,
        &t,
        &[
            (5, reading(1.0, (40, 50), (560, 280))),
            (1500, reading(1.0, (400, 300), (560, 280))),
        ],
    );
    assert!(g.maximized, "inside the grace, still taken as maximized");
    let g = read_into(
        g,
        &wait.filter(reading(1.0, (700, 400), (560, 280)), t(2100)),
    );
    assert_eq!(
        (g.maximized, g.normal_position, g.normal_size),
        (false, Some((700.0, 400.0)), Some((560.0, 280.0)))
    );
    assert_eq!(wait, MaximizeWait::Done);
}

/// A tiling window manager puts the window in a tile instead: a resize
/// to another size that never says maximized. After the grace, the tile
/// is the normal geometry.
#[test]
fn a_tiling_window_manager_ends_the_wait_at_the_grace() {
    let (mut wait, t) = waiting();
    let g = feed(
        &mut wait,
        &t,
        &[
            (20, reading(1.0, (0, 0), (960, 1050))),
            (2500, reading(1.0, (0, 0), (960, 1050))),
        ],
    );
    assert_eq!((g.maximized, g.normal_size), (false, Some((960.0, 1050.0))));
}

/// #1884 second review: the created size does not fit the screen, the
/// window manager maximizes (not yet reported), then the person
/// un-maximizes and it restores to a smaller size than the created one;
/// then they resize it. The un-maximize ends the wait, inside the grace.
#[test]
fn an_un_maximize_to_another_size_ends_the_wait() {
    let t0 = Instant::now();
    let t = |ms| t0 + Duration::from_millis(ms);
    let big = WindowAttributes::default()
        .with_surface_size(LogicalSize::new(1920.0, 1200.0))
        .with_maximized(true);
    let mut wait = MaximizeWait::after_create(&big, false, t0);
    let mut g = created_into(PublishedGeometry::default(), None, (1920.0, 1200.0), true);
    for (ms, r) in [
        (20, reading(1.0, (0, 0), (1920, 1050))),
        (800, reading(1.0, (50, 40), (1800, 1000))),
    ] {
        g = read_into(g, &wait.filter(r, t(ms)));
    }
    assert_eq!(wait, MaximizeWait::Done);
    assert_eq!(
        (g.maximized, g.normal_size),
        (false, Some((1800.0, 1000.0)))
    );
    g = read_into(
        g,
        &wait.filter(reading(1.0, (300, 200), (1200, 800)), t(1200)),
    );
    assert_eq!((g.maximized, g.normal_size), (false, Some((1200.0, 800.0))));
}

/// The wait's deadline is the end of the grace, and none once it is
/// over.
#[test]
fn the_wait_is_due_at_the_end_of_the_grace() {
    let (mut wait, t) = waiting();
    assert_eq!(wait.deadline(), Some(t(0) + MAXIMIZE_GRACE));
    wait.filter(reading(1.0, (0, 0), (1920, 1050)), t(30));
    assert_eq!(
        wait.deadline(),
        Some(t(0) + MAXIMIZE_GRACE),
        "kept through the maximize"
    );
    wait.filter(maxed((1920, 1050)), t(40));
    assert_eq!(wait.deadline(), None);
}
