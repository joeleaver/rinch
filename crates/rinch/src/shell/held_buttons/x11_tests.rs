//! The X11 answer's tests (#381, #3661). The live ones run on a **private**
//! Xvfb that each test starts for itself (`-displayfd`), never the session's
//! own server, since they press real buttons there. A rootless Xwayland does
//! not do: its XTEST leaves the server's button state alone.
//!
//! Without Xvfb on `PATH` (or at `$RINCH_XVFB`) a live test says so and
//! passes, unless `RINCH_REQUIRE_XVFB` is set and not empty — CI's `unit`
//! shards set it and install `xvfb`, so the query itself cannot pass unrun.
//! An Xvfb that is there but does not start (no display number) fails the
//! test either way.

use std::cell::Cell;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xinput::{
    ConnectionExt as _, HierarchyChange, HierarchyChangeData, HierarchyChangeDataAddMaster,
};
use x11rb::protocol::xproto;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::x11::*;

/// Bit `n` of the XInput 2 mask is button `n`: 1–3 and 8 and up count, the
/// wheels (4–7) and the unused bit 0 do not.
#[test]
fn the_xi_mask_counts_buttons_but_not_wheels() {
    let one = |n: u32| {
        let mut words = vec![0u32; n as usize / 32 + 1];
        words[n as usize / 32] = 1 << (n % 32);
        words
    };
    for n in [1, 2, 3, 8, 9, 10, 31, 32, 40] {
        assert!(xi_mask_holds(&one(n)), "button {n} held");
    }
    for n in [0, 4, 5, 6, 7] {
        assert!(!xi_mask_holds(&one(n)), "bit {n} is no held button");
    }
    assert!(!xi_mask_holds(&[]));
    assert!(!xi_mask_holds(&[0, 0]));
}

/// A display that cannot be opened is tried again only after
/// [`RECONNECT_AFTER`], and answers `None` at once until then: before #3661
/// every question tried to connect again (on a remote display, each one a
/// network timeout on the event loop's thread).
#[test]
fn a_failed_connect_is_tried_again_only_after_the_back_off() {
    let mut link = Link::<RustConnection>::default();
    let tries = Cell::new(0);
    let failing = || {
        tries.set(tries.get() + 1);
        None
    };
    let t0 = Instant::now();
    assert_eq!(link.any_button_held(t0, failing), None);
    assert_eq!(tries.get(), 1);
    for later in [1, 500, 999] {
        let at = t0 + Duration::from_millis(later);
        assert_eq!(link.any_button_held(at, failing), None);
    }
    assert_eq!(tries.get(), 1, "not tried again within the back-off");
    assert_eq!(link.any_button_held(t0 + RECONNECT_AFTER, failing), None);
    assert_eq!(tries.get(), 2, "tried again after it");
    let t1 = t0 + RECONNECT_AFTER + Duration::from_millis(3);
    assert_eq!(link.any_button_held(t1, failing), None);
    assert_eq!(tries.get(), 2, "and the back-off starts over");
}

/// A private Xvfb, killed on drop.
struct PrivateX {
    child: Child,
    display: String,
}

impl Drop for PrivateX {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl PrivateX {
    /// Starts one, or says why not and answers `None` (a failure where
    /// `RINCH_REQUIRE_XVFB` is set).
    fn start(test: &str) -> Option<Self> {
        let xvfb = std::env::var_os("RINCH_XVFB").unwrap_or_else(|| "Xvfb".into());
        // `-displayfd 1`: Xvfb picks a free display and writes its number
        // to stdout once it accepts connections.
        let spawned = Command::new(&xvfb)
            .args(["-displayfd", "1", "-nolisten", "tcp", "-screen", "0"])
            .arg("640x480x24")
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
                eprintln!("{test}: no {xvfb:?} ({e}), not run");
                return None;
            }
        };
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("piped"))
            .read_line(&mut line)
            .expect("Xvfb's display number");
        let number = line.trim();
        assert!(
            !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()),
            "Xvfb wrote no display number ({line:?}): it did not start"
        );
        Some(Self {
            display: format!(":{number}"),
            child,
        })
    }

    fn connect(&self) -> (RustConnection, usize) {
        RustConnection::connect(Some(&self.display)).expect("the private Xvfb")
    }

    fn probe(&self) -> Probe<RustConnection> {
        let (conn, screen) = self.connect();
        Probe::new(conn, screen).expect("a probe")
    }
}

/// Presses or releases `button` through XTEST, on `conn`'s client pointer.
fn fake(conn: &RustConnection, button: u8, down: bool) {
    let root = conn.setup().roots[0].root;
    let ty = if down {
        xproto::BUTTON_PRESS_EVENT
    } else {
        xproto::BUTTON_RELEASE_EVENT
    };
    conn.xtest_fake_input(ty, button, 0, root, 0, 0, 0).unwrap();
    conn.sync().unwrap();
}

