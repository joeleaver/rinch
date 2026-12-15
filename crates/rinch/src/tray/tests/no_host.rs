use super::*;

/// Issue #2474: on a session bus with no StatusNotifierWatcher (an app
/// started before its desktop's tray host, an isolated session), the
/// tray builds, and registers once a watcher appears. At HEAD `build()`
/// returned `CreateFailed("… ServiceUnknown …")` and ui-zoo-desktop
/// panicked on it.
///
/// The child runs on a private `dbus-daemon` of its own (ksni connects to
/// `DBUS_SESSION_BUS_ADDRESS`, a process-wide setting). The watcher that
/// appears later is [`LateWatcher`], served by the child itself over zbus,
/// so both halves run wherever the test does: it needs nothing beyond the
/// daemon (#3418; it used to be a Python script, and the half was skipped,
/// passing, on a host without python3-gi).
#[test]
fn a_tray_builds_without_a_watcher_and_registers_when_one_appears() {
    let bus = bus::PrivateBus::start("default");
    let out = bus::run_child("no_host::no_host_child", "default", "", &bus);
    assert!(out.contains("CHILD-BUILT-OK"), "{out}");
    assert!(out.contains("CHILD-REGISTERED"), "{out}");
}

/// A StatusNotifierWatcher that tells the child of each item registered
/// with it: the service name given, and the unique name of the connection
/// that called.
pub(super) struct LateWatcher {
    pub(super) registered: std::sync::mpsc::Sender<(String, Option<String>)>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl LateWatcher {
    fn register_status_notifier_item(
        &self,
        service: &str,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) {
        let sender = header.sender().map(|s| s.to_string());
        let _ = self.registered.send((service.to_owned(), sender));
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
}

/// Issue #2474: with `wait_for_host(false)` a missing host is its own
/// error, `TrayError::NoHost`, not `CreateFailed`.
#[test]
fn without_waiting_a_missing_host_is_no_host() {
    let bus = bus::PrivateBus::start("strict");
    let out = bus::run_child("no_host::no_host_child", "strict", "", &bus);
    assert!(out.contains("CHILD-NO-HOST"), "{out}");
}

/// Runs only as the child of the tests above (`RINCH_2474_CHILD` set).
#[test]
fn no_host_child() {
    use std::time::Duration;

    let Ok(mode) = std::env::var("RINCH_2474_CHILD") else {
        return;
    };
    match mode.as_str() {
        "default" => {
            let tray = TrayIconBuilder::new()
                .with_tooltip("rinch #2474 probe")
                .with_menu(Menu::new().item(MenuItem::new("p").on_click(|| {})))
                .build();
            let tray = match tray {
                Ok(t) => t,
                Err(e) => panic!("build failed with no watcher on the bus: {e}"),
            };
            eprintln!("CHILD-BUILT-OK");
            // The watcher appears only now, on a connection of the child's
            // own, served by a runtime thread (zbus starts tasks outside
            // `block_on` too).
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap();
            let _entered = rt.enter();
            let conn = rt.block_on(zbus::Connection::session()).unwrap();
            let (registered, heard) = std::sync::mpsc::channel();
            rt.block_on(
                conn.object_server()
                    .at("/StatusNotifierWatcher", LateWatcher { registered }),
            )
            .unwrap();
            rt.block_on(conn.request_name("org.kde.StatusNotifierWatcher"))
                .unwrap();
            let (service, sender) = heard
                .recv_timeout(Duration::from_secs(10))
                .expect("the item never registered with the new watcher");
            // The tray's own item: ksni names it
            // `org.kde.StatusNotifierItem-<pid>-<n>`, and the connection
            // that registered it is the one that owns that name (#3424).
            let instance = service
                .strip_prefix(&format!(
                    "org.kde.StatusNotifierItem-{}-",
                    std::process::id()
                ))
                .unwrap_or_else(|| panic!("not this process's item: {service}"));
            assert!(
                instance.parse::<usize>().is_ok_and(|n| n > 0),
                "not an item instance number: {service}"
            );
            let dbus = rt.block_on(zbus::fdo::DBusProxy::new(&conn)).unwrap();
            let owner = rt
                .block_on(dbus.get_name_owner(service.as_str().try_into().unwrap()))
                .unwrap_or_else(|e| panic!("nobody owns {service}: {e}"));
            assert_eq!(
                sender.as_deref(),
                Some(owner.as_str()),
                "{service} was registered by a connection that does not own it"
            );
            assert_ne!(
                conn.unique_name().map(|n| n.as_str()),
                Some(owner.as_str()),
                "{service} is owned by the watcher's own connection"
            );
            eprintln!("CHILD-REGISTERED");
            drop(tray);
        }
        "strict" => {
            let before = crate::menu::callback_count();
            match TrayIconBuilder::new()
                .with_menu(Menu::new().item(MenuItem::new("p").on_click(|| {})))
                .wait_for_host(false)
                .build()
            {
                Err(TrayError::NoHost(msg)) => {
                    assert!(msg.contains("ServiceUnknown"), "{msg}");
                    eprintln!("CHILD-NO-HOST");
                }
                Err(e) => panic!("not NoHost: {e:?}"),
                Ok(_) => panic!("built with no host and wait_for_host(false)"),
            }
            assert_eq!(
                crate::menu::callback_count(),
                before,
                "a failed build keeps no callbacks"
            );
        }
        other => panic!("unknown child mode {other}"),
    }
}
