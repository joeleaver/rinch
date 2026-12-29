//! #3930: an ordinary app (`App::run`, no interface thread) gives its
//! accessibility tree to a client, and takes its actions, whichever mode the
//! build's zbus is in, and through the accessibility bus's whole life: wanted
//! only after the app has started, no longer wanted, wanted again, dead under
//! the app, and back at another address. Nothing panics on any thread, and
//! closing the window ends the app.
//!
//! zbus is one crate per build and runs on tokio as soon as any crate asks
//! for that (the tray's ksni, the file dialogs' rfd, an app's own D-Bus
//! client). CI runs this program in both modes, and
//! `RINCH_3930_ZBUS_MODE` (`tokio` or `async-io`) asserts that the build is in
//! the one the line means to test.
//!
//! The session bus, the accessibility bus and the X server are private ones.
//! Without Xvfb it says so and passes, unless `RINCH_REQUIRE_XVFB` is set and
//! not empty. A build without `a11y` has nothing to test and passes, unless
//! `RINCH_3930_ZBUS_MODE` is set.
//!
//! **A program of its own**: `harness = false`: winit wants the event loop on
//! the process's main thread; the test sets the environment and a panic hook.

#[cfg(all(target_os = "linux", feature = "a11y"))]
#[path = "support/private_x.rs"]
mod private_x;

#[cfg(all(target_os = "linux", feature = "a11y"))]
#[path = "support/a11y_desktop.rs"]
mod a11y_desktop;

#[cfg(all(target_os = "linux", feature = "a11y"))]
mod linux {
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
    use std::time::{Duration, Instant};

    use super::a11y_desktop::{
        A11yBus, A11yStatus, Accessible, BUS_PATH, Client, ROOT, Registry, start_runtime,
    };
    use super::private_x::PrivateX;
    use rinch::prelude::*;
    use rinch_core::test_dbus::PrivateBus;

    /// Long enough that only a hang reaches it.
    const HANG: Duration = Duration::from_secs(60);

    static SAY: Mutex<Option<Sender<String>>> = Mutex::new(None);
    /// Every panic of the process, on whatever thread.
    static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    /// The private servers. Static, for the threads that end the process past
    /// the app, which may hang.
    static SERVERS: Mutex<Option<Servers>> = Mutex::new(None);

    struct Servers {
        _x: PrivateX,
        _session: PrivateBus,
        /// The accessibility bus, which the test kills and replaces.
        a11y: Option<PrivateBus>,
    }

    fn say(what: String) {
        let to = SAY.lock().unwrap();
        to.as_ref().expect("the test listens").send(what).unwrap();
    }

    thread_local! {
        static ROUND: Signal<u32> = Signal::new(0);
    }

    #[component]
    fn page() -> NodeHandle {
        let round = ROUND.with(|r| *r);
        set_timeout(0, || say("started".into()));
        rsx! {
            div {
                button {
                    onclick: move || say(format!("pushed {}", round.get())),
                    {|| format!("Push {}", round.get())}
                }
            }
        }
    }

    /// Change the page, and wait until the event loop has gone on past the
    /// turn that sent the change to the adapter.
    fn change_the_page(to: u32, said: &Receiver<String>) {
        run_on_main_thread(move || ROUND.with(|r| r.set(to)));
        run_on_main_thread(move || {
            set_timeout(50, move || say(format!("changed {to}")));
        });
        expect(said, &format!("changed {to}"));
    }

    fn expect(said: &Receiver<String>, wanted: &str) {
        let heard = said.recv_timeout(HANG);
        let what = heard.unwrap_or_else(|e| panic!("{wanted:?} never came ({e})"));
        assert_eq!(what, wanted);
    }

    /// The accessibility bus, with a registry on it.
    struct A11ySide {
        client: Client,
        apps: Receiver<Accessible>,
    }

    impl A11ySide {
        fn start(runtime: &tokio::runtime::Handle, address: &str) -> Self {
            let (app, apps) = channel();
            let bus = runtime.block_on(async {
                zbus::connection::Builder::address(address)?
                    .serve_at(ROOT, Registry(app))?
                    .name("org.a11y.atspi.Registry")?
                    .build()
                    .await
            });
            Self {
                client: Client {
                    runtime: runtime.clone(),
                    bus: bus.expect("the registry on the accessibility bus"),
                },
                apps,
            }
        }

