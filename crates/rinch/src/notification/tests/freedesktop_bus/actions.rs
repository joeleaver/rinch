//! Action buttons and `GetCapabilities` (#3307) through a fake server on a
//! private bus.

use super::*;
use crate::notification::Capabilities;

#[test]
fn an_action_round_trips_and_ends_the_notification() {
    let Some(bus) = private_bus("actions") else {
        return;
    };
    let (seen, server) = fake_server(bus.address.clone());
    let (backend, events) = backend(&bus.address);

    let mut req = request("Bob started a call", "standup", None);
    req.id = 12;
    req.actions = vec!["Not now".into(), "Join".into()];
    backend.show(req).unwrap();
    let (_, _, _, actions, _, server_id) = notified(&seen);
    assert_eq!(
        actions,
        [
            "default",
            "Open",
            "rinch-action-0",
            "Not now",
            "rinch-action-1",
            "Join"
        ]
    );

    // The app's own id, and a key rinch never sent: not a press.
    for key in ["join", "rinch-action-01"] {
        server
            .send(Do::Signal("ActionInvoked", server_id, Some(key.into()), 0))
            .ok();
    }
    assert!(events.recv_timeout(Duration::from_millis(500)).is_err());

    server
        .send(Do::Signal(
            "ActionInvoked",
            server_id,
            Some("rinch-action-1".into()),
            0,
        ))
        .ok();
    assert_eq!(events.recv_timeout(WAIT).unwrap(), (12, Event::Action(1)));
    // The close the server sends after an action reaches nobody: the action
    // ended the mapping.
    server
        .send(Do::Signal("NotificationClosed", server_id, None, 2))
        .ok();
    assert!(events.recv_timeout(Duration::from_millis(500)).is_err());
    drop(bus);
}

fn ask(backend: &FreedesktopBackend) -> Result<Capabilities, NotificationError> {
    let (tx, rx) = mpsc::channel();
    backend.capabilities(crate::notification::Reply::new(move |caps| {
        let _ = tx.send(caps);
    }));
    rx.recv_timeout(WAIT).expect("the query was answered")
}

#[test]
fn get_capabilities_says_whether_the_server_draws_actions() {
    let Some(bus) = private_bus("caps") else {
        return;
    };
    let _server = fake_server(bus.address.clone());
    let (with_actions, _events) = backend(&bus.address);
    assert_eq!(ask(&with_actions), Ok(Capabilities::with_actions(None)));
    drop(bus);

    let Some(bus) = private_bus("caps-none") else {
        return;
    };
    let _server = fake_server_with_caps(bus.address.clone(), &["body", "body-markup"]);
    let (without, _events) = backend(&bus.address);
    assert_eq!(ask(&without), Ok(Capabilities::NO_ACTIONS));
}

#[test]
fn get_capabilities_without_a_server_is_no_service() {
    let Some(bus) = private_bus("caps-noserver") else {
        return;
    };
    let (backend, _events) = backend(&bus.address);
    match ask(&backend) {
        Err(NotificationError::NoService(m)) => {
            assert!(m.contains("org.freedesktop.Notifications"), "{m}")
        }
        other => panic!("expected NoService, got {other:?}"),
    }
}
