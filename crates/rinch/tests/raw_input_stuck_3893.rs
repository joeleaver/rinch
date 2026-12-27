//! #3893: raw surface input while the interface thread hangs, in a real app:
//! `run_on_interface_thread` on a **private** Xvfb, typed into through XTEST.
//!
//! With the interface blocked on a channel, the surface's raw handler hears
//! 200 moves, 20 buttons and 20 keys in order, takes the pointer lock, hears
//! relative motion, loses the lock to Escape and hears the next key, all
//! before the interface is let go. Then the interface catches up, and the
//! surface's ordinary handler has heard none of it.
//!
//! It counts events and times nothing. The software renderer draws, so no GPU
//! is touched, and the session's D-Bus is out of reach. Without Xvfb on `PATH`
//! (or at `$RINCH_XVFB`) it says so and passes, unless `RINCH_REQUIRE_XVFB` is
//! set and not empty.
//!
//! **A program of its own**: `harness = false`: winit wants the event loop on
//! the process's main thread, and a process has one interface thread.

#[cfg(all(target_os = "linux", feature = "windowing"))]
mod linux {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::Duration;

    use rinch::prelude::*;
    use rinch::raw_input::{RawInput, RawInputControl, RawInputOptions};
    use rinch::render_surface::{RenderSurface, create_render_surface};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{self, ConnectionExt as _};
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    /// Long enough that only a hang reaches it.
    const HANG: Duration = Duration::from_secs(60);
    const TITLE: &str = "raw-input-stuck-3893";

    /// What the page hands the test: the handler's control.
    static CONTROL: Mutex<Option<Sender<RawInputControl>>> = Mutex::new(None);
    static HEARD: Mutex<Option<Sender<RawInput>>> = Mutex::new(None);

    thread_local! {
        /// What the surface's ordinary handler heard.
        static ORDINARY: std::cell::RefCell<Vec<String>> = const {
            std::cell::RefCell::new(Vec::new())
        };
    }

    #[component]
    fn page() -> NodeHandle {
        let surface = create_render_surface();
        surface.set_event_handler(|event| {
            ORDINARY.with(|o| o.borrow_mut().push(format!("{event:?}")));
        });
        let heard = HEARD.lock().unwrap().take().expect("one page");
        let control = surface.set_raw_input_handler(RawInputOptions::default(), move |input| {
            let _ = heard.send(input.clone());
        });
        let to = CONTROL.lock().unwrap().take().expect("one page");
        to.send(control).unwrap();
        rsx! {
            div {
                style: "width: 100vw; height: 100vh;",
                RenderSurface { surface: Some(surface) }
            }
        }
    }

    /// A private Xvfb, killed on drop.
    pub struct PrivateX {
        child: Child,
        pub display: String,
    }

