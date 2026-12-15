//! The portal backend and a refused icon (#3505): a notification the portal
//! refuses with its icon is sent once more without it, and an image the
//! portal's validator will drop is named in a warning.

use super::portal_fake::{PortalDo, PortalSeen, Refuse, fake_portal_refusing};
use super::*;
use crate::notification::backend::portal::{INVALID_ARGS, validator_objection};

const QUIET: Duration = Duration::from_millis(500);

/// A PNG signature and an `IHDR` header for a `w`x`h` image; the validator
/// check reads no further.
fn png_header(w: u32, h: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&w.to_be_bytes());
    png.extend_from_slice(&h.to_be_bytes());
    png.extend_from_slice(b"\x08\x06\0\0\0");
    png
}

/// A serialized icon as the fake reads it: its kind and its bytes.
type Icon = Option<(String, Vec<u8>)>;

/// The id, icon and every key of an `AddNotification` the fake was sent.
fn add_of(seen: &mpsc::Receiver<PortalSeen>) -> (String, Icon, Vec<String>) {
    match seen.recv_timeout(WAIT).expect("the portal got a call") {
        PortalSeen::Add { id, icon, keys, .. } => (id, icon, keys),
        other => panic!("expected AddNotification, got {other:?}"),
    }
}

/// An icon file holding `png`, in a directory removed when the guard drops.
struct IconFile(std::path::PathBuf);

impl IconFile {
    fn new(tag: &str, png: &[u8]) -> Self {
        let dir = std::env::temp_dir().join(format!("rinch-portal-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("icon.png"), png).unwrap();
        IconFile(dir)
    }

    fn path(&self) -> String {
        self.0.join("icon.png").to_str().unwrap().to_string()
    }
}

impl Drop for IconFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_refused_icon_is_retried_without_it_and_the_notification_lives() {
    let bus = PrivateBus::start("portal-icon-refused");
    let (seen, portal) = fake_portal_refusing(bus.address().to_string(), Some(2), Refuse::Icons);
    let (backend, events) = backend_on(bus.address(), Route::Portal);
    let png = png_header(64, 64);
    let file = IconFile::new("refused", &png);

    let mut req = request("Bob started a call", "standup", Some(&file.path()));
    req.id = 41;
    req.actions = vec!["Join".into()];
    backend.show(req).unwrap();
    let (first_id, first_icon, first_keys) = add_of(&seen);
    assert_eq!(first_icon, Some(("bytes".into(), png)));
    assert!(first_keys.contains(&"icon".to_string()));
    // The second call: the same id and everything else, without the icon.
    let (second_id, second_icon, second_keys) = add_of(&seen);
    assert_eq!(second_id, first_id);
    assert_eq!(second_icon, None);
    assert_eq!(
        second_keys,
        ["body", "buttons", "default-action", "title"].map(String::from)
    );
    // Shown, so no failure is reported, and only one retry is sent.
    assert!(events.recv_timeout(QUIET).is_err(), "no failure reported");
    assert!(seen.recv_timeout(QUIET).is_err(), "one retry only");

    // It is live: its button reaches the app.
    portal
        .send(PortalDo::Action(second_id, "rinch-action-0"))
        .ok();
    assert_eq!(events.recv_timeout(WAIT).unwrap(), (41, Event::Action(0)));
}

#[test]
fn a_refusal_without_an_icon_or_on_the_retry_is_reported() {
    let bus = PrivateBus::start("portal-icon-all");
    let (seen, portal) = fake_portal_refusing(bus.address().to_string(), Some(1), Refuse::All);
    let (backend, events) = backend_on(bus.address(), Route::Portal);

    // No icon: nothing to drop, so no retry.
    let mut req = request("plain", "", None);
    req.id = 51;
    backend.show(req).unwrap();
    let (id, ..) = add_of(&seen);
    match events.recv_timeout(WAIT).unwrap() {
        (51, Event::Failed(NotificationError::Platform(m))) => {
            assert!(m.contains("InvalidArgs"), "{m}")
        }
        other => panic!("expected Platform, got {other:?}"),
    }
    assert!(
        seen.recv_timeout(QUIET).is_err(),
        "no retry without an icon"
    );
    // Failed, so not live: a stray press for it reaches nobody.
    portal.send(PortalDo::Action(id, "default")).ok();
    assert!(events.recv_timeout(QUIET).is_err());

    // An icon, refused with it and without it: one retry, then the
    // retry's refusal is reported.
    let file = IconFile::new("all", &png_header(32, 32));
    let mut req = request("pictured", "", Some(&file.path()));
    req.id = 52;
    backend.show(req).unwrap();
    assert!(add_of(&seen).1.is_some());
    assert!(add_of(&seen).1.is_none());
    match events.recv_timeout(WAIT).unwrap() {
        (52, Event::Failed(NotificationError::Platform(m))) => {
            assert!(m.contains("InvalidArgs"), "{m}")
        }
        other => panic!("expected Platform, got {other:?}"),
    }
    assert!(seen.recv_timeout(QUIET).is_err(), "one retry only");
}

#[test]
fn the_retry_names_both_invalid_argument_errors() {
    assert_eq!(
        INVALID_ARGS,
        [
            "org.freedesktop.portal.Error.InvalidArgument",
            "org.freedesktop.DBus.Error.InvalidArgs",
        ]
    );
}

#[test]
fn the_validator_objection_follows_the_portal_limits() {
    // Square and at most 512: kept.
    for edge in [1, 64, 511, 512] {
        assert_eq!(validator_objection(&png_header(edge, edge)), None, "{edge}");
    }
    let why = |png: &[u8]| validator_objection(png).expect("an objection");
    assert!(why(&png_header(513, 513)).contains("513x513, over the portal's 512x512"));
    assert!(why(&png_header(64, 32)).contains("64x32"));
    assert!(why(&png_header(32, 64)).contains("square"));
    assert!(why(&png_header(0, 0)).contains("0x0, an empty image"));
    assert!(why(&png_header(0, 8)).contains("empty"));
    // Not a PNG: empty, short, a JPEG, a PNG whose first chunk is not IHDR.
    assert!(why(b"").contains("not a PNG"));
    assert!(why(&png_header(8, 8)[..20]).contains("not a PNG"));
    assert!(
        why(b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\0\0\0\0")
            .contains("not a PNG")
    );
    let mut wrong_chunk = png_header(8, 8);
    wrong_chunk[12..16].copy_from_slice(b"gAMA");
    assert!(why(&wrong_chunk).contains("not a PNG"));
    // Over 4 MiB, however square: the byte limit, checked first.
    let mut big = png_header(16, 16);
    big.resize(4 * 1024 * 1024, 0);
    assert_eq!(validator_objection(&big), None, "exactly 4 MiB is allowed");
    big.push(0);
    assert!(why(&big).contains("4194305 bytes, over the portal's 4194304"));
}
