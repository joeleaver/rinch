use super::*;

/// #2416: each window's geometry is its own, and the current code reads
/// its window's: the other window's document reads the other window's,
/// everything else (the main window's document, no document) the main
/// window's.
#[test]
fn each_window_publishes_and_reads_its_own_geometry() {
    let _guard = published_test_guard();
    publish_hidden(None, Some((10.0, 20.0)), Some((300.0, 200.0)));
    publish_hidden(Some(7), Some((500.0, 60.0)), Some((480.0, 600.0)));
    assert_eq!(
        published().unwrap().size,
        Some((300.0, 200.0)),
        "no document: the main window"
    );
    {
        let _doc = rinch_core::push_dispatching_doc(7);
        assert_eq!(published().unwrap().size, Some((480.0, 600.0)));
        assert_eq!(published().unwrap().position, Some((500.0, 60.0)));
    }
    {
        let _doc = rinch_core::push_dispatching_doc(3);
        assert_eq!(
            published().unwrap().size,
            Some((300.0, 200.0)),
            "a document with no window of its own"
        );
    }
    forget(Some(7));
    let _doc = rinch_core::push_dispatching_doc(7);
    assert_eq!(
        published().unwrap().size,
        Some((300.0, 200.0)),
        "gone: the main window's"
    );
}

/// Nothing recorded: the configured size, the requested position on a
/// first appearance only.
#[test]
fn with_nothing_saved_a_first_show_takes_the_requested_position_and_a_later_one_none() {
    let none = SavedGeometry::default();
    let first = none.apply(attrs(), req(), false, true);
    assert_eq!(
        first.position,
        Some(Position::Logical(LogicalPosition::new(40.0, 50.0)))
    );
    assert_eq!(
        first.surface_size,
        Some(Size::Logical(LogicalSize::new(560.0, 280.0)))
    );
    assert_eq!(none.apply(attrs(), req(), false, false).position, None);
    assert_eq!(none.apply(attrs(), None, false, true).position, None);
}

/// A recorded geometry wins over the configured size and the requested
/// position, on a first show (set while a hidden start) and a later one.
#[test]
fn a_saved_geometry_wins_over_the_props() {
    let saved = SavedGeometry {
        position: Some(Position::Physical(PhysicalPosition::new(300, 378))),
        size: Some(Size::Logical(LogicalSize::new(700.0, 200.0))),
        maximized: false,
    };
    for first in [true, false] {
        let a = saved.apply(attrs(), req(), false, first);
        assert_eq!(a.position, saved.position);
        assert_eq!(a.surface_size, saved.size);
        assert!(!a.maximized);
    }
}

/// Wayland records no position: the size comes back alone.
#[test]
fn a_size_without_a_position_restores_the_size_only() {
    let saved = SavedGeometry {
        position: None,
        size: Some(Size::Logical(LogicalSize::new(700.0, 200.0))),
        maximized: false,
    };
    let a = saved.apply(attrs(), req(), false, false);
    assert_eq!(a.position, None);
    assert_eq!(a.surface_size, saved.size);
}

/// The size is kept in logical pixels: a window hidden at scale 2 and
/// shown at scale 1 keeps its apparent size, 350x100 logical, not
/// 700x200 physical (a size kept physical would come back twice as big).
#[test]
fn the_size_survives_a_scale_change_in_logical_pixels() {
    let mut saved = SavedGeometry::default();
    saved.record(&reading(2.0, (300, 378), (700, 200)));
    let a = saved.apply(attrs(), None, false, false);
    let at_1: PhysicalSize<u32> = a.surface_size.unwrap().to_physical(1.0);
    assert_eq!(at_1, PhysicalSize::new(350, 100));
    let at_15: PhysicalSize<u32> = a.surface_size.unwrap().to_physical(1.5);
    assert_eq!(at_15, PhysicalSize::new(525, 150));
}