    impl Drop for PrivateX {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    impl PrivateX {
        /// `None`, and why, without Xvfb.
        pub fn start() -> Option<Self> {
            let xvfb = std::env::var_os("RINCH_XVFB").unwrap_or_else(|| "Xvfb".into());
            let spawned = Command::new(&xvfb)
                .args(["-displayfd", "1", "-nolisten", "tcp", "-screen", "0"])
                .args(["800x600x24", "-noreset"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let mut child = match spawned {
                Ok(child) => child,
                Err(e) => {
                    assert!(
                        std::env::var_os("RINCH_REQUIRE_XVFB").is_none_or(|v| v.is_empty()),
                        "RINCH_REQUIRE_XVFB is set and {xvfb:?} does not start: {e}"
                    );
                    eprintln!("raw_input_stuck_3893: no {xvfb:?} ({e}), not run");
                    return None;
                }
            };
            let mut line = String::new();
            BufReader::new(child.stdout.take().expect("piped"))
                .read_line(&mut line)
                .expect("Xvfb's display number");
            let number = line.trim();
            assert!(!number.is_empty(), "Xvfb did not start");
            Some(Self {
                display: format!(":{number}"),
                child,
            })
        }
    }

    /// The user.
    struct User {
        x: RustConnection,
        root: u32,
        /// Where the window's contents start.
        origin: (i16, i16),
        /// The keycodes of `w` and Escape.
        w: u8,
        escape: u8,
    }

    impl User {
        /// At the window titled [`TITLE`], which is given the keyboard.
        fn at(display: &str) -> Self {
            let (x, screen) = RustConnection::connect(Some(display)).unwrap();
            let root = x.setup().roots[screen].root;
            let titled = |window: &u32| {
                let name = xproto::AtomEnum::WM_NAME;
                let any = xproto::AtomEnum::ANY;
                let name = x.get_property(false, *window, name, any, 0, 64);
                name.unwrap()
                    .reply()
                    .is_ok_and(|name| name.value == TITLE.as_bytes())
            };
            let windows = x.query_tree(root).unwrap().reply().unwrap().children;
            let window = windows.into_iter().find(titled).expect("the window");
            x.set_input_focus(xproto::InputFocus::PARENT, window, x11rb::CURRENT_TIME)
                .unwrap()
                .check()
                .unwrap();
            let at = x.translate_coordinates(window, root, 0, 0).unwrap();
            let at = at.reply().unwrap();
            let (min, max) = (x.setup().min_keycode, x.setup().max_keycode);
            let map = x.get_keyboard_mapping(min, max - min + 1).unwrap();
            let map = map.reply().unwrap();
            let code = |keysym: u32| {
                let per = usize::from(map.keysyms_per_keycode);
                let index = map.keysyms.chunks(per).position(|k| k[0] == keysym);
                min + index.expect("the key") as u8
            };
            Self {
                root,
                origin: (at.dst_x, at.dst_y),
                w: code(0x77),
                escape: code(0xff1b),
                x,
            }
        }

        fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
            self.x
                .xtest_fake_input(kind, detail, 0, self.root, x, y, 0)
                .unwrap();
        }

        fn to(&self, x: i16, y: i16) {
            let (left, top) = self.origin;
            self.fake(xproto::MOTION_NOTIFY_EVENT, 0, left + x, top + y);
        }

        fn click(&self, button: u8) {
            self.fake(xproto::BUTTON_PRESS_EVENT, button, 0, 0);
            self.fake(xproto::BUTTON_RELEASE_EVENT, button, 0, 0);
        }

        fn key(&self, code: u8) {
            self.fake(xproto::KEY_PRESS_EVENT, code, 0, 0);
            self.fake(xproto::KEY_RELEASE_EVENT, code, 0, 0);
        }

        fn done(&self) {
            self.x.sync().unwrap();
        }
    }

    /// The events a count is about, in a word or two each.
    fn say(input: &RawInput) -> Option<String> {
        let way = |down: &bool| if *down { "down" } else { "up" };
        Some(match input {
            RawInput::PointerMoved { at, .. } => format!("move {},{}", at.0, at.1),
            RawInput::Button {
                button, pressed, ..
            } => format!("{button:?} {}", way(pressed)),
            RawInput::Key { code, pressed, .. } => format!("{code} {}", way(pressed)),
            RawInput::Motion { .. } => "motion".into(),
            RawInput::LockGained => "locked".into(),
            RawInput::LockLost => "unlocked".into(),
            _ => return None,
        })
    }

    struct Handler(Receiver<RawInput>);

    impl Handler {
        /// The next event [`say`] has a word for.
        fn next(&self, wanted: &str) -> String {
            loop {
                let input = self.0.recv_timeout(HANG);
                let input = input.unwrap_or_else(|e| panic!("{wanted} never came ({e})"));
                if let Some(said) = say(&input) {
                    return said;
                }
            }
        }

        fn expect(&self, wanted: &[String]) {
            for wanted in wanted {
                assert_eq!(&self.next(wanted), wanted);
            }
        }

        fn until(&self, wanted: &str) {
            while self.next(wanted) != wanted {}
        }
    }

