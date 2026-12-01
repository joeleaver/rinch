use super::*;

/// Issue #2474: on a session bus with no StatusNotifierWatcher (an app
/// started before its desktop's tray host, an isolated session), the
/// tray builds, and registers once a watcher appears. At HEAD `build()`
/// returned `CreateFailed("… ServiceUnknown …")` and ui-zoo-desktop
/// panicked on it.
///
/// The child runs on a private `dbus-daemon` of its own (ksni connects to
/// `DBUS_SESSION_BUS_ADDRESS`, a process-wide setting). The watcher that
/// appears later is `tests/fixtures/hung_sni_watcher.py` without
/// `--hang-first`, which answers the first registration; with no
/// python3-gi that part is skipped, said on stderr.
#[test]
fn a_tray_builds_without_a_watcher_and_registers_when_one_appears() {
    let Some(bus) = bus::PrivateBus::start("default") else {
        return;
    };
    let out = bus::run_child("no_host::no_host_child", "default", "", &bus);
    assert!(out.contains("CHILD-BUILT-OK"), "{out}");
    if out.contains("SKIPPED-WATCHER") {
        eprintln!("SKIPPED: the late-watcher half needs python3-gi");
    } else {
        assert!(out.contains("CHILD-REGISTERED"), "{out}");
    }
}

/// Issue #2474: with `wait_for_host(false)` a missing host is its own
/// error, `TrayError::NoHost`, not `CreateFailed`.
#[test]
fn without_waiting_a_missing_host_is_no_host() {
    let Some(bus) = bus::PrivateBus::start("strict") else {
        return;
    };
    let out = bus::run_child("no_host::no_host_child", "strict", "", &bus);
    assert!(out.contains("CHILD-NO-HOST"), "{out}");
}

/// Runs only as the child of the tests above (`RINCH_2474_CHILD` set).
#[test]
fn no_host_child() {
    use std::io::BufRead;
    use std::time::{Duration, Instant};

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
            let script = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/hung_sni_watcher.py"
            );
            let gi = std::process::Command::new("python3")
                .args(["-c", "from gi.repository import Gio"])
                .status()
                .is_ok_and(|s| s.success());
            if !gi {
                eprintln!("SKIPPED-WATCHER");
                drop(tray);
                return;
            }
            let mut watcher = std::process::Command::new("python3")
                .arg(script)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .expect("python3 runs");
            let lines = std::io::BufReader::new(watcher.stdout.take().unwrap());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                for line in lines.lines().map_while(Result::ok) {
                    let _ = tx.send(line);
                }
            });
            let t0 = Instant::now();
            let mut registered = false;
            while t0.elapsed() < Duration::from_secs(10) {
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(line) if line.starts_with("register call") => {
                        registered = true;
                        break;
                    }
                    _ => {}
                }
            }
            let _ = watcher.kill();
            let _ = watcher.wait();
            assert!(registered, "the item never registered with the new watcher");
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