/// XTEST presses and releases each button on the private server, and the
/// query follows the server's state, not any event a client received.
#[test]
fn xtest_buttons_are_seen_held_and_released() {
    let Some(x) = PrivateX::start("xtest_buttons_are_seen_held_and_released") else {
        return;
    };
    let (conn, _) = x.connect();
    let mut xi = x.probe();
    assert!(!xi.xi_pointers.is_empty(), "Xvfb has XInput 2");
    let mut core = Probe {
        xi_pointers: Vec::new(),
        ..x.probe()
    };
    let mut both = || {
        let answer = xi.any_button_held();
        assert_eq!(core.any_button_held(), answer, "core agrees on 1-5");
        answer
    };
    assert_eq!(both(), Some(false), "nothing held at the start");
    for button in 1..=3 {
        fake(&conn, button, true);
        assert_eq!(both(), Some(true), "button {button} held");
        fake(&conn, button, false);
        assert_eq!(both(), Some(false), "button {button} released");
    }
    // A wheel notch is a press and release of button 4: never "held".
    fake(&conn, 4, true);
    assert_eq!(both(), Some(false), "the wheel holds nothing");
    fake(&conn, 4, false);
    // A chord: one button still held after the other's release.
    fake(&conn, 1, true);
    fake(&conn, 3, true);
    fake(&conn, 3, false);
    assert_eq!(both(), Some(true), "the left is still held");
    fake(&conn, 1, false);
    assert_eq!(both(), Some(false));
    drop(both);
    // Back and forward (8, 9): only XInput 2 has a bit for them.
    for button in [8, 9] {
        fake(&conn, button, true);
        assert_eq!(xi.any_button_held(), Some(true), "button {button} held");
        fake(&conn, button, false);
        assert_eq!(
            xi.any_button_held(),
            Some(false),
            "button {button} released"
        );
    }
    // A horizontal wheel notch (6) holds nothing either.
    fake(&conn, 6, true);
    assert_eq!(
        xi.any_button_held(),
        Some(false),
        "the side wheel holds nothing"
    );
    fake(&conn, 6, false);
}

/// A master pointer made after the probe opened (`xinput create-master`) is
/// asked too: the probe follows the device hierarchy's events. Before #3661
/// it read the masters once per connection, and a button held on the new one
/// read as "nothing held" — a live drag from that pointer would have been
/// cancelled.
#[test]
fn a_master_pointer_made_later_is_asked() {
    let Some(x) = PrivateX::start("a_master_pointer_made_later_is_asked") else {
        return;
    };
    let (conn, _) = x.connect();
    let mut probe = x.probe();
    let first = probe.xi_pointers.clone();
    assert_eq!(first.len(), 1, "one master pointer at the start");
    assert_eq!(probe.any_button_held(), Some(false));

    let name = b"rinch-3661".to_vec();
    // AddMaster: 8 bytes, then the name padded to 4, in 4-byte units.
    let len = u16::try_from((8 + name.len().div_ceil(4) * 4) / 4).unwrap();
    conn.xinput_xi_change_hierarchy(&[HierarchyChange {
        len,
        data: HierarchyChangeData::AddMaster(HierarchyChangeDataAddMaster {
            send_core: true,
            enable: true,
            name,
        }),
    }])
    .unwrap()
    .check()
    .unwrap();
    let devices = conn
        .xinput_xi_query_device(x11rb::protocol::xinput::Device::ALL_MASTER)
        .unwrap()
        .reply()
        .unwrap();
    let added = devices
        .infos
        .iter()
        .find(|d| {
            d.type_ == x11rb::protocol::xinput::DeviceType::MASTER_POINTER
                && !first.contains(&d.deviceid)
        })
        .expect("the new master pointer")
        .deviceid;
    // This client's XTEST input now goes through the new master's own
    // XTEST device: the first master holds nothing.
    conn.xinput_xi_set_client_pointer(x11rb::NONE, added)
        .unwrap()
        .check()
        .unwrap();
    // The hierarchy event is in the probe's socket once a round trip on its
    // connection has returned; the probe reads it before its own question.
    probe.conn.sync().unwrap();

    fake(&conn, 1, true);
    assert_eq!(
        probe.any_button_held(),
        Some(true),
        "the new master's button is seen held"
    );
    assert_eq!(probe.xi_pointers.len(), 2, "both masters are asked");
    fake(&conn, 1, false);
    assert_eq!(probe.any_button_held(), Some(false));
}

/// The shared link opens a probe, answers through it, and opens another
/// when the connection breaks (the server went away and came back).
#[test]
fn the_link_answers_and_reconnects() {
    let Some(x) = PrivateX::start("the_link_answers_and_reconnects") else {
        return;
    };
    let (conn, _) = x.connect();
    let mut link = Link::default();
    let opened = Cell::new(0);
    let open = |display: &str| {
        opened.set(opened.get() + 1);
        let (conn, screen) = RustConnection::connect(Some(display)).ok()?;
        Probe::new(conn, screen)
    };
    let t0 = Instant::now();
    assert_eq!(link.any_button_held(t0, || open(&x.display)), Some(false));
    fake(&conn, 2, true);
    assert_eq!(link.any_button_held(t0, || open(&x.display)), Some(true));
    fake(&conn, 2, false);
    assert_eq!(opened.get(), 1, "one connection, kept");

    let display = x.display.clone();
    drop(conn);
    drop(x);
    assert_eq!(link.any_button_held(t0, || open(&display)), None, "broken");
    let Some(y) = PrivateX::start("the_link_answers_and_reconnects") else {
        return;
    };
    let (conn, _) = y.connect();
    fake(&conn, 1, true);
    // The broken connection was dropped, not backed off: the next question
    // opens a new one at once.
    assert_eq!(link.any_button_held(t0, || open(&y.display)), Some(true));
    assert_eq!(opened.get(), 2);
    fake(&conn, 1, false);
}
