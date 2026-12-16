//! The session bus dying under the backend (#3645).
//!
//! The bus task sees its connection end, handles what it had read, and ends
//! the connection's notifications itself; the next command makes a new
//! connection rather than failing on the dead one.

use super::actions::ask;
use super::review_1535::rq;
use super::*;

/// The bus dies with a notification showing: the app hears of it then, not
/// at its next `show`. A `show` once a bus is back reaches the new server,
/// with no failure on the dead connection first.
#[test]
fn a_dead_bus_ends_its_notifications_when_it_dies_3645() {
    let mut bus = PrivateBus::start("deadbus");
    // No guid: the daemon that comes back has a new one.
    let address = bus.socket_address();
    let (seen_a, _server_a) = fake_server(address.clone());
    let (backend, events) = backend(&address);
    backend.show(rq(7)).unwrap();
    notified(&seen_a);
    // Answered after the `Notify` reply is recorded: commands run in order.
    assert!(ask(&backend).is_ok());
    bus.stop();
    assert_eq!(
        events.recv_timeout(WAIT).ok(),
        Some((7, Event::Dismissed(DismissReason::Unknown))),
        "reported when the bus dies, with no command after it"
    );

    bus.restart();
    let (seen_b, server_b) = fake_server(address.clone());
    backend.show(rq(8)).unwrap();
    let (_, _, _, _, _, sid) = notified(&seen_b);
    server_b
        .send(Do::Signal("ActionInvoked", sid, Some("default".into()), 0))
        .ok();
    assert_eq!(events.recv_timeout(WAIT).ok(), Some((8, Event::Clicked)));
    assert!(events.recv_timeout(Duration::from_millis(500)).is_err());
}
