//! #3893: how an app with an interface thread ends, in a real app on a
//! **private** Xvfb: with its interface stuck, busy, in a blocking dialog, or
//! panicking. And that a frame a worker submits wakes an idle one.
//!
//! Each case is a process of its own: this program starts itself again as the
//! app, tells it what to do on its standard input, and asks its window to close
//! as a window manager does (`WM_DELETE_WINDOW`). The cases run at once.
//!
//! The software renderer draws, so no GPU is touched, and the session's D-Bus
//! is out of reach; the dialog is a `zenity` of the test's own. Without Xvfb on
//! `PATH` (or at `$RINCH_XVFB`) it says so and passes, unless
//! `RINCH_REQUIRE_XVFB` is set and not empty.

#[cfg(all(target_os = "linux", feature = "windowing"))]
#[path = "support/private_x.rs"]
mod private_x;

#[cfg(all(target_os = "linux", feature = "windowing"))]
mod linux {
    use std::io::{BufRead, BufReader, Write};
    use std::path::PathBuf;
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{Duration, Instant};

    use rinch::prelude::*;
    use rinch::render_surface::{RenderSurface, SurfaceWriter, create_render_surface};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{self, ConnectionExt as _};
    use x11rb::rust_connection::RustConnection;

    use super::private_x::PrivateX;

    /// Long enough that only a hang reaches it.
    const HANG: Duration = Duration::from_secs(60);
    /// Longer than the interface has to answer a request.
    const PATIENCE: Duration = Duration::from_millis(5500);
    const TITLE: &str = "interface-thread-ends-3893";
    /// Set in the app's process.
    const APP: &str = "RINCH_TEST_3893_APP";
    /// The directory of the test's `zenity`, which is open until there is a
    /// file `go` in it.
    const ZENITY: &str = "RINCH_TEST_3893_ZENITY";

    // ── The app ────────────────────────────────────────────────────────────

    fn say(what: &str) {
        println!("{what}");
        let _ = std::io::stdout().flush();
    }

    /// What another thread draws the page's surface with.
    static WRITER: OnceLock<SurfaceWriter> = OnceLock::new();
    /// A colour nothing else has.
    const DRAWN: [u8; 4] = [18, 201, 77, 255];

    #[component]
    fn page() -> NodeHandle {
        let surface = create_render_surface();
        let _ = WRITER.set(surface.writer());
        rsx! {
            div { style: "width: 100vw; height: 100vh;",
                "an app"
                div { style: "position: absolute; inset: 40px;",
                    RenderSurface { surface: surface }
                }
            }
        }
    }

