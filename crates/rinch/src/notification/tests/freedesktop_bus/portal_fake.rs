//! A fake xdg-desktop-portal `Notification` interface on a private bus
//! (#3373).

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use futures_lite::StreamExt;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{MessageStream, message::Type};

/// What the fake portal was sent.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum PortalSeen {
    Add {
        id: String,
        title: Option<String>,
        body: Option<String>,
        default_action: Option<String>,
        /// Each button's `(label, action)`.
        buttons: Vec<(String, String)>,
        /// The icon's serialized `GIcon`: its kind and its bytes.
        icon: Option<(String, Vec<u8>)>,
        /// Every key the dictionary had, sorted.
        keys: Vec<String>,
    },
    Remove(String),
}

/// What the test tells the fake portal to do.
pub(super) enum PortalDo {
    /// `ActionInvoked(id, action, [])`.
    Action(String, &'static str),
    /// `ActionInvoked(id, action, [target?, {activation-token: token}])`, as
    /// version 2 of the interface sends a click's token (#3115).
    ActionWithToken {
        id: String,
        action: &'static str,
        target: Option<&'static str>,
        token: String,
    },
}

/// Which `AddNotification` calls the fake portal refuses, after recording
/// them (#3505).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Refuse {
    Nothing,
    /// One that carries an `icon`, with the portal's `InvalidArgument`.
    Icons,
    /// Every one, with D-Bus's `InvalidArgs`.
    All,
}

const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.Notification";

fn string(v: Option<&OwnedValue>) -> Option<String> {
    v.and_then(|v| String::try_from(v.try_clone().ok()?).ok())
}

fn buttons(v: Option<&OwnedValue>) -> Vec<(String, String)> {
    let Some(v) = v else { return Vec::new() };
    let list: Vec<HashMap<String, OwnedValue>> =
        Vec::try_from(v.try_clone().unwrap()).expect("buttons is aa{sv}");
    list.iter()
        .map(|b| {
            (
                string(b.get("label")).expect("a button has a label"),
                string(b.get("action")).expect("a button has an action"),
            )
        })
        .collect()
}

fn icon(v: Option<&OwnedValue>) -> Option<(String, Vec<u8>)> {
    let v = v?;
    let Value::Structure(s) = &**v else {
        panic!("icon is a (sv), got {v:?}")
    };
    let [Value::Str(kind), Value::Value(inner)] = s.fields() else {
        panic!("icon is a (sv), got {s:?}")
    };
    let bytes = Vec::<u8>::try_from(inner.try_clone().unwrap()).expect("bytes icon is ay");
    Some((kind.to_string(), bytes))
}

/// A fake portal on `address` answering `version` with `version` (`None`:
/// a portal without the `Notification` interface, whose property read
/// fails), recording `AddNotification` and `RemoveNotification`, and
/// emitting `ActionInvoked` when told to.
pub(super) fn fake_portal(
    address: String,
    version: Option<u32>,
) -> (
    mpsc::Receiver<PortalSeen>,
    tokio::sync::mpsc::UnboundedSender<PortalDo>,
) {
    fake_portal_refusing(address, version, Refuse::Nothing)
}

/// [`fake_portal`], refusing the `AddNotification` calls `refuse` names.
pub(super) fn fake_portal_refusing(
    address: String,
    version: Option<u32>,
    refuse: Refuse,
) -> (
    mpsc::Receiver<PortalSeen>,
    tokio::sync::mpsc::UnboundedSender<PortalDo>,
) {
    let (seen_tx, seen_rx) = mpsc::channel();
    let (do_tx, mut do_rx) = tokio::sync::mpsc::unbounded_channel::<PortalDo>();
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
            // The stream before the name and before "ready": a call that
            // arrives while no stream exists is dropped (#3477, #3486).
            let mut stream = MessageStream::from(&conn);
            conn.request_name("org.freedesktop.portal.Desktop")
                .await
                .unwrap();
            ready_tx.send(()).unwrap();
            loop {
                tokio::select! {
                    Some(cmd) = do_rx.recv() => match cmd {
                        PortalDo::Action(id, action) => {
                            let params: Vec<OwnedValue> = Vec::new();
                            conn.emit_signal(None::<()>, PATH, IFACE, "ActionInvoked", &(id, action, params))
                                .await
                                .unwrap();
                        }
                        PortalDo::ActionWithToken { id, action, target, token } => {
                            let mut params: Vec<Value<'_>> = Vec::new();
                            if let Some(target) = target {
                                params.push(Value::from(target));
                            }
                            let mut platform: HashMap<&str, Value<'_>> = HashMap::new();
                            platform.insert("activation-token", Value::from(token.as_str()));
                            params.push(Value::from(platform));
                            conn.emit_signal(None::<()>, PATH, IFACE, "ActionInvoked", &(id, action, params))
                                .await
                                .unwrap();
                        }
                    },
                    Some(Ok(msg)) = stream.next() => {
                        let header = msg.header();
                        if header.message_type() != Type::MethodCall {
                            continue;
                        }
                        let iface = header.interface().map(|i| i.to_string()).unwrap_or_default();
                        match (iface.as_str(), header.member().map(|m| m.as_str())) {
                            ("org.freedesktop.DBus.Properties", Some("Get")) => {
                                let (on, name): (String, String) = msg.body().deserialize().unwrap();
                                match version {
                                    Some(v) if on == IFACE && name == "version" => {
                                        conn.reply(&header, &(Value::from(v),)).await.unwrap();
                                    }
                                    _ => {
                                        conn.reply_error(
                                            &header,
                                            "org.freedesktop.DBus.Error.InvalidArgs",
                                            &(format!("No such interface \"{on}\""),),
                                        )
                                        .await
                                        .unwrap();
                                    }
                                }
                            }
                            (IFACE, Some("AddNotification")) if version.is_some() => {
                                let (id, n): (String, HashMap<String, OwnedValue>) =
                                    msg.body().deserialize().unwrap();
                                let mut keys: Vec<String> = n.keys().cloned().collect();
                                keys.sort();
                                let refused = match refuse {
                                    Refuse::Nothing => None,
                                    Refuse::Icons if n.contains_key("icon") => Some((
                                        "org.freedesktop.portal.Error.InvalidArgument",
                                        "invalid icon: refused by the fake",
                                    )),
                                    Refuse::Icons => None,
                                    Refuse::All => Some((
                                        "org.freedesktop.DBus.Error.InvalidArgs",
                                        "refused by the fake",
                                    )),
                                };
                                seen_tx
                                    .send(PortalSeen::Add {
                                        id,
                                        title: string(n.get("title")),
                                        body: string(n.get("body")),
                                        default_action: string(n.get("default-action")),
                                        buttons: buttons(n.get("buttons")),
                                        icon: icon(n.get("icon")),
                                        keys,
                                    })
                                    .unwrap();
                                match refused {
                                    Some((name, why)) => {
                                        conn.reply_error(&header, name, &(why,)).await.unwrap();
                                    }
                                    None => {
                                        conn.reply(&header, &()).await.unwrap();
                                    }
                                }
                            }
                            (IFACE, Some("RemoveNotification")) if version.is_some() => {
                                let (id,): (String,) = msg.body().deserialize().unwrap();
                                seen_tx.send(PortalSeen::Remove(id)).unwrap();
                                conn.reply(&header, &()).await.unwrap();
                            }
                            _ => {
                                conn.reply_error(
                                    &header,
                                    "org.freedesktop.DBus.Error.UnknownMethod",
                                    &("not here",),
                                )
                                .await
                                .unwrap();
                            }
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
