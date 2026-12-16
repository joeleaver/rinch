//! The freedesktop backend against a private D-Bus bus with a fake
//! notification server.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use futures_lite::StreamExt;
use rinch_core::test_dbus::PrivateBus;
use zbus::zvariant::OwnedValue;
use zbus::{MessageStream, message::Type};

use super::request;
use crate::notification::backend::linux::{LinuxBackend, Route};
use crate::notification::{Backend, DismissReason, Event, NotificationError, Sink};

/// What the fake server was sent.
#[derive(Debug, Clone)]
enum Seen {
    Notify {
        app_name: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, String>,
        id: u32,
    },
    Close(u32),
}

/// What the test tells the fake server to do.
enum Do {
    Signal(&'static str, u32, Option<String>, u32),
}

/// A fake `org.freedesktop.Notifications` on `address`: answers `Notify`
/// with ids from 41 up (off the fixed point where rinch's and the
/// server's ids agree), answers `CloseNotification` with a
/// `NotificationClosed(id, 3)`, and closes a notification whose summary
/// is "early" *before* replying to its `Notify`. `GetCapabilities` answers
/// `body` and `actions`.
fn fake_server(address: String) -> (mpsc::Receiver<Seen>, tokio::sync::mpsc::UnboundedSender<Do>) {
    fake_server_with_caps(address, &["body", "actions"])
}

/// [`fake_server`], answering `GetCapabilities` with `caps`.
fn fake_server_with_caps(
    address: String,
    caps: &[&str],
) -> (mpsc::Receiver<Seen>, tokio::sync::mpsc::UnboundedSender<Do>) {
    let caps: Vec<String> = caps.iter().map(|c| c.to_string()).collect();
    let (seen_tx, seen_rx) = mpsc::channel();
    let (do_tx, mut do_rx) = tokio::sync::mpsc::unbounded_channel::<Do>();
    let (ready_tx, ready_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let conn = zbus::connection::Builder::address(address.as_str())
                .unwrap()
                .build()
                .await
                .unwrap();
            // The stream before the name: a connection hands an incoming
            // message only to the streams that exist when it arrives, so a
            // call sent once the test is told the name is owned would be
            // lost if the stream came after (#3477).
            let mut stream = MessageStream::from(&conn);
            conn.request_name("org.freedesktop.Notifications").await.unwrap();
            ready_tx.send(()).unwrap();
            let mut next_id = 41u32;
            let path = "/org/freedesktop/Notifications";
            let iface = "org.freedesktop.Notifications";
            loop {
                tokio::select! {
                    Some(cmd) = do_rx.recv() => match cmd {
                        Do::Signal(name, id, key, reason) => {
                            if let Some(key) = key {
                                conn.emit_signal(None::<()>, path, iface, name, &(id, key)).await.unwrap();
                            } else {
                                conn.emit_signal(None::<()>, path, iface, name, &(id, reason)).await.unwrap();
                            }
                        }
                    },
                    Some(Ok(msg)) = stream.next() => {
                        let header = msg.header();
                        if header.message_type() != Type::MethodCall {
                            continue;
                        }
                        match header.member().map(|m| m.as_str()) {
                            Some("Notify") => {
                                type Body = (String, u32, String, String, String, Vec<String>, HashMap<String, OwnedValue>, i32);
                                let (app_name, _, _, summary, body, actions, hints, _): Body =
                                    msg.body().deserialize().unwrap();
                                let hints = hints
                                    .into_iter()
                                    .filter_map(|(k, v)| Some((k, String::try_from(v).ok()?)))
                                    .collect();
                                let id = next_id;
                                next_id += 1;
                                if summary == "early" {
                                    conn.emit_signal(None::<()>, path, iface, "NotificationClosed", &(id, 2u32)).await.unwrap();
                                    // Give the client time to read the signal before the
                                    // reply: the order the stash exists for.
                                    std::thread::sleep(Duration::from_millis(300));
                                }
                                seen_tx.send(Seen::Notify { app_name, summary, body, actions, hints, id }).unwrap();
                                conn.reply(&header, &(id,)).await.unwrap();
                            }
                            Some("GetCapabilities") => {
                                conn.reply(&header, &(caps.clone(),)).await.unwrap();
                            }
                            Some("CloseNotification") => {
                                let (id,): (u32,) = msg.body().deserialize().unwrap();
                                seen_tx.send(Seen::Close(id)).unwrap();
                                conn.reply(&header, &()).await.unwrap();
                                conn.emit_signal(None::<()>, path, iface, "NotificationClosed", &(id, 3u32)).await.unwrap();
                            }
                            _ => {}
                        }
                    }
                    // The test is over (its sender dropped) or the bus is gone.
                    else => break,
                }
            }
        });
    });
    ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    (seen_rx, do_tx)
}

fn backend(address: &str) -> (LinuxBackend, mpsc::Receiver<(u64, Event)>) {
    backend_on(address, Route::Freedesktop)
}

/// A backend on `address` taking `route`, and the events it reports.
fn backend_on(address: &str, route: Route) -> (LinuxBackend, mpsc::Receiver<(u64, Event)>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let sink: Sink = std::sync::Arc::new(move |id, ev| {
        let _ = tx.lock().unwrap().send((id, ev));
    });
    (
        LinuxBackend::start(Some(address.to_string()), route, sink).unwrap(),
        rx,
    )
}
use std::sync::Mutex;

