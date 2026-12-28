//! #3893: what reaches an app from beside its windows' ordinary input, with
//! the interface on a thread of its own: a dropped file, a global hotkey, the
//! tray's activation and menu, and an assistive technology's action. Each is
//! done from outside the app, on a **private** Xvfb and a **private** D-Bus
//! where the test plays the tray host and the accessibility registry, and each
//! must run its callback on the interface thread.
//!
//! The hotkey, the tray and accessibility are tried where their features are
//! on, accessibility only without the tray: `ksni` (and `file-dialogs`' rfd)
//! puts the build's zbus in its tokio mode, where `accesskit_unix`, built for
//! the other, panics on its own thread, with an interface thread or without. CI
//! runs both builds.
//!
//! The software renderer draws, so no GPU is touched. Without Xvfb on `PATH`
//! (or at `$RINCH_XVFB`) it says so and passes, unless `RINCH_REQUIRE_XVFB` is
//! set and not empty.
//!
//! **A program of its own**: `harness = false`: winit wants the event loop on
//! the process's main thread, and a process has one interface thread.

#[cfg(all(target_os = "linux", feature = "windowing"))]
#[path = "support/private_x.rs"]
mod private_x;

#[cfg(all(target_os = "linux", feature = "windowing"))]
#[path = "support/xdnd.rs"]
mod xdnd;

#[cfg(all(target_os = "linux", feature = "windowing"))]
mod linux {
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::thread::ThreadId;
    use std::time::Duration;

