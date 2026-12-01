use super::*;

/// Issue #1520: a change never waits for the service. While the update
/// thread is held (a hung watcher holds `Handle::update`), pushes return at
/// once and coalesce: when it is released it applies one set holding only
/// the newest of each change, not one update per push.
#[test]
fn updates_never_block_and_coalesce_behind_a_held_service() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let (got_tx, got_rx) = mpsc::channel::<(Option<String>, usize, usize)>();
    let updater = KsniUpdater::spawn(move |p: KsniPending| {
        let _ = got_tx.send((
            p.tooltip.clone(),
            p.checks.len(),
            p.icon.as_ref().map_or(0, |i| i.len()),
        ));
        // Every set waits for the gate, as a hung `Handle::update` would.
        let _ = gate_rx.recv();
    })
    .unwrap();

    updater.push(|p| p.tooltip = Some("first".into()));
    let first = got_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first.0.as_deref(), Some("first"));

    // The thread is now held. A burst of changes returns promptly.
    let t0 = Instant::now();
    for n in 0..1000u64 {
        updater.push(|p| p.tooltip = Some(format!("t{n}")));
        updater.push(|p| {
            p.checks.insert(n % 3, n % 2 == 0);
        });
    }
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
    assert!(got_rx.try_recv().is_err(), "nothing applied while held");

    gate_tx.send(()).unwrap();
    let second = got_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(second.0.as_deref(), Some("t999"), "only the newest tooltip");
    assert_eq!(second.1, 3, "one state per check mark");
    gate_tx.send(()).unwrap();
    assert!(
        got_rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "the burst was one set, not a queue"
    );

    // Closed: further pushes go nowhere.
    updater.close();
    updater.push(|p| p.tooltip = Some("late".into()));
    let _ = gate_tx.send(());
    assert!(got_rx.recv_timeout(Duration::from_millis(200)).is_err());
}

/// Issue #1520: `set_icon` and `set_tooltip` reach the service, the icon
/// converted to the ARGB a StatusNotifierItem carries.
#[test]
fn set_icon_and_set_tooltip_reach_the_service() {
    let (tray, rx) = tray_with_probe();
    let image = TrayIconImage::from_rgba(vec![10, 20, 30, 40, 50, 60, 70, 80], 2, 1).unwrap();
    tray.set_icon(&image).unwrap();
    let p = next(&rx);
    let icon = &p.icon.expect("an icon")[0];
    assert_eq!((icon.width, icon.height), (2, 1));
    assert_eq!(
        icon.data,
        [40, 10, 20, 30, 80, 50, 60, 70],
        "RGBA became ARGB"
    );
    tray.set_tooltip("Listening").unwrap();
    assert_eq!(next(&rx).tooltip.as_deref(), Some("Listening"));
    assert!(
        TrayIconImage::from_rgba(vec![0; 7], 2, 1).is_err(),
        "short pixels refused"
    );
}

/// Issue #1520: `set_menu` hands the new entries over and releases the
/// previous menu's callbacks and watchers at once; a check item's signal
/// written by the app (not a click) moves its mark through the update
/// thread, and stops doing so once its menu is replaced.
#[test]
fn set_menu_replaces_the_menu_and_its_watchers() {
    use rinch_core::reactive::Signal;

    let before = crate::menu::callback_count();
    let (tray, rx) = tray_with_probe();
    let on = Signal::new(false);
    tray.set_menu(Some(
        Menu::new()
            .item(MenuItem::checkbox("Mute", on))
            .item(MenuItem::new("Start").on_click(|| {})),
    ));
    let p = next(&rx);
    let entries = p.menu.expect("a menu");
    let Some(KsniMenuEntry::Item {
        toggle: Some(toggle),
        menu_id: Some(_),
        ..
    }) = entries.first()
    else {
        panic!("the checkbox entry: {entries:?}");
    };
    assert!(!toggle.checked);
    assert_eq!(crate::menu::callback_count(), before + 2);
    assert!(rx.try_recv().is_err(), "building the menu queued no mark");

    on.set(true);
    let p = next(&rx);
    assert_eq!(
        p.checks.get(&toggle.key),
        Some(&true),
        "the app write reached it"
    );

    tray.set_menu(Some(
        Menu::new().item(MenuItem::new("Stop").on_click(|| {})),
    ));
    let p = next(&rx);
    assert_eq!(p.menu.map(|m| m.len()), Some(1));
    assert_eq!(
        crate::menu::callback_count(),
        before + 1,
        "the old menu's callbacks were released"
    );
    on.set(false);
    assert!(
        rx.recv_timeout(std::time::Duration::from_millis(200))
            .is_err(),
        "the old menu's watcher is gone"
    );
    drop(tray);
    assert_eq!(crate::menu::callback_count(), before);
}

