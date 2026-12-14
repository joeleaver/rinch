//! The portal reader: its value parsing on every host, and the reader against
//! a fake `org.freedesktop.portal.Settings` on a private `dbus-daemon` (#3277).
//! None of it touches the desktop's own bus or the process's scheme: the
//! reader is given the private bus's address and a channel for its readings.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use futures_lite::StreamExt;
use zbus::message::Type;
use zbus::zvariant::{OwnedValue, Value};

use super::{ColorScheme, scheme_of_setting, scheme_of_value, spawn};

#[test]
fn the_setting_reads_as_the_portal_documents_it() {
    assert_eq!(scheme_of_setting(0), None, "0: no preference");
    assert_eq!(scheme_of_setting(1), Some(ColorScheme::Dark));
    assert_eq!(scheme_of_setting(2), Some(ColorScheme::Light));
    assert_eq!(scheme_of_setting(3), None, "an unknown value states none");
}

#[test]
fn a_value_is_read_through_its_variant_wrapping() {
    assert_eq!(scheme_of_value(&Value::U32(1)), Some(ColorScheme::Dark));
    // `Read` (version 1) answers the value inside one more variant.
    let wrapped = Value::Value(Box::new(Value::U32(1)));
    assert_eq!(scheme_of_value(&wrapped), Some(ColorScheme::Dark));
    assert_eq!(scheme_of_value(&Value::from("prefer-dark")), None);
}

/// A `dbus-daemon` of its own, killed on drop.
struct Bus {
    child: Child,
    address: String,
    dir: std::path::PathBuf,
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `None` when the host has no `dbus-daemon` (said loudly on stderr).
fn private_bus(tag: &str) -> Option<Bus> {
    let dir = std::env::temp_dir().join(format!("rinch-3277-bus-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let config = dir.join("bus.conf");
    std::fs::write(
        &config,
        format!(
            "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
             \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\
             <busconfig><type>session</type>\
             <listen>unix:path={}/bus</listen>\
             <auth>EXTERNAL</auth>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
            dir.display()
        ),
    )
    .ok()?;
    let mut child = match Command::new("dbus-daemon")
        .arg(format!("--config-file={}", config.display()))
        .args(["--nofork", "--print-address"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("SKIPPED: no dbus-daemon on this host ({e})");
            return None;
        }
    };
    let mut line = String::new();
    BufReader::new(child.stdout.take()?)
        .read_line(&mut line)
        .ok()?;
    Some(Bus {
        child,
        address: line.trim().to_string(),
        dir,
    })
}

/// A setting change the fake portal is told to announce.
type Announce = (&'static str, &'static str, u32);

/// A fake portal on `address` whose `color-scheme` is `setting`. With
/// `version` 2 it answers `ReadOne`; with 1 it refuses `ReadOne` as an unknown
/// method and answers `Read` with the value wrapped in one more variant, as a
/// version 1 portal does. Each `Announce` sent on the returned channel is
/// emitted as a `SettingChanged`.
fn fake_portal(
    address: String,
    version: u32,
    setting: u32,
) -> tokio::sync::mpsc::UnboundedSender<Announce> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Announce>();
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
            conn.request_name(super::DESTINATION).await.unwrap();
            ready_tx.send(()).unwrap();
            let mut stream = zbus::MessageStream::from(&conn);
            loop {
                tokio::select! {
                    Some((namespace, key, value)) = rx.recv() => {
                        conn.emit_signal(
                            None::<()>,
                            super::PATH,
                            super::INTERFACE,
                            "SettingChanged",
                            &(namespace, key, Value::U32(value)),
                        )
                        .await
                        .unwrap();
                    }
                    Some(Ok(msg)) = stream.next() => {
                        let header = msg.header();
                        if header.message_type() != Type::MethodCall {
                            continue;
                        }
                        let member = header.member().map(|m| m.to_string());
                        let (namespace, key): (String, String) = match msg.body().deserialize() {
                            Ok(args) => args,
                            Err(_) => continue,
                        };
                        assert_eq!((namespace.as_str(), key.as_str()), (super::NAMESPACE, super::KEY));
                        match (member.as_deref(), version) {
                            (Some("ReadOne"), 2) => {
                                conn.reply(&header, &Value::U32(setting)).await.unwrap();
                            }
                            (Some("Read"), 1) => {
                                let inner = Value::Value(Box::new(Value::U32(setting)));
                                conn.reply(&header, &inner).await.unwrap();
                            }
                            _ => {
                                conn.reply_error(
                                    &header,
                                    "org.freedesktop.DBus.Error.UnknownMethod",
                                    &"no such method",
                                )
                                .await
                                .unwrap();
                            }
                        }
                    }
                }
            }
        });
    });
    ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    tx
}

const WAIT: Duration = Duration::from_secs(10);

/// Start the reader on `bus`, its readings on the returned channel, after its
/// first reading is announced.
fn reader(bus: &Bus) -> mpsc::Receiver<Option<ColorScheme>> {
    let (tx, rx) = mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let ready = spawn(
        Some(bus.address.clone()),
        Box::new(move |v| {
            let _ = tx.lock().unwrap().send(v);
        }),
    )
    .expect("the reader thread starts");
    ready
        .recv_timeout(WAIT)
        .expect("the first reading is announced");
    rx
}

#[test]
fn the_reader_reads_readone_and_follows_setting_changed() {
    let Some(bus) = private_bus("v2") else {
        return;
    };
    let portal = fake_portal(bus.address.clone(), 2, 1);
    let readings = reader(&bus);
    assert_eq!(
        readings.recv_timeout(WAIT).unwrap(),
        Some(ColorScheme::Dark),
        "ReadOne: 1 prefers dark"
    );

    // Another setting changing is not the colour scheme.
    portal
        .send(("org.freedesktop.appearance", "accent-color", 2))
        .unwrap();
    portal
        .send(("org.gnome.desktop.interface", "color-scheme", 2))
        .unwrap();
    portal.send((super::NAMESPACE, super::KEY, 2)).unwrap();
    assert_eq!(
        readings.recv_timeout(WAIT).unwrap(),
        Some(ColorScheme::Light),
        "only `org.freedesktop.appearance` `color-scheme` is read, and live"
    );
    portal.send((super::NAMESPACE, super::KEY, 0)).unwrap();
    assert_eq!(
        readings.recv_timeout(WAIT).unwrap(),
        None,
        "0: no preference"
    );
    assert!(
        readings.recv_timeout(Duration::from_millis(200)).is_err(),
        "one reading a change"
    );
}

#[test]
fn a_version_1_portal_is_read_through_read() {
    let Some(bus) = private_bus("v1") else {
        return;
    };
    let _portal = fake_portal(bus.address.clone(), 1, 2);
    let readings = reader(&bus);
    assert_eq!(
        readings.recv_timeout(WAIT).unwrap(),
        Some(ColorScheme::Light),
        "Read's doubly wrapped 2 prefers light"
    );
}

#[test]
fn no_portal_reads_no_preference_and_does_not_hold_the_start() {
    let Some(bus) = private_bus("none") else {
        return;
    };
    let readings = reader(&bus);
    assert_eq!(readings.recv_timeout(WAIT).unwrap(), None);
}

/// The value type the reader deserializes a `SettingChanged` into.
#[test]
fn an_owned_value_reads_like_a_value() {
    let owned = OwnedValue::from(1u32);
    assert_eq!(scheme_of_value(&owned), Some(ColorScheme::Dark));
}
