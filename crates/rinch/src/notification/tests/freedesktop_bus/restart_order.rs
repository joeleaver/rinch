//! A server's signals and its departure, read in the bus's order (#3635).
//!
//! The backend reads the service's signals and its `NameOwnerChanged` on one
//! task, joined in the order the bus delivered them. These run against a
//! private bus with fake servers, with no pause between a server's last
//! signal and its leaving, or between a restart and the new server's first
//! signal.

use super::review_1535::{Ctl, rq, server};
use super::*;

fn activated(token: &str, event: Event) -> Event {
    Event::Activated {
        token: token.into(),
        event: Box::new(event),
    }
}

/// The server sends a token and a click, then leaves at once. The click is
/// read before the departure, so the app gets the click, with its token, and
/// no dismissal after it.
#[test]
fn a_click_sent_just_before_the_server_leaves_is_a_click_3635() {
    let bus = PrivateBus::start("lastclick");
    let (seen, ctl, h) = server(bus.address().to_string(), 41);
    let (backend, events) = backend(bus.address());
    backend.show(rq(7)).unwrap();
    let (_, _, _, _, _, sid) = notified(&seen);
    ctl.send(Ctl::Signal("ActivationToken", sid, Some("tok".into()), 0))
        .ok();
    ctl.send(Ctl::Signal("ActionInvoked", sid, Some("default".into()), 0))
        .ok();
    ctl.send(Ctl::Stop).ok();
    h.join().unwrap();
    assert_eq!(
        events.recv_timeout(WAIT).ok(),
        Some((7, activated("tok", Event::Clicked)))
    );
    assert!(
        events.recv_timeout(Duration::from_millis(500)).is_err(),
        "nothing after the click"
    );
}

/// A server leaves and a new one takes the name, reusing its ids, and is
/// clicked with a token as soon as it has answered: the old notification
/// ends, the new one's click comes with its token.
#[test]
fn a_restarted_servers_first_token_and_click_reach_us_3635() {
    let bus = PrivateBus::start("restartorder");
    let (seen_a, ctl_a, ha) = server(bus.address().to_string(), 41);
    let (backend, events) = backend(bus.address());
    backend.show(rq(7)).unwrap();
    notified(&seen_a);
    ctl_a.send(Ctl::Stop).ok();
    ha.join().unwrap();
    let (seen_b, ctl_b, _hb) = server(bus.address().to_string(), 41);
    backend.show(rq(8)).unwrap();
    let (_, _, _, _, _, sid) = notified(&seen_b);
    assert_eq!(sid, 41, "the new server reuses the old one's id");
    ctl_b
        .send(Ctl::Signal("ActivationToken", sid, Some("tok-b".into()), 0))
        .ok();
    ctl_b
        .send(Ctl::Signal("ActionInvoked", sid, Some("default".into()), 0))
        .ok();
    assert_eq!(
        events.recv_timeout(WAIT).ok(),
        Some((7, Event::Dismissed(DismissReason::Unknown)))
    );
    assert_eq!(
        events.recv_timeout(WAIT).ok(),
        Some((8, activated("tok-b", Event::Clicked)))
    );
    assert!(events.recv_timeout(Duration::from_millis(500)).is_err());
}

/// The bus itself restarts. A new daemon numbers unique names from the start
/// again, so the new server, its first client, gets the name the old server
/// had, and the new connection's positions start from 0 again. The old
/// server's departure, at a position past where the new connection is, must
/// not end the new server's notification.
#[test]
fn a_new_bus_does_not_inherit_the_last_ones_departures_3635() {
    let mut bus = PrivateBus::start("newbus");
    // No guid: the daemon that comes back has a new one.
    let address = bus.socket_address();
    let (seen_a, ctl_a, ha) = server(address.clone(), 41);
    let (backend, events) = backend(&address);
    // Enough messages on the first connection that its server's departure
    // lies past the second connection's first `Notify` reply.
    for id in 1..=30 {
        backend.show(rq(id)).unwrap();
        notified(&seen_a);
    }
    ctl_a.send(Ctl::Stop).ok();
    ha.join().unwrap();
    let mut ended: Vec<u64> = (1..=30)
        .map(|_| match events.recv_timeout(WAIT).unwrap() {
            (id, Event::Dismissed(DismissReason::Unknown)) => id,
            other => panic!("expected a dismissal, got {other:?}"),
        })
        .collect();
    ended.sort();
    assert_eq!(ended, (1..=30).collect::<Vec<_>>());

    bus.stop();
    std::thread::sleep(Duration::from_millis(300));
    backend.show(rq(31)).unwrap();
    assert!(matches!(
        events.recv_timeout(WAIT),
        Ok((31, Event::Failed(NotificationError::NoService(_))))
    ));
    bus.restart();
    let (seen_b, ctl_b, _hb) = server(address.clone(), 41);
    backend.show(rq(32)).unwrap();
    let (_, _, _, _, _, sid) = notified(&seen_b);
    ctl_b
        .send(Ctl::Signal("ActionInvoked", sid, Some("default".into()), 0))
        .ok();
    assert_eq!(events.recv_timeout(WAIT).ok(), Some((32, Event::Clicked)));
    assert!(events.recv_timeout(Duration::from_millis(500)).is_err());
}
