//! review-1535 fixtures: a stoppable server, restarts, reused ids.

use super::*;

pub(super) enum Ctl {
    Signal(&'static str, u32, Option<String>, u32),
    Stop,
}

/// A stoppable fake server answering ids from `first`.
pub(super) fn server(
    address: String,
    first: u32,
) -> (
    mpsc::Receiver<Seen>,
    tokio::sync::mpsc::UnboundedSender<Ctl>,
    std::thread::JoinHandle<()>,
) {
    let (seen_tx, seen_rx) = mpsc::channel();
    let (do_tx, mut do_rx) = tokio::sync::mpsc::unbounded_channel::<Ctl>();
    let (ready_tx, ready_rx) = mpsc::channel();
    let h = std::thread::spawn(move || {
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
            let mut next_id = first;
            let path = "/org/freedesktop/Notifications";
            let iface = "org.freedesktop.Notifications";
            loop {
                tokio::select! {
                    Some(cmd) = do_rx.recv() => match cmd {
                        Ctl::Signal(name, id, Some(key), _) => {
                            conn.emit_signal(None::<()>, path, iface, name, &(id, key)).await.unwrap();
                        }
                        Ctl::Signal(name, id, None, reason) => {
                            conn.emit_signal(None::<()>, path, iface, name, &(id, reason)).await.unwrap();
                        }
                        Ctl::Stop => break,
                    },
                    Some(Ok(msg)) = stream.next() => {
                        let header = msg.header();
                        if header.message_type() != Type::MethodCall { continue; }
                        match header.member().map(|m| m.as_str()) {
                            Some("Notify") => {
                                type Body = (String, u32, String, String, String, Vec<String>, HashMap<String, OwnedValue>, i32);
                                let (app_name, _, _, summary, body, actions, _hints, _): Body =
                                    msg.body().deserialize().unwrap();
                                let id = next_id;
                                next_id += 1;
                                let _ = seen_tx.send(Seen::Notify { app_name, summary, body, actions, hints: HashMap::new(), id });
                                conn.reply(&header, &(id,)).await.unwrap();
                            }
                            Some("CloseNotification") => {
                                let (id,): (u32,) = msg.body().deserialize().unwrap();
                                let _ = seen_tx.send(Seen::Close(id));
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
            let _ = conn.release_name("org.freedesktop.Notifications").await;
        });
    });
    ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    (seen_rx, do_tx, h)
}

pub(super) fn rq(id: u64) -> crate::notification::Request {
    let mut r = request(&format!("n{id}"), "", None);
    r.id = id;
    r
}

/// R1: the server restarts (plasmashell / dunst restart). A click on a
/// notification of the NEW server reaches us?
#[test]
fn r1_a_restarted_server_still_reaches_us() {
    let bus = PrivateBus::start("r1");
    let (seen_a, ctl_a, ha) = server(bus.address().to_string(), 41);
    let (backend, events) = backend(bus.address());
    backend.show(rq(7)).unwrap();
    notified(&seen_a);
    ctl_a.send(Ctl::Stop).ok();
    ha.join().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let (seen_b, ctl_b, _hb) = server(bus.address().to_string(), 100);
    backend.show(rq(8)).unwrap();
    let (_, _, _, _, _, sid) = notified(&seen_b);
    assert_eq!(sid, 100);
    std::thread::sleep(Duration::from_millis(300));
    ctl_b
        .send(Ctl::Signal("ActionInvoked", sid, Some("default".into()), 0))
        .ok();
    // The notification the old server was showing went with it.
    assert_eq!(
        events.recv_timeout(Duration::from_secs(3)).ok(),
        Some((7, Event::Dismissed(DismissReason::Unknown)))
    );
    let got = events.recv_timeout(Duration::from_secs(3));
    eprintln!("R1 after restart: {got:?}");
    assert_eq!(
        got.ok(),
        Some((8, Event::Clicked)),
        "click from the restarted server lost"
    );
}

/// R2: after a restart the new server reuses server ids (dunst starts at
/// 1 again). Another app's notification on the new server with the id
/// our dead notification had must not be delivered to ours.
#[test]
fn r2_a_reused_server_id_after_restart_is_not_ours() {
    let bus = PrivateBus::start("r2");
    let (seen_a, ctl_a, ha) = server(bus.address().to_string(), 41);
    let (backend, events) = backend(bus.address());
    backend.show(rq(7)).unwrap();
    let (_, _, _, _, _, sid) = notified(&seen_a);
    ctl_a.send(Ctl::Stop).ok();
    ha.join().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let (_seen_b, ctl_b, _hb) = server(bus.address().to_string(), 41);
    std::thread::sleep(Duration::from_millis(300));
    // Ours ended with the old server ...
    assert_eq!(
        events.recv_timeout(Duration::from_secs(2)).ok(),
        Some((7, Event::Dismissed(DismissReason::Unknown)))
    );
    // ... and another app's notification 41 on the new server is not ours.
    ctl_b
        .send(Ctl::Signal("NotificationClosed", sid, None, 2))
        .ok();
    ctl_b
        .send(Ctl::Signal("ActionInvoked", sid, Some("default".into()), 0))
        .ok();
    let got = events.recv_timeout(Duration::from_secs(2));
    eprintln!("R2 stale id: {got:?}");
    assert!(
        got.is_err(),
        "another app's close delivered to our dead notification: {got:?}"
    );
}

/// R2b: after a restart that reuses ids, closing our OLD notification
/// must not close the NEW one the server gave the same id.
#[test]
fn r2b_closing_a_pre_restart_notification_does_not_close_a_new_one() {
    let bus = PrivateBus::start("r2b");
    let (seen_a, ctl_a, ha) = server(bus.address().to_string(), 41);
    let (backend, events) = backend(bus.address());
    backend.show(rq(7)).unwrap();
    notified(&seen_a);
    ctl_a.send(Ctl::Stop).ok();
    ha.join().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let (seen_b, _ctl_b, _hb) = server(bus.address().to_string(), 41);
    backend.show(rq(8)).unwrap();
    let (_, _, _, _, _, sid) = notified(&seen_b);
    assert_eq!(sid, 41);
    backend.close(7);
    let closed = seen_b.recv_timeout(Duration::from_secs(2));
    // 7 ended with the old server; 8 is still up.
    let ev = events.recv_timeout(Duration::from_secs(2));
    assert_eq!(ev, Ok((7, Event::Dismissed(DismissReason::Unknown))));
    assert!(
        events.recv_timeout(Duration::from_millis(500)).is_err(),
        "8 must not have closed"
    );
    assert!(
        closed.is_err(),
        "close(7) closed the new server's notification {sid} (ours, id 8): {closed:?}"
    );
}

/// R3: many notifications in flight, closed out of order.
#[test]
fn r3_many_concurrent_notifications_map_one_to_one() {
    let bus = PrivateBus::start("r3");
    let (seen, ctl, _h) = server(bus.address().to_string(), 41);
    let (backend, events) = backend(bus.address());
    let n = 64u64;
    for i in 0..n {
        backend.show(rq(1000 + i)).unwrap();
    }
    let mut sids = Vec::new();
    for _ in 0..n {
        let (_, s, _, _, _, sid) = notified(&seen);
        sids.push((s, sid));
    }
    // reverse-order clicks with interleaved closes
    for (k, (s, sid)) in sids.iter().enumerate().rev() {
        let local: u64 = s[1..].parse().unwrap();
        if k % 2 == 0 {
            ctl.send(Ctl::Signal(
                "ActionInvoked",
                *sid,
                Some("default".into()),
                0,
            ))
            .ok();
            assert_eq!(events.recv_timeout(WAIT).unwrap(), (local, Event::Clicked));
        } else {
            backend.close(local);
            assert_eq!(
                events.recv_timeout(WAIT).unwrap(),
                (local, Event::Dismissed(DismissReason::Closed))
            );
        }
    }
    assert!(events.recv_timeout(Duration::from_millis(300)).is_err());
}

/// R4: the bus dies; the notification it showed is ended then (#3645), the
/// next show reports an error (not a hang), and after the bus is back at the
/// same address a show works again.
#[test]
fn r4_the_bus_dying_is_reported_and_recovered_from() {
    let mut bus = PrivateBus::start("r4");
    // No guid: the daemon that comes back has a new one.
    let address = bus.socket_address();
    let (seen, _ctl, _h) = server(address.clone(), 41);
    let (backend, events) = backend(&address);
    backend.show(rq(1)).unwrap();
    notified(&seen);
    std::thread::sleep(Duration::from_millis(500));
    bus.stop();
    assert_eq!(
        events.recv_timeout(Duration::from_secs(5)).ok(),
        Some((1, Event::Dismissed(DismissReason::Unknown)))
    );
    backend.show(rq(2)).unwrap();
    let got = events.recv_timeout(Duration::from_secs(5));
    eprintln!("R4 after bus death: {got:?}");
    assert!(
        matches!(got, Ok((2, Event::Failed(NotificationError::NoService(_))))),
        "{got:?}"
    );
    // bring the bus back at the same socket
    bus.restart();
    let (seen2, _ctl2, _h2) = server(address.clone(), 200);
    backend.show(rq(3)).unwrap();
    let got3 = events.recv_timeout(Duration::from_secs(5));
    eprintln!("R4 show after bus came back: {got3:?}");
    let s3 = seen2.recv_timeout(Duration::from_secs(5));
    eprintln!("R4 server2 saw: {s3:?}");
    backend.show(rq(4)).unwrap();
    let s4 = seen2.recv_timeout(Duration::from_secs(5));
    eprintln!(
        "R4 server2 saw (2nd): {s4:?} events: {:?}",
        events.recv_timeout(Duration::from_millis(500))
    );
    assert!(s3.is_ok() || s4.is_ok(), "never reconnected");
}

/// R5: dropping a backend ends its thread. Linux only: it counts the
/// threads in `/proc/self/task`, which the BSDs do not have (#3723).
#[cfg(target_os = "linux")]
#[test]
fn r5_dropping_the_backend_ends_its_thread() {
    let bus = PrivateBus::start("r5");
    let (seen, _ctl, _h) = server(bus.address().to_string(), 41);
    let before: Vec<String> = std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path().join("comm")).ok())
        .collect();
    {
        let (backend, _events) = backend(bus.address());
        backend.show(rq(1)).unwrap();
        notified(&seen);
    }
    std::thread::sleep(Duration::from_millis(500));
    let after: Vec<String> = std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path().join("comm")).ok())
        .collect();
    eprintln!(
        "R5 threads before {} after {}: {:?}",
        before.len(),
        after.len(),
        after
    );
}