/// The normal geometry follows the live window and is kept through a
/// maximize: an un-maximize after hide / show returns to the latest
/// normal geometry, also when the first hide is while maximized.
#[test]
fn a_maximized_or_minimized_window_keeps_the_latest_normal_geometry() {
    let mut saved = SavedGeometry::default();
    saved.note(&reading(1.0, (220, 224), (560, 280)));
    saved.note(&reading(1.0, (120, 140), (600, 300)));
    let maxed = WindowReading {
        maximized: true,
        ..reading(1.0, (0, 0), (1280, 800))
    };
    saved.note(&maxed);
    saved.record(&maxed);
    assert!(saved.maximized);
    assert_eq!(
        saved.position,
        Some(Position::Physical(PhysicalPosition::new(120, 140)))
    );
    // Windows reports a minimized window at (-32000, -32000) and 0x0.
    let minimized = WindowReading {
        minimized: true,
        ..reading(1.0, (-32000, -32000), (0, 0))
    };
    saved.record(&minimized);
    assert!(!saved.maximized);
    assert_eq!(
        saved.position,
        Some(Position::Physical(PhysicalPosition::new(120, 140)))
    );
    assert_eq!(
        saved.size,
        Some(Size::Logical(LogicalSize::new(600.0, 300.0)))
    );
}

#[test]
fn a_position_out_of_reach_is_dropped() {
    let monitors = [
        MonitorRect {
            position: PhysicalPosition::new(0, 0),
            size: PhysicalSize::new(1920, 1080),
            scale: 1.0,
            name: None,
        },
        MonitorRect {
            position: PhysicalPosition::new(1920, 0),
            size: PhysicalSize::new(2560, 1440),
            scale: 2.0,
            name: None,
        },
    ];
    let size = Some(Size::Logical(LogicalSize::new(400.0, 300.0)));
    let at = |x, y| Position::Physical(PhysicalPosition::new(x, y));
    assert!(reachable(at(300, 378), size, &monitors));
    assert!(reachable(at(3000, 1000), size, &monitors));
    // Overlapping the left monitor from off its left edge.
    assert!(reachable(at(-200, 100), size, &monitors));
    // A third monitor that is gone.
    assert!(!reachable(at(5000, 100), size, &monitors));
    assert!(!reachable(at(-32000, -32000), size, &monitors));
    assert!(reachable(at(5000, 100), size, &[]), "unknown: kept");
    // Only its bottom on the screen: the title bar is above every monitor.
    assert!(!reachable(at(300, -250), size, &monitors));
    // Its top just below the bottom edge.
    assert!(!reachable(at(300, 1075), size, &monitors));
    // A sliver of its right side on the left monitor.
    assert!(!reachable(at(-380, 100), size, &monitors));
    // A frame a few pixels above the top (Windows' outer frame) is fine.
    assert!(reachable(at(300, -8), size, &monitors));
}

/// `WindowProps::maximized` maximizes a first appearance only; a saved
/// geometry says for a later one.
#[test]
fn a_requested_maximize_is_for_the_first_appearance() {
    let none = SavedGeometry::default();
    assert!(none.apply(attrs(), None, true, true).maximized);
    assert!(!none.apply(attrs(), None, true, false).maximized);
    assert!(!none.apply(attrs(), None, false, true).maximized);
}

/// What an app reads to bring the window back: the normal geometry kept
/// through a maximize, and that it was maximized.
#[test]
fn the_published_normal_geometry_survives_a_maximize() {
    let g = created_into(
        PublishedGeometry::default(),
        Some((10.0, 20.0)),
        (800.0, 600.0),
        true,
    );
    assert_eq!(
        (g.normal_position, g.normal_size, g.maximized),
        (Some((10.0, 20.0)), Some((800.0, 600.0)), true)
    );
    let g = read_into(g, &reading(1.0, (120, 140), (600, 300)));
    let maxed = WindowReading {
        maximized: true,
        ..reading(1.0, (0, 0), (1280, 800))
    };
    let g = read_into(g, &maxed);
    assert_eq!(g.size, Some((1280.0, 800.0)));
    assert_eq!(
        (g.normal_position, g.normal_size, g.maximized),
        (Some((120.0, 140.0)), Some((600.0, 300.0)), true)
    );
}

#[test]
fn a_maximized_window_comes_back_maximized() {
    let saved = SavedGeometry {
        maximized: true,
        ..Default::default()
    };
    assert!(saved.apply(attrs(), None, false, false).maximized);
}