    fn app() {
        std::thread::spawn(|| {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                if line == "draw" {
                    // From this thread: nothing else happens in the app.
                    let writer = WRITER.get().expect("the page is up");
                    writer.submit_frame(&DRAWN.repeat(64), 8, 8);
                    say(&line);
                    continue;
                }
                run_on_main_thread(move || {
                    say(&line);
                    match line.as_str() {
                        "stuck" => std::thread::sleep(Duration::from_secs(3600)),
                        "busy" => std::thread::sleep(Duration::from_secs(2)),
                        "panic" => panic!("the test's own panic"),
                        #[cfg(feature = "file-dialogs")]
                        "dialog" => {
                            let answer = rinch::dialogs::message("Save?").confirm();
                            say(if answer { "confirmed" } else { "declined" });
                        }
                        _ => unreachable!("{line}"),
                    }
                });
            }
        });
        let asked = AtomicU32::new(0);
        rinch::run_on_interface_thread(move || {
            App::new(page)
                .title(TITLE)
                .size(300, 200)
                .on_unresponsive(move || {
                    say("asked");
                    match asked.fetch_add(1, Ordering::SeqCst) {
                        0 => rinch::Unresponsive::Wait,
                        _ => rinch::Unresponsive::Exit,
                    }
                })
        });
        say("returned");
    }

    // ── The test ───────────────────────────────────────────────────────────

    /// The app's process, ended with the case.
    struct Running {
        child: Child,
        tell: ChildStdin,
        said: Receiver<String>,
        x: RustConnection,
        window: u32,
        // After the app, which is ended first.
        _server: PrivateX,
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    impl Running {
        /// `None` without Xvfb.
        fn start(zenity: Option<&PathBuf>) -> Option<Self> {
            let server = PrivateX::start("interface_thread_ends_3893")?;
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .env(APP, "1")
                .env("DISPLAY", &server.display)
                .env("RINCH_RENDERER", "software")
                .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
                .env_remove("WAYLAND_DISPLAY")
                .env_remove("WAYLAND_SOCKET")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped());
            if let Some(dir) = zenity {
                let path = std::env::var("PATH").unwrap_or_default();
                command
                    .env("PATH", format!("{}:{path}", dir.display()))
                    .env(ZENITY, dir);
            }
            let mut child = command.spawn().expect("the app starts");
            let (to_test, said) = channel();
            let lines = BufReader::new(child.stdout.take().expect("piped")).lines();
            std::thread::spawn(move || {
                for line in lines.map_while(Result::ok) {
                    let _ = to_test.send(line);
                }
            });
            let (x, screen) = RustConnection::connect(Some(&server.display)).unwrap();
            let root = x.setup().roots[screen].root;
            let window = shown(&x, root);
            Some(Self {
                tell: child.stdin.take().expect("piped"),
                child,
                said,
                x,
                window,
                _server: server,
            })
        }

        /// Have the interface do `what`, and wait until it is at it.
        fn have_it(&mut self, what: &str) {
            writeln!(self.tell, "{what}").unwrap();
            self.expect(what);
        }

        fn expect(&self, wanted: &str) {
            match self.said.recv_timeout(HANG) {
                Ok(said) => assert_eq!(said, wanted),
                Err(e) => panic!("{wanted:?} never came ({e})"),
            }
        }

        fn says_nothing_for(&self, time: Duration) {
            if let Ok(said) = self.said.recv_timeout(time) {
                panic!("it said {said:?}");
            }
        }

        /// As a window manager's close button.
        fn ask_to_close(&self) {
            let atom = |name: &[u8]| {
                let atom = self.x.intern_atom(false, name).unwrap();
                atom.reply().unwrap().atom
            };
            let data = [atom(b"WM_DELETE_WINDOW"), x11rb::CURRENT_TIME, 0, 0, 0];
            let protocols = atom(b"WM_PROTOCOLS");
            let event = xproto::ClientMessageEvent::new(32, self.window, protocols, data);
            self.x
                .send_event(false, self.window, xproto::EventMask::NO_EVENT, event)
                .unwrap()
                .check()
                .unwrap();
        }

        /// The colour in the middle of the window, as RGB.
        fn middle(&self) -> [u8; 3] {
            let size = self.x.get_geometry(self.window).unwrap().reply().unwrap();
            let (x, y) = (size.width as i16 / 2, size.height as i16 / 2);
            let format = xproto::ImageFormat::Z_PIXMAP;
            let image = self.x.get_image(format, self.window, x, y, 1, 1, !0);
            let data = image.unwrap().reply().unwrap().data;
            [data[2], data[1], data[0]]
        }

        /// The status the process ends with.
        fn status(&mut self) -> Option<i32> {
            let since = Instant::now();
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    return status.code();
                }
                assert!(since.elapsed() < HANG, "the process does not end");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// The window titled [`TITLE`], once it is on the screen.
    fn shown(x: &RustConnection, root: u32) -> u32 {
        let is_it = |window: &u32| {
            let name = xproto::AtomEnum::WM_NAME;
            let name = x.get_property(false, *window, name, xproto::AtomEnum::ANY, 0, 64);
            let titled = name
                .unwrap()
                .reply()
                .is_ok_and(|n| n.value == TITLE.as_bytes());
            let attributes = x.get_window_attributes(*window).unwrap().reply();
            titled && attributes.is_ok_and(|a| a.map_state == xproto::MapState::VIEWABLE)
        };
        let since = Instant::now();
        loop {
            let windows = x.query_tree(root).unwrap().reply().unwrap().children;
            if let Some(window) = windows.into_iter().find(is_it) {
                return window;
            }
            assert!(since.elapsed() < HANG, "no window");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The app is asked at the second request, may wait, and may end.
    fn stuck() {
        let Some(mut app) = Running::start(None) else {
            return;
        };
        app.have_it("stuck");
        app.ask_to_close();
        app.says_nothing_for(PATIENCE);
        app.ask_to_close();
        app.expect("asked");
        // It answered `Wait`: from there it has as long again.
        app.ask_to_close();
        app.says_nothing_for(PATIENCE);
        app.ask_to_close();
        app.expect("asked");
        assert_eq!(app.status(), Some(1));
    }

    /// One request, answered late: an ordinary end.
    fn busy() {
        let Some(mut app) = Running::start(None) else {
            return;
        };
        app.have_it("busy");
        app.ask_to_close();
        app.expect("returned");
        assert_eq!(app.status(), Some(0));
    }

    /// #3893: an interface with nothing to do sleeps, and a frame from another
    /// thread wakes it. No event of the desktop's helps here.
    fn idle() {
        let Some(mut app) = Running::start(None) else {
            return;
        };
        // Past the first frames and what they leave to do.
        app.says_nothing_for(Duration::from_secs(3));
        assert_ne!(app.middle(), DRAWN[..3], "drawn already");
        app.have_it("draw");
        let since = Instant::now();
        while app.middle() != DRAWN[..3] {
            assert!(
                since.elapsed() < Duration::from_secs(20),
                "the worker's frame is not shown"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        app.ask_to_close();
        app.expect("returned");
        assert_eq!(app.status(), Some(0));
    }

    fn panicking() {
        let Some(mut app) = Running::start(None) else {
            return;
        };
        app.have_it("panic");
        assert_eq!(app.status(), Some(101));
    }

    /// The user is not done with a dialog: the app is not stuck, and closes
    /// once they are.
    #[cfg(feature = "file-dialogs")]
    fn in_a_dialog() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("rinch-3893-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = format!(
            "#!/bin/sh\n: > \"${ZENITY}/shown\"\n\
             while [ -d \"${ZENITY}\" ] && [ ! -e \"${ZENITY}/go\" ]; do sleep 0.05; done\n"
        );
        let zenity = dir.join("zenity");
        std::fs::write(&zenity, script).unwrap();
        std::fs::set_permissions(&zenity, PermissionsExt::from_mode(0o755)).unwrap();
        let ended = std::panic::catch_unwind(|| {
            let Some(mut app) = Running::start(Some(&dir)) else {
                return;
            };
            app.have_it("dialog");
            let since = Instant::now();
            while !dir.join("shown").exists() {
                assert!(since.elapsed() < HANG, "no dialog");
                std::thread::sleep(Duration::from_millis(10));
            }
            app.ask_to_close();
            app.says_nothing_for(PATIENCE);
            app.ask_to_close();
            app.says_nothing_for(Duration::from_millis(500));
            std::fs::write(dir.join("go"), "").unwrap();
            app.expect("confirmed");
            app.expect("returned");
            assert_eq!(app.status(), Some(0));
        });
        // Also ends a `zenity` left over.
        let _ = std::fs::remove_dir_all(&dir);
        if let Err(panic) = ended {
            std::panic::resume_unwind(panic);
        }
    }

    pub fn main() {
        if std::env::var_os(APP).is_some() {
            app();
            return;
        }
        let cases: &[(&str, fn())] = &[
            ("stuck", stuck),
            ("busy", busy),
            ("idle", idle),
            ("panicking", panicking),
            #[cfg(feature = "file-dialogs")]
            ("in_a_dialog", in_a_dialog),
        ];
        let failed = std::thread::scope(|s| {
            let running: Vec<_> = cases.iter().map(|(name, f)| (name, s.spawn(f))).collect();
            let ended = running.into_iter().map(|(name, case)| {
                let ok = case.join().is_ok();
                println!("{name} ... {}", if ok { "ok" } else { "FAILED" });
                !ok
            });
            ended.filter(|failed| *failed).count()
        });
        assert_eq!(failed, 0, "cases that failed");
    }
}

fn main() {
    // `cargo test -- --list` and filters come here too, as arguments.
    #[cfg(all(target_os = "linux", feature = "windowing"))]
    if !std::env::args().any(|a| a == "--list") {
        linux::main();
    }
}