    /// Everything the test does, on a thread of its own.
    fn test(display: &str, heard: Receiver<RawInput>, control: Receiver<RawInputControl>) {
        let control = control.recv_timeout(HANG).expect("the page is built");
        // Told its size: the window is there and laid out.
        loop {
            let input = heard.recv_timeout(HANG).expect("the surface's size");
            if matches!(input, RawInput::Resized { .. }) {
                break;
            }
        }
        let user = User::at(display);
        let heard = Handler(heard);
        // One click with the interface at work, so that the window has the
        // keyboard and the event thread has read of it.
        user.to(50, 50);
        user.click(1);
        user.key(user.w);
        user.done();
        heard.until("KeyW up");

        // The interface hangs.
        let (hang, hung) = channel::<()>();
        let (stuck, is_stuck) = channel();
        run_on_main_thread(move || {
            stuck.send(()).unwrap();
            let _ = hung.recv();
        });
        is_stuck.recv_timeout(HANG).expect("it runs the closure");

        let mut wanted = Vec::new();
        for i in 0..200i16 {
            user.to(100 + i, 60);
            wanted.push(format!("move {},60", 100 + i));
            if i % 10 == 9 {
                user.click(1);
                user.key(user.w);
                wanted.extend(["Left down", "Left up", "KeyW down", "KeyW up"].map(String::from));
            }
        }
        user.done();
        heard.expect(&wanted);

        control.request_lock();
        heard.expect(&["locked".into()]);
        user.fake(xproto::MOTION_NOTIFY_EVENT, 1, 5, 0);
        user.done();
        heard.until("motion");
        user.key(user.escape);
        user.key(user.w);
        user.done();
        heard.until("unlocked");
        heard.until("KeyW up");

        // It works again, reads all that, and has nothing to add.
        drop(hang);
        let (tell, told) = channel();
        user.to(300, 200);
        user.done();
        heard.until("move 300,200");
        run_on_main_thread(move || {
            let _ = tell.send(ORDINARY.with(|o| o.take()));
        });
        let ordinary = told.recv_timeout(HANG).expect("it works again");
        let input = |e: &&String| {
            ["Mouse", "Pointer", "Key", "TextInput"]
                .iter()
                .any(|kind| e.starts_with(kind))
        };
        assert_eq!(ordinary.iter().find(input), None, "{ordinary:?}");
    }

    pub fn main() {
        let Some(x) = PrivateX::start() else {
            return;
        };
        let display = x.display.clone();
        // SAFETY: no other thread runs yet.
        unsafe {
            std::env::set_var("DISPLAY", &display);
            std::env::set_var("RINCH_RENDERER", "software");
            std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent");
            std::env::remove_var("WAYLAND_DISPLAY");
            std::env::remove_var("WAYLAND_SOCKET");
            std::env::remove_var("WINIT_X11_SCALE_FACTOR");
        }
        // Off where the window opens: one that opens under the pointer (it
        // starts in the middle) hears of it before the page has a surface.
        // `-noreset`, or it is back there when this connection ends.
        let (conn, screen) = RustConnection::connect(Some(&display)).unwrap();
        let root = conn.setup().roots[screen].root;
        conn.warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, 790, 590)
            .unwrap();
        conn.sync().unwrap();
        drop(conn);
        let (to_test, heard) = channel();
        let (give, control) = channel();
        *HEARD.lock().unwrap() = Some(to_test);
        *CONTROL.lock().unwrap() = Some(give);
        let server = x.child.id();
        std::thread::spawn(move || {
            let passed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                test(&display, heard, control);
            }));
            if passed.is_err() {
                // Not through the app: its interface may hang.
                let _ = Command::new("kill").arg(server.to_string()).status();
                std::process::exit(1);
            }
            run_on_main_thread(close_current_window);
        });
        let ended =
            rinch::try_run_on_interface_thread(|| App::new(page).title(TITLE).size(500, 400));
        // Only a test that passed closes the window.
        assert!(ended.is_ok(), "{ended:?}");
        drop(x);
        println!("raw_input_stuck_3893 ... ok");
    }
}

fn main() {
    // `cargo test -- --list` and filters come here too, as arguments.
    #[cfg(all(target_os = "linux", feature = "windowing"))]
    if !std::env::args().any(|a| a == "--list") {
        linux::main();
    }
}
