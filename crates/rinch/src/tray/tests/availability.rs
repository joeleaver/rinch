//! Issue #3114: `TrayIcon::available` follows the tray as it comes and goes.

use super::*;
use std::time::{Duration, Instant};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// A StatusNotifierWatcher that takes every item.
struct Watcher;

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, _service: &str) {}

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
}

/// Wait for `tray` to say `want`, as the app's main loop would hear of it.
fn becomes(tray: &TrayIcon, want: bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while tray.available() != want {
        assert!(Instant::now() < deadline, "available() never became {want}");
        std::thread::sleep(Duration::from_millis(10));
        rinch_core::drain_main_callbacks();
    }
}

/// Wait for `tray` to say `want` for a while on end. (It may say otherwise
/// just before: ksni tells of a watcher before it has registered with it.)
fn settles(tray: &TrayIcon, want: bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut since = Instant::now();
    while since.elapsed() < Duration::from_millis(300) {
        rinch_core::drain_main_callbacks();
        if tray.available() != want {
            since = Instant::now();
        }
        assert!(Instant::now() < deadline, "available() never stayed {want}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_tray_follows_the_watcher() {
    if let Some(bus) = bus::PrivateBus::start("availability") {
        let out = bus::run_child("availability::child", "watcher", "GNOME", &bus);
        assert!(out.contains("CHILD-DONE"), "{out}");
    }
}

#[test]
fn on_plasma_a_tray_follows_the_panel_too() {
    if let Some(bus) = bus::PrivateBus::start("availability-plasma") {
        let out = bus::run_child("availability::child", "plasma", "KDE", &bus);
        assert!(out.contains("CHILD-DONE"), "{out}");
    }
}

/// Runs only as the child of the tests above.
#[test]
fn child() {
    let mode = match std::env::var("RINCH_2474_CHILD") {
        Ok(mode) if mode == "watcher" || mode == "plasma" => mode,
        _ => return,
    };
    rinch_core::mark_host_thread();
    // The bus's other side: a thread of its own serves it.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    // zbus starts tasks outside `block_on` too.
    let _entered = rt.enter();
    let conn = rt.block_on(zbus::Connection::session()).unwrap();
    let frozen = rt.block_on(zbus::Connection::session()).unwrap();
    // From here on calls are answered, if only with an error.
    let server = conn.object_server();
    let own = |name: &'static str| {
        rt.block_on(conn.request_name(name)).unwrap();
    };
    let lose = |name: &'static str| {
        assert!(rt.block_on(conn.release_name(name)).unwrap());
    };

    if mode == "watcher" {
        let tray = TrayIconBuilder::new().build().expect("the tray builds");
        assert!(!tray.available(), "no watcher");

        // Reactive: an effect hears of every change.
        let heard = Rc::new(RefCell::new(Vec::new()));
        let theirs = Rc::clone(&heard);
        let tray = Rc::new(tray);
        let read = Rc::clone(&tray);
        let effect = rinch_core::Effect::new(move || theirs.borrow_mut().push(read.available()));

        // A frozen one: it has the name and answers nothing.
        rt.block_on(frozen.request_name(WATCHER)).unwrap();
        settles(&tray, false);
        rt.block_on(frozen.close()).unwrap();

        // A watcher that has no object to register with.
        own(WATCHER);
        settles(&tray, false);
        lose(WATCHER);

        // One that takes the item.
        rt.block_on(server.at("/StatusNotifierWatcher", Watcher))
            .unwrap();
        own(WATCHER);
        becomes(&tray, true);
        settles(&tray, true);
        lose(WATCHER);
        becomes(&tray, false);
        own(WATCHER);
        becomes(&tray, true);
        assert!(heard.borrow().ends_with(&[false, true, false, true]));

        // Built while there is one: true without a change.
        let second = TrayIconBuilder::new().build().expect("the tray builds");
        becomes(&second, true);
        effect.dispose();
        drop(second);
    } else {
        const PANEL: &str = "org.kde.StatusNotifierHost-7";
        rt.block_on(server.at("/StatusNotifierWatcher", Watcher))
            .unwrap();
        own(WATCHER);
        let tray = TrayIconBuilder::new().build().expect("the tray builds");
        assert!(!tray.available(), "a watcher and no panel");
        own(PANEL);
        becomes(&tray, true);
        lose(PANEL);
        becomes(&tray, false);
        own(PANEL);
        becomes(&tray, true);
    }
    eprintln!("CHILD-DONE");
}