        /// The app announces itself, and its button works.
        fn meet_the_app(&self, round: u32, said: &Receiver<String>) -> Accessible {
            let app = self.apps.recv_timeout(HANG);
            let app = app.unwrap_or_else(|e| panic!("round {round}: no app came ({e})"));
            let button = format!("Push {round}");
            self.client.click_button(&app, &button, HANG);
            expect(said, &format!("pushed {round}"));
            app
        }

        /// Until the app has left the bus.
        fn app_leaves(&self, app: &Accessible) {
            let started = Instant::now();
            let bus = ("org.freedesktop.DBus", "/org/freedesktop/DBus");
            while self
                .client
                .call::<_, bool>(bus, "org.freedesktop.DBus", "NameHasOwner", &app.0)
            {
                assert!(started.elapsed() < HANG, "the app stays on the bus");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// The service that says where the accessibility bus is and whether it is
    /// wanted, on the session bus.
    struct Launcher {
        runtime: tokio::runtime::Handle,
        session: zbus::Connection,
    }

    impl Launcher {
        fn start(runtime: &tokio::runtime::Handle, session: &str, a11y: &str) -> Self {
            let made = runtime.block_on(async {
                zbus::connection::Builder::address(session)?
                    .serve_at(BUS_PATH, A11yBus(a11y.to_owned()))?
                    .serve_at(BUS_PATH, A11yStatus(false))?
                    .name("org.a11y.Bus")?
                    .build()
                    .await
            });
            Self {
                runtime: runtime.clone(),
                session: made.expect("org.a11y.Bus on the session bus"),
            }
        }

        fn want(&self, wanted: bool) {
            let done: zbus::Result<()> = self.runtime.block_on(async {
                let server = self.session.object_server();
                let status = server.interface::<_, A11yStatus>(BUS_PATH).await?;
                let mut now = status.get_mut().await;
                now.0 = wanted;
                now.is_enabled_changed(status.signal_emitter()).await
            });
            done.expect("IsEnabled changed");
        }

        /// The service goes, its name with it.
        fn stop(self) {
            let closed = self.runtime.block_on(self.session.close());
            closed.expect("the service leaves the session bus");
        }
    }

    /// Everything the test does, on a thread of its own.
    fn test(session: &str, side: A11ySide, launcher: Launcher, said: &Receiver<String>) {
        expect(said, "started");
        let runtime = launcher.runtime.clone();

        // Late: the app has been running with nobody listening.
        assert!(side.apps.try_recv().is_err(), "nobody asked for it yet");
        launcher.want(true);
        let app = side.meet_the_app(0, said);

        // No longer wanted, and wanted again, the page changed in between.
        launcher.want(false);
        side.app_leaves(&app);
        change_the_page(1, said);
        launcher.want(true);
        side.meet_the_app(1, said);

        // The bus dies under the app, which goes on changing.
        drop(side);
        SERVERS.lock().unwrap().as_mut().unwrap().a11y = None;
        change_the_page(2, said);
        launcher.stop();
        change_the_page(3, said);

        // Another bus, and another service that names it.
        let bus = PrivateBus::start("a11y-3930-again");
        let address = bus.address().to_owned();
        SERVERS.lock().unwrap().as_mut().unwrap().a11y = Some(bus);
        let side = A11ySide::start(&runtime, &address);
        let launcher = Launcher::start(&runtime, session, &address);
        launcher.want(true);
        // The app joins the new bus, but `accesskit_unix` puts its windows
        // there only once accessibility has been off in between (its limit,
        // `docs/internals/accessibility.md`). Off, until the app has seen it.
        let app = side.apps.recv_timeout(HANG);
        let app = app.expect("the app announces itself on the new bus");
        launcher.want(false);
        side.app_leaves(&app);
        launcher.want(true);
        let app = side.meet_the_app(3, said);
        // Updates reach it, not only the first tree.
        change_the_page(4, said);
        side.client.click_button(&app, "Push 4", HANG);
        expect(said, "pushed 4");
    }

    /// Which mode this build's zbus is in: a connection made on a thread with
    /// no tokio runtime works in its async-io mode and panics in the other.
    fn zbus_mode(address: &str) -> &'static str {
        let address = address.to_owned();
        let made = std::thread::spawn(move || {
            pollster::block_on(async {
                let builder = zbus::connection::Builder::address(address.as_str())?;
                builder.build().await.map(drop)
            })
        });
        match made.join() {
            Err(_) => "tokio",
            Ok(Ok(())) => "async-io",
            Ok(Err(e)) => panic!("the control connection failed: {e}"),
        }
    }

    fn stop_servers() {
        // A poisoned lock still holds the servers, which must not outlive this.
        let mut servers = SERVERS.lock().unwrap_or_else(|e| e.into_inner());
        drop(servers.take());
    }

    fn fail(why: &str) -> ! {
        eprintln!("a11y_bus_3930: {why}");
        stop_servers();
        std::process::exit(1);
    }

    pub fn main() {
        let Some(x) = PrivateX::start("a11y_bus_3930") else {
            return;
        };
        let session = PrivateBus::start("session-3930");
        let a11y = PrivateBus::start("a11y-3930");
        let session_address = session.address().to_owned();
        // SAFETY: no other thread runs yet.
        unsafe {
            std::env::set_var("DISPLAY", &x.display);
            std::env::set_var("RINCH_RENDERER", "software");
            std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &session_address);
            // The app asks `org.a11y.Bus` where the accessibility bus is.
            std::env::remove_var("AT_SPI_BUS_ADDRESS");
            std::env::set_var("XDG_SESSION_TYPE", "x11");
            std::env::remove_var("XDG_CURRENT_DESKTOP");
            std::env::remove_var("WAYLAND_DISPLAY");
            std::env::remove_var("WAYLAND_SOCKET");
            std::env::remove_var("WINIT_X11_SCALE_FACTOR");
        }
        let mode = zbus_mode(&session_address);
        println!("zbus in {mode} mode in this build");
        if let Ok(expected) = std::env::var("RINCH_3930_ZBUS_MODE") {
            assert_eq!(mode, expected, "this build's zbus mode");
        }
        let runtime = start_runtime();
        let side = A11ySide::start(&runtime, a11y.address());
        let launcher = Launcher::start(&runtime, &session_address, a11y.address());

        let print = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let mut panics = PANICS.lock().unwrap_or_else(|e| e.into_inner());
            panics.push(info.to_string());
            print(info);
        }));
        let (to_test, said) = channel();
        *SAY.lock().unwrap() = Some(to_test);
        *SERVERS.lock().unwrap() = Some(Servers {
            _x: x,
            _session: session,
            a11y: Some(a11y),
        });
        let (finished, watched) = channel::<()>();
        std::thread::spawn(move || {
            if watched.recv_timeout(3 * HANG) == Err(RecvTimeoutError::Timeout) {
                fail("it hangs");
            }
        });
        std::thread::spawn(move || {
            let passed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                test(&session_address, side, launcher, &said);
            }));
            if passed.is_err() {
                fail("failed");
            }
            // Only a test that passed closes the window.
            run_on_main_thread(close_current_window);
        });
        App::new(page).title("a11y-bus-3930").size(300, 200).run();
        drop(finished);
        let panics = std::mem::take(&mut *PANICS.lock().unwrap());
        if !panics.is_empty() {
            fail(&format!("panics in the app: {panics:#?}"));
        }
        stop_servers();
        println!("a11y_bus_3930 ... ok");
    }
}

fn main() {
    // A line that names the mode means to test it, not to pass without `a11y`.
    #[cfg(not(feature = "a11y"))]
    assert!(
        std::env::var_os("RINCH_3930_ZBUS_MODE").is_none(),
        "RINCH_3930_ZBUS_MODE is set in a build without `a11y`"
    );
    // `cargo test -- --list` and filters come here too, as arguments.
    #[cfg(all(target_os = "linux", feature = "a11y"))]
    if !std::env::args().any(|a| a == "--list") {
        linux::main();
    }
}
