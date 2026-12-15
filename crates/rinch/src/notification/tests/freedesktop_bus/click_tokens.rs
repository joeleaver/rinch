//! The activation token of a click (#3115), from a fake server's
//! `ActivationToken` signal and a fake portal's platform data.

use super::portal_fake::{PortalDo, fake_portal};
use super::*;

fn activated(token: &str, event: Event) -> Event {
    Event::Activated {
        token: token.into(),
        event: Box::new(event),
    }
}

/// The server sends `ActivationToken(id, token)` just before the
/// `ActionInvoked` it belongs to: the click is reported with it, a body click
/// and a button alike. A token for another notification (another app's) is
/// not given to ours, and a click that came with none is a plain click.
#[test]
fn a_servers_activation_token_comes_with_the_click_it_precedes_3115() {
    let bus = PrivateBus::start("tokens");
    let (seen, server) = fake_server(bus.address().to_string());
    let (backend, events) = backend(bus.address());

    let mut req = request("Bob started a call", "standup", None);
    req.id = 21;
    req.actions = vec!["Join".into()];
    backend.show(req).unwrap();
    let (_, _, _, _, _, first) = notified(&seen);
    server
        .send(Do::Signal(
            "ActivationToken",
            first,
            Some("kwin-77".into()),
            0,
        ))
        .ok();
    server
        .send(Do::Signal(
            "ActionInvoked",
            first,
            Some("default".into()),
            0,
        ))
        .ok();
    assert_eq!(
        events.recv_timeout(WAIT).unwrap(),
        (21, activated("kwin-77", Event::Clicked))
    );

    let mut req = request("second", "", None);
    req.id = 22;
    req.actions = vec!["Join".into()];
    backend.show(req).unwrap();
    let (_, _, _, _, _, second) = notified(&seen);
    // Another app's notification's token, sent last: not this click's.
    server
        .send(Do::Signal(
            "ActivationToken",
            second,
            Some("kwin-78".into()),
            0,
        ))
        .ok();
    server
        .send(Do::Signal("ActivationToken", 999, Some("theirs".into()), 0))
        .ok();
    server
        .send(Do::Signal(
            "ActionInvoked",
            second,
            Some("rinch-action-0".into()),
            0,
        ))
        .ok();
    assert_eq!(
        events.recv_timeout(WAIT).unwrap(),
        (22, activated("kwin-78", Event::Action(0)))
    );

    // A desktop that sends no token (an X11 session, an older server).
    let mut req = request("third", "", None);
    req.id = 23;
    backend.show(req).unwrap();
    let (_, _, _, _, _, third) = notified(&seen);
    server
        .send(Do::Signal(
            "ActionInvoked",
            third,
            Some("default".into()),
            0,
        ))
        .ok();
    assert_eq!(events.recv_timeout(WAIT).unwrap(), (23, Event::Clicked));

    // A token whose notification closed is dropped with it, so a server that
    // reuses the id does not hand it to a later click.
    let mut req = request("fourth", "", None);
    req.id = 24;
    backend.show(req).unwrap();
    let (_, _, _, _, _, fourth) = notified(&seen);
    server
        .send(Do::Signal(
            "ActivationToken",
            fourth,
            Some("stale".into()),
            0,
        ))
        .ok();
    server
        .send(Do::Signal("NotificationClosed", fourth, None, 2))
        .ok();
    assert_eq!(
        events.recv_timeout(WAIT).unwrap(),
        (24, Event::Dismissed(DismissReason::Dismissed))
    );
    drop(bus);
}

/// The portal (version 2) puts the click's token in `ActionInvoked`'s
/// platform data: after the action's target when there is one, first when
/// there is none. A version-1 press has none.
#[test]
fn the_portals_activation_token_comes_with_the_click_3115() {
    let bus = PrivateBus::start("portal-tokens");
    let (seen, portal) = fake_portal(bus.address().to_string(), Some(2));
    let (backend, events) = backend_on(bus.address(), Route::Portal);

    let mut ids = Vec::new();
    for id in [31, 32, 33] {
        let mut req = request("call", "", None);
        req.id = id;
        req.actions = vec!["Join".into()];
        backend.show(req).unwrap();
        match seen.recv_timeout(WAIT).expect("the portal got a call") {
            super::portal_fake::PortalSeen::Add { id, .. } => ids.push(id),
            other => panic!("expected AddNotification, got {other:?}"),
        }
    }
    portal
        .send(PortalDo::ActionWithToken {
            id: ids[0].clone(),
            action: "default",
            target: None,
            token: "kwin-90".into(),
        })
        .ok();
    assert_eq!(
        events.recv_timeout(WAIT).unwrap(),
        (31, activated("kwin-90", Event::Clicked))
    );
    portal
        .send(PortalDo::ActionWithToken {
            id: ids[1].clone(),
            action: "rinch-action-0",
            target: Some("a-target"),
            token: "kwin-91".into(),
        })
        .ok();
    assert_eq!(
        events.recv_timeout(WAIT).unwrap(),
        (32, activated("kwin-91", Event::Action(0)))
    );
    portal
        .send(PortalDo::Action(ids[2].clone(), "default"))
        .ok();
    assert_eq!(events.recv_timeout(WAIT).unwrap(), (33, Event::Clicked));
    drop(bus);
}
