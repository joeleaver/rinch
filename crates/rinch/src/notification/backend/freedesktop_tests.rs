//! The bus task and a connection given up on, against a private D-Bus bus
//! with a stand-in server, with the test holding the runtime still (#3645).

use std::sync::mpsc;
use std::time::Duration;

use rinch_core::test_dbus::PrivateBus;

use super::*;

const WAIT: Duration = Duration::from_secs(10);

/// A connection on `address` that owns the notification service and, when
/// told to, sends `ActionInvoked(id, "default")`; it answers each request
/// once the signal has been written. Runs on a thread of its own, so it
/// works while the test's runtime is held still. Answers its unique name.
fn clicker(address: String) -> (String, mpsc::Sender<u32>, mpsc::Receiver<()>) {
    let (name_tx, name_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel::<u32>();
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let conn = connect(Some(&address)).await.unwrap();
            conn.request_name(DEST).await.unwrap();
            let unique = conn.unique_name().unwrap().to_string();
            name_tx.send(unique).unwrap();
            while let Ok(id) = go_rx.recv() {
                conn.emit_signal(
                    None::<()>,
                    PATH,
                    IFACE,
                    "ActionInvoked",
                    &(id, DEFAULT_ACTION),
                )
                .await
                .unwrap();
                done_tx.send(()).unwrap();
            }
        });
    });
    let name = name_rx
        .recv_timeout(WAIT)
        .expect("the stand-in owns the name");
    (name, go_tx, done_rx)
}

/// A bus position on `live`'s connection, as a `Notify` reply carries.
async fn a_position(live: &Live) -> Sequence {
    live.proxy
        .connection()
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetId",
            &(),
        )
        .await
        .unwrap()
        .recv_position()
}

/// The bus delivers a click and then dies before the bus task has handled
/// it (the test holds the runtime still, so the bus task does not run until
/// the daemon is gone). The command loop gives up on the connection the way
/// it does after an `InputOutput` error ([`Live::retire`]): the click is
/// still the click, and nothing else is reported for it. When the loop
/// aborted the bus task instead, the click was lost and the notification was
/// later reported `Dismissed(Unknown)`. Where zbus's socket reader runs
/// depends on its mode: in `async-io` mode (this build) on zbus's own thread,
/// which queues the click and the end for the task meanwhile; in tokio mode
/// (another crate may switch it) on this runtime, so both wait in the socket
/// and `retire`'s shut must not drop them.
#[test]
fn a_click_the_bus_delivered_before_it_died_is_the_click_3645() {
    let mut bus = PrivateBus::start("deadclick");
    let (server, go, done) = clicker(bus.address().to_string());
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let sink: Sink = Arc::new(move |id, ev| {
        let _ = tx.lock().unwrap().send((id, ev));
    });
    let ids = Arc::new(Mutex::new(Ids::default()));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let live = open(Some(bus.address()), &ids, &sink).await.unwrap();
        let at = a_position(&live).await;
        let mut stale = Vec::new();
        let early = ids.lock().unwrap().insert(&server, 41, 7, at, &mut stale);
        assert_eq!((early, stale.len()), (None, 0));
        // From here to `retire` nothing yields: the bus task cannot run.
        go.send(41).unwrap();
        done.recv_timeout(WAIT).expect("the click was sent");
        // Time for the daemon to pass the signal on before it is killed.
        std::thread::sleep(Duration::from_millis(300));
        bus.stop();
        assert!(rx.try_recv().is_err(), "nothing handled yet");
        live.retire().await;
    });
    assert_eq!(rx.try_recv().ok(), Some((7, Event::Clicked)));
    assert!(rx.try_recv().is_err(), "nothing after the click");
    assert!(ids.lock().unwrap().by_local.is_empty());
}