/// Issue #1520: a toggle's watcher only subscribes on its first run — the
/// entries were built with that state — so watching a fresh menu (as
/// `build` does, right after the service registered) sends nothing.
#[test]
fn watching_a_fresh_menu_sends_nothing_until_a_write() {
    use rinch_core::reactive::Signal;
    let (tx, rx) = std::sync::mpsc::channel();
    let updates = Rc::new(
        KsniUpdater::spawn(move |p| {
            let _ = tx.send(p);
        })
        .unwrap(),
    );
    let on = Signal::new(true);
    let (_entries, mut registration, toggles) =
        convert_menu_to_ksni_entries(Menu::new().item(MenuItem::checkbox("Mute", on)));
    watch_ksni_toggles(&mut registration, toggles, &updates);
    assert!(
        rx.recv_timeout(std::time::Duration::from_millis(200))
            .is_err()
    );
    on.set(false);
    assert_eq!(
        next(&rx).checks.values().copied().collect::<Vec<_>>(),
        [false]
    );
}

/// Dropping a tray ends its update thread; set_menu spawns none.
///
/// The thread is the only other holder of its updater's shared state, so
/// the state is freed exactly when the thread has ended. (The review's
/// version counted `rinch-tray-update` threads process-wide, which races
/// with other tests' trays running in parallel.)
#[test]
fn review_1527_update_threads_do_not_leak() {
    let mut ends = Vec::new();
    for _ in 0..20 {
        let (tray, rx) = tray_with_probe();
        let shared = Arc::downgrade(&tray.updates.as_ref().unwrap().shared);
        for n in 0..10 {
            tray.set_menu(Some(
                Menu::new().item(MenuItem::new(format!("i{n}")).on_click(|| {})),
            ));
        }
        let _ = next(&rx);
        assert_eq!(
            shared.strong_count(),
            2,
            "one thread per tray, none per set_menu"
        );
        drop(tray);
        ends.push(shared);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while ends.iter().any(|w| w.strong_count() > 0) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        ends.iter().all(|w| w.strong_count() == 0),
        "every update thread ended"
    );
}

/// Issue #1520, live: a burst of icon and tooltip swaps on a real tray
/// returns at once and lands — the item's `ToolTip` reads the last tooltip
/// back over D-Bus and its `Title` stays the tray id. Needs a session bus with a StatusNotifierWatcher (a
/// KDE session); `cargo test -p rinch --features system-tray --lib
/// tray::tests::update::live_runtime -- --ignored`.
#[test]
#[ignore = "needs a live D-Bus session with a StatusNotifierWatcher"]
fn live_runtime_swaps_reach_the_status_notifier_item() {
    use std::time::{Duration, Instant};
    let red = TrayIconImage::from_rgba([255, 0, 0, 255].repeat(16 * 16), 16, 16).unwrap();
    let blue = TrayIconImage::from_rgba([0, 0, 255, 255].repeat(16 * 16), 16, 16).unwrap();
    let tray = TrayIconBuilder::new()
        .with_tooltip("rinch #1520 probe")
        .with_icon(red.clone())
        .build()
        .expect("the tray builds");
    let t0 = Instant::now();
    for n in 0..200 {
        tray.set_icon(if n % 2 == 0 { &blue } else { &red })
            .unwrap();
        tray.set_tooltip(format!("swap {n}")).unwrap();
    }
    let took = t0.elapsed();
    eprintln!("200 swaps returned in {took:?}");
    assert!(took < Duration::from_millis(200), "{took:?}");
    let ours = format!("StatusNotifierItem-{}-", std::process::id());
    let title = || {
        let out = std::process::Command::new("busctl")
            .args([
                "--user",
                "get-property",
                "org.kde.StatusNotifierWatcher",
                "/StatusNotifierWatcher",
                "org.kde.StatusNotifierWatcher",
                "RegisteredStatusNotifierItems",
            ])
            .output()
            .ok()?;
        let listed = String::from_utf8_lossy(&out.stdout).into_owned();
        let entry = listed.split('"').find(|e| e.contains(&ours))?.to_string();
        let (service, path) = entry.split_once('/')?;
        let out = std::process::Command::new("busctl")
            .args([
                "--user",
                "get-property",
                service,
                &format!("/{path}"),
                "org.kde.StatusNotifierItem",
                "ToolTip",
            ])
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let mut seen = None;
    for _ in 0..40 {
        seen = title();
        if seen.as_deref().is_some_and(|t| t.contains("swap 199")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        seen.as_deref().is_some_and(|t| t.contains("swap 199")),
        "the last tooltip reached the item: {seen:?}"
    );
    drop(tray);
}
