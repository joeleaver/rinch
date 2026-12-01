use super::*;

/// Issue #377 (1), without a D-Bus session: dropping a `TrayIcon` shuts its
/// service down — once — and does so while the menu callbacks are still
/// registered, so the icon never outlives its items.
///
/// The live fixture below is what shows `shutdown` actually removes the
/// icon; this one pins that the drop calls it, and the order.
#[test]
fn dropping_the_tray_shuts_the_service_down_before_releasing_the_callbacks() {
    use std::cell::Cell;
    use std::rc::Rc;

    struct Probe {
        shutdowns: Rc<Cell<u32>>,
        callbacks_at_shutdown: Rc<Cell<Option<usize>>>,
    }
    impl TrayService for Probe {
        fn shutdown(&self) -> Shutdown {
            self.shutdowns.set(self.shutdowns.get() + 1);
            self.callbacks_at_shutdown
                .set(Some(crate::menu::callback_count()));
            Shutdown::Closed
        }
    }

    let before = crate::menu::callback_count();
    let (_entries, registration, _) = convert_menu_to_ksni_entries(
        Menu::new()
            .item(MenuItem::new("a").on_click(|| {}))
            .item(MenuItem::new("b").on_click(|| {})),
    );
    let shutdowns = Rc::new(Cell::new(0));
    let callbacks_at_shutdown = Rc::new(Cell::new(None));
    let tray = TrayIcon {
        service: Some(Box::new(Probe {
            shutdowns: shutdowns.clone(),
            callbacks_at_shutdown: callbacks_at_shutdown.clone(),
        })),
        updates: None,
        _menu: RefCell::new(Some(registration)),
        _activate: None,
        availability: Availability::fixed(true),
    };
    assert_eq!(
        shutdowns.get(),
        0,
        "nothing shuts down while the handle lives"
    );

    drop(tray);

    assert_eq!(
        shutdowns.get(),
        1,
        "the drop shuts the service down exactly once"
    );
    assert_eq!(
        callbacks_at_shutdown.get(),
        Some(before + 2),
        "the service is shut down while its callbacks are still registered"
    );
    assert_eq!(
        crate::menu::callback_count(),
        before,
        "and the callbacks are released after"
    );
}

/// The bounded half of the drop (review of #1054, F1): a service that has
/// not closed within the bound does not have its callbacks released under
/// it. They stay registered until it reports, and the next tray build or
/// drop on the thread releases them then — whether it reports by sending or
/// by its helper going away.
#[test]
fn a_shutdown_that_outlasts_the_bound_keeps_the_callbacks_until_it_closes() {
    use std::cell::RefCell;

    struct Slow(RefCell<Option<std::sync::mpsc::Receiver<()>>>);
    impl TrayService for Slow {
        fn shutdown(&self) -> Shutdown {
            Shutdown::Pending(self.0.borrow_mut().take().expect("shut down once"))
        }
    }
    fn tray(items: usize, closed: std::sync::mpsc::Receiver<()>) -> TrayIcon {
        let mut menu = Menu::new();
        for i in 0..items {
            menu = menu.item(MenuItem::new(format!("i{i}")).on_click(|| {}));
        }
        let (_entries, registration, _) = convert_menu_to_ksni_entries(menu);
        TrayIcon {
            service: Some(Box::new(Slow(RefCell::new(Some(closed))))),
            updates: None,
            _menu: RefCell::new(Some(registration)),
            _activate: None,
            availability: Availability::fixed(true),
        }
    }

    let before = crate::menu::callback_count();
    let (tx_a, rx_a) = std::sync::mpsc::channel();
    let (tx_b, rx_b) = std::sync::mpsc::channel();
    drop(tray(2, rx_a));
    drop(tray(3, rx_b));
    assert_eq!(
        crate::menu::callback_count(),
        before + 5,
        "a pending shutdown keeps its callbacks registered"
    );

    release_closed_parked();
    assert_eq!(
        crate::menu::callback_count(),
        before + 5,
        "nothing has closed yet"
    );

    tx_a.send(()).unwrap();
    release_closed_parked();
    assert_eq!(
        crate::menu::callback_count(),
        before + 3,
        "the closed one is released, the pending one kept"
    );

    // A helper that ends without reporting (it panicked) counts as closed.
    drop(tx_b);
    release_closed_parked();
    assert_eq!(crate::menu::callback_count(), before);
}

