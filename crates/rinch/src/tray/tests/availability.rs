//! Issue #3114: `TrayIcon::available` follows the tray as it comes and goes.
//! Issue #3119: and it is true only once the watcher has taken the item.
//!
//! Each test runs a child process on a private `dbus-daemon` ([`bus`]), which
//! serves the fake StatusNotifierWatchers below itself, over zbus.

use super::*;
use std::time::{Duration, Instant};
use zbus::object_server::SignalEmitter;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

/// How a [`Watcher`] writes the items it has taken in
/// `RegisteredStatusNotifierItems`.
#[derive(Clone, Copy)]
enum Listing {
    /// KDE's: the service name the item gave, then its path.
    Given,
    /// GNOME's extension's: the unique name of the connection that owns it.
    Unique,
}

/// A StatusNotifierWatcher that takes items, lists them, and says so.
struct Watcher {
    listing: Listing,
    items: Vec<String>,
    /// How many it takes; the rest it answers and ignores.
    room: usize,
}

impl Watcher {
    fn new(listing: Listing) -> Self {
        Self {
            listing,
            items: Vec::new(),
            room: usize::MAX,
        }
    }
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(
        &mut self,
        service: &str,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        if self.items.len() >= self.room {
            return;
        }
        let bus = match self.listing {
            Listing::Given => service.to_owned(),
            Listing::Unique => {
                let dbus = zbus::fdo::DBusProxy::new(conn).await.unwrap();
                let owner = dbus.get_name_owner(service.try_into().unwrap()).await;
                let sender = header.sender().map(|s| s.to_string());
                owner.map(|o| o.to_string()).ok().or(sender).unwrap()
            }
        };
        let entry = format!("{bus}/StatusNotifierItem");
        self.items.push(entry.clone());
        Self::status_notifier_item_registered(&emitter, &entry)
            .await
            .unwrap();
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.clone()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;
}

/// A watcher whose main loop hangs once it has its name. It still answers
/// `Peer.Ping`, as GDBus and Qt do off their main threads (zbus answers it in
/// its object server), and nothing else.
struct HungWatcher;

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl HungWatcher {
    async fn register_status_notifier_item(&self, _service: &str) {
        std::future::pending::<()>().await
    }

    #[zbus(property)]
    async fn registered_status_notifier_items(&self) -> Vec<String> {
        std::future::pending().await
    }

    #[zbus(property)]
    async fn is_status_notifier_host_registered(&self) -> bool {
        std::future::pending().await
    }
}

/// A watcher that answers, but hangs on the item's registration: it never
/// takes it.
struct DeafWatcher;

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl DeafWatcher {
    async fn register_status_notifier_item(&self, _service: &str) {
        std::future::pending::<()>().await
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        Vec::new()
    }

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

/// Wait for `tray` to say `want` for a while on end.
fn settles(tray: &TrayIcon, want: bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut since = Instant::now();
    while since.elapsed() < Duration::from_millis(500) {
        rinch_core::drain_main_callbacks();
        if tray.available() != want {
            since = Instant::now();
        }
        assert!(Instant::now() < deadline, "available() never stayed {want}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `available()` must never have been `true` since the last call.
fn never_true(tray: &TrayIcon, what: &str) {
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        rinch_core::drain_main_callbacks();
        assert!(!tray.available(), "available() under {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_tray_follows_the_watcher() {
    let bus = bus::PrivateBus::start("availability");
    let out = bus::run_child("availability::child", "watcher", "GNOME", &bus);
    assert!(out.contains("CHILD-DONE"), "{out}");
}

#[test]
fn on_plasma_a_tray_follows_the_panel_too() {
    let bus = bus::PrivateBus::start("availability-plasma");
    let out = bus::run_child("availability::child", "plasma", "KDE", &bus);
    assert!(out.contains("CHILD-DONE"), "{out}");
}

/// Issue #3119: a watcher that answers `Peer.Ping` and nothing else, or that
/// answers but never takes the item, has no icon to show. At `cc4a3ba5` both
/// read as available: a ping was taken for a live watcher, and ksni's
/// `watcher_online` (before it registers) for a registered item.
#[test]
fn a_watcher_that_has_not_taken_the_item_is_no_tray() {
    let bus = bus::PrivateBus::start("availability-hung");
    let out = bus::run_child("availability::child", "hung", "GNOME", &bus);
    assert!(out.contains("CHILD-DONE"), "{out}");
}

/// Issue #3119: GNOME's extension lists an item by the unique name of the
/// connection that owns it, not the name the item gave.
#[test]
fn an_item_listed_by_its_connection_counts() {
    let bus = bus::PrivateBus::start("availability-unique");
    let out = bus::run_child("availability::child", "unique", "GNOME", &bus);
    assert!(out.contains("CHILD-DONE"), "{out}");
}

/// Each tray answers for its own item: with a watcher that took only the
/// first, the second tray of the process is not available, and the first
/// still is.
#[test]
fn each_tray_answers_for_its_own_item() {
    let bus = bus::PrivateBus::start("availability-two");
    let out = bus::run_child("availability::child", "two", "GNOME", &bus);
    assert!(out.contains("CHILD-DONE"), "{out}");
}

/// #3586: two trays built at once on a watcher that never takes an item
/// each give up within `BUILD_WAIT`. Spawns go one at a time, and at
/// `e252278f` the second build waited out the first's spawn before its own
/// began: about twice the wait the user guide promises.
#[test]
fn trays_built_at_once_share_the_wait() {
    let bus = bus::PrivateBus::start("availability-contended");
    let out = bus::run_child("availability::child", "contended", "GNOME", &bus);
    assert!(out.contains("CHILD-DONE"), "{out}");
}

/// Runs only as the child of the tests above.
#[test]
fn child() {
    const MODES: [&str; 6] = ["watcher", "plasma", "hung", "unique", "two", "contended"];
    let mode = match std::env::var("RINCH_2474_CHILD") {
        Ok(mode) if MODES.contains(&mode.as_str()) => mode,
        _ => return,
    };
    rinch_core::mark_host_thread();
    // The bus's other side: a thread of its own serves it.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    // zbus starts tasks outside `block_on` too.
    let _entered = rt.enter();
    let session = || rt.block_on(zbus::Connection::session()).unwrap();
    let conn = session();
    // From here on calls are answered, if only with an error.
    let server = conn.object_server();
    let own = |conn: &zbus::Connection, name: &'static str| {
        rt.block_on(conn.request_name(name)).unwrap();
    };
    let lose = |conn: &zbus::Connection, name: &'static str| {
        assert!(rt.block_on(conn.release_name(name)).unwrap());
    };

    match mode.as_str() {
        "watcher" => {
            let frozen = session();
            let tray = TrayIconBuilder::new().build().expect("the tray builds");
            assert!(!tray.available(), "no watcher");

            // Reactive: an effect hears of every change.
            let heard = Rc::new(RefCell::new(Vec::new()));
            let theirs = Rc::clone(&heard);
            let tray = Rc::new(tray);
            let read = Rc::clone(&tray);
            let effect =
                rinch_core::Effect::new(move || theirs.borrow_mut().push(read.available()));

            // A frozen one: it has the name and answers nothing.
            rt.block_on(frozen.request_name(WATCHER)).unwrap();
            settles(&tray, false);
            rt.block_on(frozen.close()).unwrap();

            // A watcher that has no object to register with.
            own(&conn, WATCHER);
            settles(&tray, false);
            lose(&conn, WATCHER);

            // One that takes the item.
            rt.block_on(server.at(WATCHER_PATH, Watcher::new(Listing::Given)))
                .unwrap();
            own(&conn, WATCHER);
            becomes(&tray, true);
            settles(&tray, true);
            lose(&conn, WATCHER);
            becomes(&tray, false);
            own(&conn, WATCHER);
            becomes(&tray, true);
            assert!(heard.borrow().ends_with(&[false, true, false, true]));

            // Built while there is one: true when `build` returns.
            let second = TrayIconBuilder::new().build().expect("the tray builds");
            assert!(second.available(), "a watcher that took the item");
            effect.dispose();
            drop(second);
        }
        "plasma" => {
            const PANEL: &str = "org.kde.StatusNotifierHost-7";
            rt.block_on(server.at(WATCHER_PATH, Watcher::new(Listing::Given)))
                .unwrap();
            own(&conn, WATCHER);
            let tray = TrayIconBuilder::new().build().expect("the tray builds");
            assert!(!tray.available(), "a watcher and no panel");
            own(&conn, PANEL);
            becomes(&tray, true);
            lose(&conn, PANEL);
            becomes(&tray, false);
            own(&conn, PANEL);
            becomes(&tray, true);
        }
        "hung" => {
            let tray = TrayIconBuilder::new().build().expect("the tray builds");
            assert!(!tray.available(), "no watcher");

            // Hangs as it appears: it answers a ping, and nothing else.
            let hung = session();
            rt.block_on(hung.object_server().at(WATCHER_PATH, HungWatcher))
                .unwrap();
            own(&hung, WATCHER);
            let ping = rt.block_on(conn.call_method(
                Some(WATCHER),
                WATCHER_PATH,
                Some("org.freedesktop.DBus.Peer"),
                "Ping",
                &(),
            ));
            assert!(ping.is_ok(), "the hung watcher answers a ping: {ping:?}");
            never_true(&tray, "a hung watcher");
            rt.block_on(hung.close()).unwrap();
            becomes(&tray, false);

            // Answers, but does not take the item.
            let deaf = session();
            rt.block_on(deaf.object_server().at(WATCHER_PATH, DeafWatcher))
                .unwrap();
            own(&deaf, WATCHER);
            never_true(&tray, "a watcher that did not take the item");
            rt.block_on(deaf.close()).unwrap();

            // And one that takes it.
            rt.block_on(server.at(WATCHER_PATH, Watcher::new(Listing::Given)))
                .unwrap();
            own(&conn, WATCHER);
            becomes(&tray, true);
        }
        "unique" => {
            rt.block_on(server.at(WATCHER_PATH, Watcher::new(Listing::Unique)))
                .unwrap();
            own(&conn, WATCHER);
            let tray = TrayIconBuilder::new().build().expect("the tray builds");
            assert!(tray.available(), "listed by its connection's name");
            lose(&conn, WATCHER);
            becomes(&tray, false);
            own(&conn, WATCHER);
            becomes(&tray, true);
        }
        "two" => {
            let watcher = Watcher {
                room: 1,
                ..Watcher::new(Listing::Given)
            };
            rt.block_on(server.at(WATCHER_PATH, watcher)).unwrap();
            own(&conn, WATCHER);
            let first = TrayIconBuilder::new().build().expect("the tray builds");
            assert!(first.available(), "the watcher took the first");
            let second = TrayIconBuilder::new().build().expect("the tray builds");
            assert!(!second.available(), "the watcher took only the first");
            settles(&second, false);
            assert!(first.available());
            drop(first);
            settles(&second, false);
        }
        "contended" => {
            rt.block_on(server.at(WATCHER_PATH, DeafWatcher)).unwrap();
            own(&conn, WATCHER);
            let start = Instant::now();
            let builds: Vec<_> = (0..2)
                .map(|_| {
                    std::thread::spawn(move || {
                        let built = TrayIconBuilder::new().build().map(drop);
                        (built.err().map(|e| e.to_string()), start.elapsed())
                    })
                })
                .collect();
            for build in builds {
                let (error, took) = build.join().unwrap();
                let error = error.expect("a watcher that never takes the item");
                assert!(error.contains("within 5.0 s"), "{error}");
                assert!(
                    took < BUILD_WAIT + Duration::from_millis(1500),
                    "a build took {took:?}: {error}"
                );
            }
        }
        _ => unreachable!(),
    }
    eprintln!("CHILD-DONE");
}
