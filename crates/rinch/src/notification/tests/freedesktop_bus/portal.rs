//! The xdg-desktop-portal backend (#3373) against a fake portal on a private
//! bus, and the choice between it and the notification server.

use super::actions::ask;
use super::portal_fake::{PortalDo, PortalSeen, fake_portal};
use super::*;
use crate::notification::Capabilities;
use crate::notification::backend::linux::{OVERRIDE_VAR, route_for};
use crate::notification::backend::portal::PortalIds;

fn added(seen: &mpsc::Receiver<PortalSeen>) -> PortalSeen {
    seen.recv_timeout(WAIT).expect("the portal got a call")
}

/// The portal id the fake was sent, from an `Add`.
fn id_of(add: &PortalSeen) -> String {
    match add {
        PortalSeen::Add { id, .. } => id.clone(),
        other => panic!("expected AddNotification, got {other:?}"),
    }
}

const QUIET: Duration = Duration::from_millis(500);

#[test]
fn a_notification_reaches_the_portal_with_its_buttons_and_icon() {
    let bus = PrivateBus::start("portal-add");
    let (seen, portal) = fake_portal(bus.address().to_string(), Some(1));
    let (backend, events) = backend_on(bus.address(), Route::Portal);

    let dir = std::env::temp_dir().join(format!("rinch-portal-icon-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let icon = dir.join("icon.png");
    let png = b"\x89PNG\r\n\x1a\nnot really".to_vec();
    std::fs::write(&icon, &png).unwrap();

    let mut req = request("Bob started a call", "standup", icon.to_str());
    req.id = 12;
    req.actions = vec!["Not now".into(), "Join".into()];
    backend.show(req).unwrap();
    let add = added(&seen);
    let id = id_of(&add);
    assert!(id.starts_with("rinch-") && id.ends_with("-12"), "{id}");
    assert_eq!(
        add,
        PortalSeen::Add {
            id: id.clone(),
            title: Some("Bob started a call".into()),
            body: Some("standup".into()),
            default_action: Some("default".into()),
            buttons: vec![
                ("Not now".into(), "rinch-action-0".into()),
                ("Join".into(), "rinch-action-1".into()),
            ],
            // The bytes, not the path: the host cannot read the sandbox's
            // files.
            icon: Some(("bytes".into(), png)),
            keys: ["body", "buttons", "default-action", "icon", "title"]
                .map(String::from)
                .to_vec(),
        }
    );

    // Not presses of ours: the app's own id for the action, a key rinch never
    // sent, another process's notification with the same number, and a
    // number of ours that was never shown.
    let other = id.replace("rinch-", "rinch-0");
    for (to, key) in [
        (id.clone(), "join"),
        (id.clone(), "rinch-action-01"),
        (other, "rinch-action-1"),
        (id.replace("-12", "-13"), "default"),
    ] {
        portal.send(PortalDo::Action(to, key)).ok();
    }
    assert!(events.recv_timeout(QUIET).is_err());

    portal
        .send(PortalDo::Action(id.clone(), "rinch-action-1"))
        .ok();
    assert_eq!(events.recv_timeout(WAIT).unwrap(), (12, Event::Action(1)));
    // A press ends it: a second press, and a close, reach nobody.
    portal.send(PortalDo::Action(id.clone(), "default")).ok();
    backend.close(12);
    assert!(events.recv_timeout(QUIET).is_err());
    assert!(
        seen.recv_timeout(QUIET).is_err(),
        "nothing to remove once pressed"
    );

    // The body click.
    let mut req = request("second", "", None);
    req.id = 14;
    backend.show(req).unwrap();
    let id = id_of(&added(&seen));
    portal.send(PortalDo::Action(id, "default")).ok();
    assert_eq!(events.recv_timeout(WAIT).unwrap(), (14, Event::Clicked));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_bare_notification_sends_only_its_title() {
    let bus = PrivateBus::start("portal-bare");
    let (seen, _portal) = fake_portal(bus.address().to_string(), Some(2));
    let (backend, _events) = backend_on(bus.address(), Route::Portal);
    let mut req = request("t", "", None);
    req.wants_click = false;
    backend.show(req).unwrap();
    match added(&seen) {
        PortalSeen::Add { keys, .. } => assert_eq!(keys, ["title"]),
        other => panic!("expected AddNotification, got {other:?}"),
    }
}

#[test]
fn close_removes_it_and_reports_closed_once() {
    let bus = PrivateBus::start("portal-close");
    let (seen, _portal) = fake_portal(bus.address().to_string(), Some(1));
    let (backend, events) = backend_on(bus.address(), Route::Portal);
    let mut req = request("t", "", None);
    req.id = 21;
    backend.show(req).unwrap();
    let id = id_of(&added(&seen));
    backend.close(21);
    assert_eq!(seen.recv_timeout(WAIT).unwrap(), PortalSeen::Remove(id));
    assert_eq!(
        events.recv_timeout(WAIT).unwrap(),
        (21, Event::Dismissed(DismissReason::Closed))
    );
    // Again, and an id never shown: nothing is sent or reported.
    backend.close(21);
    backend.close(99);
    assert!(seen.recv_timeout(QUIET).is_err());
    assert!(events.recv_timeout(QUIET).is_err());
}

#[test]
fn the_portal_answers_capabilities_with_actions() {
    let bus = PrivateBus::start("portal-caps");
    let _portal = fake_portal(bus.address().to_string(), Some(1));
    let (backend, _events) = backend_on(bus.address(), Route::Portal);
    assert_eq!(ask(&backend), Ok(Capabilities::with_actions(None)));
}

#[test]
fn no_portal_is_no_service() {
    // Nothing on the bus, and a portal without the Notification interface.
    for version in [None, Some(None)] {
        let bus = PrivateBus::start("portal-none");
        let _portal = version.map(|v| fake_portal(bus.address().to_string(), v));
        let (backend, events) = backend_on(bus.address(), Route::Portal);
        let mut req = request("t", "", None);
        req.id = 31;
        backend.show(req).unwrap();
        match events.recv_timeout(WAIT).unwrap() {
            (31, Event::Failed(NotificationError::NoService(m))) => {
                assert!(m.contains("org.freedesktop.portal.Notification"), "{m}")
            }
            other => panic!("expected NoService, got {other:?}"),
        }
        match ask(&backend) {
            Err(NotificationError::NoService(m)) => {
                assert!(m.contains("org.freedesktop.portal.Notification"), "{m}")
            }
            other => panic!("expected NoService, got {other:?}"),
        }
    }
}

/// Which service a notification went to, with `route`, the server and
/// (with `portal`, its version) the portal on the bus.
fn went_to(route: Route, portal: Option<Option<u32>>) -> &'static str {
    let bus = PrivateBus::start("portal-route");
    let (server_seen, _server) = fake_server(bus.address().to_string());
    let portal = portal.map(|v| fake_portal(bus.address().to_string(), v));
    let (backend, _events) = backend_on(bus.address(), route);
    backend.show(request("t", "", None)).unwrap();
    if let Some((portal_seen, _)) = &portal
        && portal_seen.recv_timeout(Duration::from_secs(3)).is_ok()
    {
        assert!(server_seen.recv_timeout(QUIET).is_err(), "sent to both");
        return "portal";
    }
    match server_seen.recv_timeout(WAIT) {
        Ok(Seen::Notify { .. }) => "server",
        other => panic!("sent nowhere: {other:?}"),
    }
}

#[test]
fn a_sandboxed_app_uses_the_portal_when_it_answers() {
    let sandboxed = Route::Auto { sandboxed: true };
    assert_eq!(went_to(sandboxed, Some(Some(1))), "portal");
    assert_eq!(went_to(sandboxed, Some(Some(2))), "portal");
    // No portal, a portal without the interface, a version 0: the server (a
    // Flatpak may be granted its name).
    assert_eq!(went_to(sandboxed, None), "server");
    assert_eq!(went_to(sandboxed, Some(None)), "server");
    assert_eq!(went_to(sandboxed, Some(Some(0))), "server");
}

#[test]
fn an_unsandboxed_app_uses_the_server_even_beside_a_portal() {
    assert_eq!(
        went_to(Route::Auto { sandboxed: false }, Some(Some(1))),
        "server"
    );
    assert_eq!(went_to(Route::Freedesktop, Some(Some(1))), "server");
}

#[test]
fn the_route_follows_the_sandbox_and_the_override() {
    assert_eq!(route_for(None, false), Route::Auto { sandboxed: false });
    assert_eq!(route_for(None, true), Route::Auto { sandboxed: true });
    assert_eq!(route_for(Some("portal"), false), Route::Portal);
    assert_eq!(route_for(Some(" Portal "), false), Route::Portal);
    assert_eq!(route_for(Some("freedesktop"), true), Route::Freedesktop);
    // Empty or unknown: as if unset.
    assert_eq!(route_for(Some(""), true), Route::Auto { sandboxed: true });
    assert_eq!(
        route_for(Some("kde"), false),
        Route::Auto { sandboxed: false }
    );
    assert_eq!(OVERRIDE_VAR, "RINCH_NOTIFICATION_BACKEND");
}

#[test]
fn portal_ids_name_only_this_process_notifications() {
    let ids = PortalIds::with_token("abc");
    assert_eq!(ids.id(7), "rinch-abc-7");
    assert_eq!(ids.local("rinch-abc-7"), Some(7));
    assert_eq!(ids.local(&ids.id(u64::MAX)), Some(u64::MAX));
    for foreign in [
        "rinch-abd-7",
        "rinch-abc-07",
        "rinch-abc-",
        "rinch-abc-+7",
        "rinch-abc-7x",
        "7",
    ] {
        assert_eq!(ids.local(foreign), None, "{foreign}");
    }
    let a = PortalIds::for_process();
    std::thread::sleep(Duration::from_millis(2));
    let b = PortalIds::for_process();
    assert_ne!(a.id(1), b.id(1), "a later run's ids differ");
}