/// Review of #1054, F1, live on a private bus: dropping a tray whose
/// watcher has stopped answering returns within the bound, keeping its
/// callbacks. At bd2719ae (an unbounded join) the drop never returned.
///
/// Recipe (needs python3-gi; the bus is an isolated session's,
/// `scripts/isolated-session.sh`, issue #2429; the test binary path is
/// whatever cargo printed):
///
/// ```text
/// cargo test -p rinch --features system-tray --lib --no-run
/// scripts/isolated-session.sh -- bash -c 'python3 -I crates/rinch/tests/fixtures/hung_sni_watcher.py & sleep 1;
///   <test bin> tray::tests::shutdown::live_dropping_a_tray_under_a_hung_watcher_is_bounded --include-ignored --nocapture'
/// ```
///
/// Run on the real session bus instead it also passes, trivially (a
/// healthy watcher answers at once); the `pending` it prints says which
/// case ran.
#[test]
#[ignore = "needs a private bus running tests/fixtures/hung_sni_watcher.py"]
fn live_dropping_a_tray_under_a_hung_watcher_is_bounded() {
    use std::time::{Duration, Instant};

    let before = crate::menu::callback_count();
    let t = TrayIconBuilder::new()
        .with_menu(Menu::new().item(MenuItem::new("p").on_click(|| {})))
        .build()
        .expect("builds");
    // Let the fake watcher cycle its name, so ksni is parked in a
    // registration call that will never be answered.
    std::thread::sleep(Duration::from_millis(1500));
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(10));
        eprintln!("HUNG: the drop is still blocked after 10 s");
        std::process::exit(3);
    });
    let t0 = Instant::now();
    drop(t);
    let took = t0.elapsed();
    let pending = crate::menu::callback_count() - before;
    eprintln!("drop returned after {took:?}; callbacks kept: {pending}");
    assert!(
        took < SHUTDOWN_WAIT + Duration::from_millis(500),
        "{took:?}"
    );
    if took >= SHUTDOWN_WAIT {
        assert_eq!(
            pending, 1,
            "a timed-out drop keeps the callbacks registered"
        );
    }
}

/// Issue #377 (1), live: a dropped `TrayIcon` must take its icon with it.
///
/// Needs a session bus with a StatusNotifierWatcher and a registered host
/// (a KDE session does), and `busctl`, so it is `#[ignore]`d; run it with
/// `cargo test -p rinch --features system-tray --lib tray::tests::shutdown::live_a_dropped -- --ignored`.
/// It puts an icon in the real tray for well under a second.
///
/// ksni registers the item under its well-known name
/// `org.freedesktop.StatusNotifierItem-{pid}-{n}`, which the watcher lists in
/// `RegisteredStatusNotifierItems` until that name's owner goes away.
#[test]
#[ignore = "needs a live D-Bus session with a StatusNotifierWatcher"]
fn live_a_dropped_tray_leaves_the_status_notifier_watcher() {
    fn ours() -> usize {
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
            .expect("busctl runs");
        assert!(out.status.success(), "busctl: {out:?}");
        let needle = format!("StatusNotifierItem-{}-", std::process::id());
        String::from_utf8_lossy(&out.stdout)
            .matches(&needle)
            .count()
    }
    fn wait_for(want: usize) -> usize {
        let mut seen = ours();
        for _ in 0..60 {
            if seen == want {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            seen = ours();
        }
        seen
    }

    assert_eq!(ours(), 0, "no tray of ours before the build");
    let tray = TrayIconBuilder::new()
        .with_tooltip("rinch #377 probe")
        .with_menu(Menu::new().item(MenuItem::new("probe").on_click(|| {})))
        .build()
        .expect("the tray builds");
    // Positive control: the instrument sees our item while the handle lives.
    assert_eq!(wait_for(1), 1, "the watcher lists the live tray");

    drop(tray);
    assert_eq!(wait_for(0), 0, "the dropped tray is still registered");
}