    use super::private_x::PrivateX;
    use super::xdnd;
    use rinch::prelude::*;
    use rinch_core::test_dbus::PrivateBus;
    use x11rb::connection::Connection;
    use x11rb::rust_connection::RustConnection;
    use zbus::zvariant::OwnedObjectPath;
    #[cfg(all(
        feature = "a11y",
        not(any(feature = "system-tray", feature = "file-dialogs"))
    ))]
    use zbus::zvariant::OwnedValue;
    #[cfg(feature = "system-tray")]
    use zbus::zvariant::Value;

    /// Long enough that only a hang reaches it.
    const HANG: Duration = Duration::from_secs(60);
    const TITLE: &str = "interface-thread-services-3893";

    /// What happened, and on which thread.
    type Said = (String, ThreadId);
    static SAY: Mutex<Option<Sender<Said>>> = Mutex::new(None);

    fn say(what: impl Into<String>) {
        let to = SAY.lock().unwrap();
        let said = (what.into(), std::thread::current().id());
        to.as_ref().expect("the test listens").send(said).unwrap();
    }

    thread_local! {
        /// What lives as long as the interface.
        static KEPT: std::cell::RefCell<Vec<Box<dyn std::any::Any>>> = const {
            std::cell::RefCell::new(Vec::new())
        };
    }

    #[cfg(any(feature = "system-tray", feature = "global-hotkeys"))]
    fn keep(it: impl std::any::Any) {
        KEPT.with(|k| k.borrow_mut().push(Box::new(it)));
    }

    #[component]
    fn page() -> NodeHandle {
        #[cfg(feature = "system-tray")]
        {
            use rinch::menu::{Menu, MenuItem};
            let menu = Menu::new().item(MenuItem::new("Do it").on_click(|| say("tray menu")));
            let tray = rinch::tray::TrayIconBuilder::new()
                .with_id("services-3893")
                .with_icon_rgba(vec![255; 4 * 16 * 16], 16, 16)
                .unwrap()
                .on_activate(|| say("tray activated"))
                .with_menu(menu)
                .build();
            keep(tray.expect("a tray icon"));
        }
        #[cfg(feature = "global-hotkeys")]
        keep(
            rinch::hotkey::register("Ctrl+Shift+F9", |event| {
                say(format!("hotkey {:?}", event.state));
            })
            .expect("a hotkey"),
        );
        set_timeout(0, || say("started"));
        rsx! {
            div {
                style: "width: 100vw; height: 100vh;",
                ondropfiles: |files: Vec<LocalFile>| say(format!("dropped {}", files[0].name())),
                button { onclick: || say("pushed"), "Push" }
            }
        }
    }

    struct Heard {
        from: Receiver<Said>,
        interface: ThreadId,
    }

    impl Heard {
        fn expect(&self, wanted: &str) {
            let heard = self.from.recv_timeout(HANG);
            let (what, on) = heard.unwrap_or_else(|e| panic!("{wanted:?} never came ({e})"));
            assert_eq!(what, wanted);
            assert_eq!(
                on, self.interface,
                "{wanted:?} runs on the interface thread"
            );
        }
    }

    // ── The desktop's side of the bus ───────────────────────────────────────

    /// The tray host: says which item was registered.
    struct Watcher(Sender<String>);

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        fn register_status_notifier_item(
            &self,
            service: &str,
            #[zbus(header)] header: zbus::message::Header<'_>,
        ) {
            let from = header.sender().map(ToString::to_string);
            let _ = self.0.send(if service.starts_with('/') {
                from.expect("a sender")
            } else {
                service.to_owned()
            });
        }
        #[zbus(property)]
        fn registered_status_notifier_items(&self) -> Vec<String> {
            Vec::new()
        }
        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn protocol_version(&self) -> i32 {
            0
        }
    }

    /// `org.a11y.Bus`: the accessibility bus is this one, and is wanted.
    struct A11yBus(String);

    #[zbus::interface(name = "org.a11y.Bus")]
    impl A11yBus {
        fn get_address(&self) -> &str {
            &self.0
        }
    }

    struct A11yStatus;

    #[zbus::interface(name = "org.a11y.Status")]
    impl A11yStatus {
        #[zbus(property)]
        fn is_enabled(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn screen_reader_enabled(&self) -> bool {
            true
        }
    }

    type Accessible = (String, OwnedObjectPath);

    /// The registry: says which app came.
    struct Registry(Sender<Accessible>);

    #[zbus::interface(name = "org.a11y.atspi.Socket")]
    impl Registry {
        fn embed(
            &self,
            plug: Accessible,
            #[zbus(connection)] here: &zbus::Connection,
        ) -> (Accessible,) {
            let _ = self.0.send(plug);
            let name = here.unique_name().expect("on a bus").to_string();
            ((name, ROOT.try_into().unwrap()),)
        }
    }

    const ROOT: &str = "/org/a11y/atspi/accessible/root";

    #[allow(dead_code, reason = "which are used depends on the features")]
    struct Desktop {
        /// Runs the bus connection, on a thread of its own: ksni puts zbus in
        /// its tokio mode.
        runtime: tokio::runtime::Handle,
        bus: zbus::Connection,
        items: Receiver<String>,
        apps: Receiver<Accessible>,
    }

    impl Desktop {
        fn start(address: &str) -> Self {
            let (item, items) = channel();
            let (app, apps) = channel();
            let (made, runtime) = channel();
            std::thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime");
                made.send(runtime.handle().clone()).unwrap();
                runtime.block_on(std::future::pending::<()>());
            });
            let runtime = runtime.recv().unwrap();
            let bus = runtime
                .block_on(async {
                    zbus::connection::Builder::address(address)?
                        .serve_at("/StatusNotifierWatcher", Watcher(item))?
                        .serve_at("/org/a11y/bus", A11yBus(address.to_owned()))?
                        .serve_at("/org/a11y/bus", A11yStatus)?
                        .serve_at(ROOT, Registry(app))?
                        .name("org.kde.StatusNotifierWatcher")?
                        .name("org.a11y.Bus")?
                        .name("org.a11y.atspi.Registry")?
                        .build()
                        .await
                })
                .expect("the test's desktop on the private bus");
            Self {
                runtime,
                bus,
                items,
                apps,
            }
        }

        #[allow(dead_code, reason = "which are used depends on the features")]
        fn call<B, R>(&self, of: (&str, &str), interface: &str, method: &str, body: &B) -> R
        where
            B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
            R: zbus::export::serde::de::DeserializeOwned + zbus::zvariant::Type,
        {
            self.try_call(of, interface, method, body)
                .unwrap_or_else(|e| panic!("{interface}.{method} on {of:?}: {e}"))
        }

        #[allow(dead_code, reason = "which are used depends on the features")]
        fn try_call<B, R>(
            &self,
            of: (&str, &str),
            interface: &str,
            method: &str,
            body: &B,
        ) -> zbus::Result<R>
        where
            B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
            R: zbus::export::serde::de::DeserializeOwned + zbus::zvariant::Type,
        {
            let call = self
                .bus
                .call_method(Some(of.0), of.1, Some(interface), method, body);
            self.runtime.block_on(call)?.body().deserialize()
        }

        #[cfg(all(
            feature = "a11y",
            not(any(feature = "system-tray", feature = "file-dialogs"))
        ))]
        fn name_of(&self, of: (&str, &str)) -> zbus::Result<String> {
            let body = ("org.a11y.atspi.Accessible", "Name");
            let name: OwnedValue =
                self.try_call(of, "org.freedesktop.DBus.Properties", "Get", &body)?;
            Ok(name.try_into().expect("a string"))
        }

        /// The accessible called `name` below `of`. The app puts its objects on
        /// the bus after it has announced itself, and one at a time: an error
        /// is one that is not there yet.
        #[cfg(all(
            feature = "a11y",
            not(any(feature = "system-tray", feature = "file-dialogs"))
        ))]
        fn find(&self, of: &Accessible, name: &str) -> zbus::Result<Option<Accessible>> {
            let at = (of.0.as_str(), of.1.as_str());
            let children: Vec<Accessible> =
                self.try_call(at, "org.a11y.atspi.Accessible", "GetChildren", &())?;
            for child in children {
                if self.name_of((&child.0, child.1.as_str()))? == name {
                    return Ok(Some(child));
                }
                if let Some(found) = self.find(&child, name)? {
                    return Ok(Some(found));
                }
            }
            Ok(None)
        }
    }

    // ── The user ────────────────────────────────────────────────────────────

    #[cfg(feature = "global-hotkeys")]
    fn press_the_hotkey(x: &RustConnection, root: u32) {
        use x11rb::protocol::xproto::{self, ConnectionExt as _};
        use x11rb::protocol::xtest::ConnectionExt as _;
        use x11rb::wrapper::ConnectionExt as _;
        let (min, max) = (x.setup().min_keycode, x.setup().max_keycode);
        let map = x.get_keyboard_mapping(min, max - min + 1).unwrap();
        let map = map.reply().unwrap();
        let per = usize::from(map.keysyms_per_keycode);
        let code = |keysym: u32| {
            let index = map.keysyms.chunks(per).position(|k| k[0] == keysym);
            min + index.expect("the key") as u8
        };
        // Control_L, Shift_L, F9.
        let keys = [0xffe3, 0xffe1, 0xffc6].map(code);
        for (kind, keys) in [
            (xproto::KEY_PRESS_EVENT, keys),
            (xproto::KEY_RELEASE_EVENT, [keys[2], keys[1], keys[0]]),
        ] {
            for key in keys {
                x.xtest_fake_input(kind, key, 0, root, 0, 0, 0).unwrap();
            }
        }
        x.sync().unwrap();
    }

    /// Everything the test does, on a thread of its own.
    #[allow(
        unused_variables,
        reason = "the desktop's part depends on the features"
    )]
    fn test(display: &str, desktop: &Desktop, said: Receiver<Said>) {
        let (what, interface) = said.recv_timeout(HANG).expect("the page is built");
        assert_eq!(what, "started");
        let heard = Heard {
            from: said,
            interface,
        };
        let (x, screen) = RustConnection::connect(Some(display)).unwrap();
        let root = x.setup().roots[screen].root;

        #[cfg(feature = "global-hotkeys")]
        {
            press_the_hotkey(&x, root);
            heard.expect("hotkey Pressed");
            heard.expect("hotkey Released");
        }
        #[cfg(feature = "system-tray")]
        {
            let item = desktop.items.recv_timeout(HANG).expect("the tray item");
            let at = (item.as_str(), "/StatusNotifierItem");
            let () = desktop.call(at, "org.kde.StatusNotifierItem", "Activate", &(0i32, 0i32));
            heard.expect("tray activated");
            let at = (item.as_str(), "/MenuBar");
            let click = (1i32, "clicked", Value::from(0i32), 0u32);
            let () = desktop.call(at, "com.canonical.dbusmenu", "Event", &click);
            heard.expect("tray menu");
        }
        #[cfg(all(
            feature = "a11y",
            not(any(feature = "system-tray", feature = "file-dialogs"))
        ))]
        {
            let app = desktop
                .apps
                .recv_timeout(HANG)
                .expect("the app, accessible");
            let started = std::time::Instant::now();
            // The window joins its app when its first tree is built.
            let button = loop {
                let found = desktop.find(&app, "Push");
                if let Ok(Some(button)) = found {
                    break button;
                }
                assert!(started.elapsed() < HANG, "no button in the app: {found:?}");
            };
            let at = (button.0.as_str(), button.1.as_str());
            let done: bool = desktop.call(at, "org.a11y.atspi.Action", "DoAction", &0i32);
            assert!(done);
            heard.expect("pushed");
        }

        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        xdnd::drop_file(&x, root, TITLE, &exe);
        heard.expect(&format!("dropped {name}"));
    }

    /// The private X server and bus. Static, for the threads that end the
    /// process past the app, which may hang.
    static SERVERS: Mutex<Option<(PrivateX, PrivateBus)>> = Mutex::new(None);

    fn stop_servers() {
        drop(SERVERS.lock().unwrap().take());
    }

    pub fn main() {
        let Some(x) = PrivateX::start("interface_thread_services_3893") else {
            return;
        };
        let bus = PrivateBus::start("services-3893");
        let display = x.display.clone();
        // SAFETY: no other thread runs yet.
        unsafe {
            std::env::set_var("DISPLAY", &display);
            std::env::set_var("RINCH_RENDERER", "software");
            std::env::set_var("DBUS_SESSION_BUS_ADDRESS", bus.address());
            std::env::set_var("AT_SPI_BUS_ADDRESS", bus.address());
            std::env::set_var("XDG_SESSION_TYPE", "x11");
            std::env::remove_var("XDG_CURRENT_DESKTOP");
            std::env::remove_var("WAYLAND_DISPLAY");
            std::env::remove_var("WAYLAND_SOCKET");
            std::env::remove_var("WINIT_X11_SCALE_FACTOR");
        }
        let desktop = Desktop::start(bus.address());
        let (to_test, said) = channel();
        *SAY.lock().unwrap() = Some(to_test);
        *SERVERS.lock().unwrap() = Some((x, bus));
        let (finished, watched) = channel::<()>();
        std::thread::spawn(move || {
            let outcome = watched.recv_timeout(2 * HANG);
            if outcome == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                eprintln!("interface_thread_services_3893: it hangs");
                stop_servers();
                std::process::exit(1);
            }
        });
        std::thread::spawn(move || {
            let passed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                test(&display, &desktop, said);
            }));
            if passed.is_err() {
                stop_servers();
                std::process::exit(1);
            }
            run_on_main_thread(close_current_window);
        });
        let ended =
            rinch::try_run_on_interface_thread(|| App::new(page).title(TITLE).size(500, 400));
        // Only a test that passed closes the window.
        assert!(ended.is_ok(), "{ended:?}");
        drop(finished);
        stop_servers();
        println!("interface_thread_services_3893 ... ok");
    }
}

fn main() {
    // `cargo test -- --list` and filters come here too, as arguments.
    #[cfg(all(target_os = "linux", feature = "windowing"))]
    if !std::env::args().any(|a| a == "--list") {
        linux::main();
    }
}