const WAIT: Duration = Duration::from_secs(10);

fn notified(
    seen: &mpsc::Receiver<Seen>,
) -> (
    String,
    String,
    String,
    Vec<String>,
    HashMap<String, String>,
    u32,
) {
    match seen.recv_timeout(WAIT).expect("the server got a Notify") {
        Seen::Notify {
            app_name,
            summary,
            body,
            actions,
            hints,
            id,
        } => (app_name, summary, body, actions, hints, id),
        other => panic!("expected Notify, got {other:?}"),
    }
}

#[test]
fn notify_click_expiry_and_close_round_trip_through_a_server() {
    let bus = PrivateBus::start("roundtrip");
    let (seen, server) = fake_server(bus.address().to_string());
    let (backend, events) = backend(bus.address());

    // A click.
    let mut req = request(
        "Hotkey unavailable",
        "Ctrl+Alt+Space is taken.",
        Some("/tmp/a b.png"),
    );
    req.id = 7;
    backend.show(req).unwrap();
    let (app_name, summary, body, actions, hints, server_id) = notified(&seen);
    assert_eq!(app_name, "Bear");
    assert_eq!(summary, "Hotkey unavailable");
    assert_eq!(body, "Ctrl+Alt+Space is taken.");
    assert_eq!(actions, vec!["default".to_string(), "Open".to_string()]);
    assert_eq!(hints.get("desktop-entry").map(String::as_str), Some("bear"));
    assert_eq!(
        hints.get("image-path").map(String::as_str),
        Some("file:///tmp/a%20b.png")
    );
    assert_eq!(server_id, 41);
    // Another app's notification, and a non-default action: neither is ours.
    server
        .send(Do::Signal("ActionInvoked", 999, Some("default".into()), 0))
        .ok();
    server
        .send(Do::Signal(
            "ActionInvoked",
            server_id,
            Some("reply".into()),
            0,
        ))
        .ok();
    assert!(
        events.recv_timeout(Duration::from_millis(500)).is_err(),
        "neither another app's click nor another action is a click on ours"
    );
    server
        .send(Do::Signal(
            "ActionInvoked",
            server_id,
            Some("default".into()),
            0,
        ))
        .ok();
    assert_eq!(events.recv_timeout(WAIT).unwrap(), (7, Event::Clicked));

    // An expiry, reason 1.
    let mut req = request("second", "", None);
    req.id = 8;
    req.wants_click = false;
    backend.show(req).unwrap();
    let (_, _, _, actions, hints, server_id) = notified(&seen);
    assert!(actions.is_empty(), "no click callback, no action");
    assert!(!hints.contains_key("image-path"));
    server
        .send(Do::Signal("NotificationClosed", server_id, None, 1))
        .ok();
    assert_eq!(
        events.recv_timeout(WAIT).unwrap(),
        (8, Event::Dismissed(DismissReason::Expired))
    );

    // The app closes one.
    let mut req = request("third", "", None);
    req.id = 9;
    backend.show(req).unwrap();
    let (_, _, _, _, _, server_id) = notified(&seen);
    backend.close(9);
    match seen.recv_timeout(WAIT).unwrap() {
        Seen::Close(id) => assert_eq!(id, server_id),
        other => panic!("expected CloseNotification, got {other:?}"),
    }
    assert_eq!(
        events.recv_timeout(WAIT).unwrap(),
        (9, Event::Dismissed(DismissReason::Closed))
    );

    // Closed by the server before its Notify reply was read.
    let mut req = request("early", "", None);
    req.id = 10;
    backend.show(req).unwrap();
    notified(&seen);
    assert_eq!(
        events.recv_timeout(WAIT).unwrap(),
        (10, Event::Dismissed(DismissReason::Dismissed))
    );

    // Nothing else arrived (the other app's click, the "reply" action).
    assert!(events.recv_timeout(Duration::from_millis(300)).is_err());
    drop(bus);
}

#[test]
fn no_server_on_the_bus_is_a_no_service_error() {
    let bus = PrivateBus::start("noserver");
    let (backend, events) = backend(bus.address());
    let mut req = request("t", "", None);
    req.id = 3;
    backend.show(req).unwrap();
    match events.recv_timeout(WAIT).unwrap() {
        (3, Event::Failed(NotificationError::NoService(m))) => {
            assert!(m.contains("org.freedesktop.Notifications"), "{m}")
        }
        other => panic!("expected NoService, got {other:?}"),
    }
}

#[test]
fn no_bus_is_a_no_service_error() {
    let dir = std::env::temp_dir().join(format!("rinch-notif-nobus-{}", std::process::id()));
    let (backend, events) = backend(&format!("unix:path={}/absent", dir.display()));
    let mut req = request("t", "", None);
    req.id = 4;
    backend.show(req).unwrap();
    match events.recv_timeout(WAIT).unwrap() {
        (4, Event::Failed(NotificationError::NoService(m))) => {
            assert!(m.contains("no D-Bus session bus"), "{m}")
        }
        other => panic!("expected NoService, got {other:?}"),
    }
}

mod actions;
mod click_tokens;
mod dead_bus;
mod portal;
mod portal_fake;
mod portal_icon;
mod restart_order;
mod review_1535;
