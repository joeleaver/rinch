//! Linux: `org.freedesktop.Notifications` over D-Bus (the Desktop
//! Notifications specification, 1.2), spoken over `zbus` on a thread of its
//! own.
//!
//! One connection for the life of the process, made on the first `show` and
//! made again after it fails. `Notify` answers the server's id; the
//! `ActionInvoked` and `NotificationClosed` signals name that id, and are
//! translated back to rinch's.
//!
//! Action buttons (#3307) go out under keys of rinch's own,
//! `rinch-action-<index>` ([`action_key`]), so an app's action id can never be
//! the reserved `default`; `ActionInvoked` with one of them is
//! [`Event::Action`]. A server without the `actions` capability ignores the
//! list (the specification allows it), so the notification shows without
//! buttons; `GetCapabilities` ([`crate::notification::query_capabilities`])
//! tells the app.
//!
//! The worker thread and its runtime are [`super::linux`]'s; this module is
//! the loop that talks to the server once that has chosen it.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use futures_lite::StreamExt;
use tokio::sync::mpsc::UnboundedReceiver;
use zbus::zvariant::Value;
use zbus::{Connection, Proxy};

use super::click_tokens::{ServerTokens, with_token};
use super::linux::Cmd;
use crate::notification::{Capabilities, DismissReason, Event, NotificationError, Request, Sink};

const DEST: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";
/// The action key the specification reserves for a click on the body.
const DEFAULT_ACTION: &str = "default";
/// The prefix of the keys rinch gives action buttons.
const ACTION_PREFIX: &str = "rinch-action-";

/// The key of the action button at `index`.
pub(crate) fn action_key(index: usize) -> String {
    format!("{ACTION_PREFIX}{index}")
}

/// What an `ActionInvoked` key means for one of rinch's notifications:
/// `None` for a key rinch never sent.
pub(crate) fn action_event(key: &str) -> Option<Event> {
    if key == DEFAULT_ACTION {
        return Some(Event::Clicked);
    }
    let index = key.strip_prefix(ACTION_PREFIX)?;
    // Only the form `action_key` writes: no sign, no leading zero.
    if index.is_empty() || (index.len() > 1 && index.starts_with('0')) {
        return None;
    }
    if !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    index.parse().ok().map(Event::Action)
}

/// The action list `Notify` is sent: the default action when anyone listens
/// for a click, then each button under its [`action_key`].
pub(crate) fn notify_actions(req: &Request) -> Vec<String> {
    let mut actions = Vec::with_capacity(2 + 2 * req.actions.len());
    if req.wants_click {
        // The label is what a server that draws buttons shows; the default
        // action is usually a click on the body and its label is not drawn.
        actions.push(DEFAULT_ACTION.to_string());
        actions.push("Open".to_string());
    }
    for (i, label) in req.actions.iter().enumerate() {
        actions.push(action_key(i));
        actions.push(label.clone());
    }
    actions
}

/// Server id ↔ rinch id, shared with the signal tasks.
///
/// A server id means something only to the server that issued it: a
/// notification server that restarts (plasmashell, dunst, mako) numbers from
/// the start again, and its ids then name other notifications. So every
/// mapping records the **unique bus name** of the server that answered its
/// `Notify`, a signal is matched on (sender, id), and when the well-known name
/// changes owner every mapping of another owner is ended
/// ([`Ids::owner_changed`]): those notifications went with their server.
#[derive(Default)]
struct Ids {
    by_server: HashMap<(String, u32), u64>,
    by_local: HashMap<u64, (String, u32)>,
    /// Signals for a server id not (yet) mapped: a server may close a
    /// notification before its `Notify` reply has been read (one that drops
    /// everything while "do not disturb" is on). Signals for other apps'
    /// notifications land here too, so it is bounded.
    early: Vec<((String, u32), Event)>,
    /// The `ActivationToken`s waiting for their click (#3115), kept here so
    /// that an owner change drops those of the server that went
    /// ([`Ids::owner_changed`]), as it does its mappings (#3626).
    tokens: ServerTokens,
}

const EARLY_CAP: usize = 32;

impl Ids {
    /// The rinch id a signal from `sender` about `server` is for, forgetting
    /// the pair (a click or a close ends a notification). An unknown pair
    /// keeps `ev` for [`Ids::insert`].
    fn take(&mut self, sender: &str, server: u32, ev: Event) -> Option<u64> {
        let key = (sender.to_string(), server);
        let Some(local) = self.by_server.remove(&key) else {
            if self.early.len() == EARLY_CAP {
                self.early.remove(0);
            }
            self.early.push((key, ev));
            return None;
        };
        self.by_local.remove(&local);
        Some(local)
    }

    /// Map `(sender, server)` to `local`, or answer the event that arrived
    /// first. A pair still mapped to an older notification means that one is
    /// gone (its id was reused); it is answered in `stale`.
    fn insert(
        &mut self,
        sender: &str,
        server: u32,
        local: u64,
        stale: &mut Vec<u64>,
    ) -> Option<Event> {
        let key = (sender.to_string(), server);
        if let Some(i) = self.early.iter().position(|(k, _)| *k == key) {
            return Some(self.early.remove(i).1);
        }
        if let Some(old) = self.by_server.insert(key.clone(), local) {
            self.by_local.remove(&old);
            stale.push(old);
        }
        self.by_local.insert(local, key);
        None
    }

    /// The well-known name now belongs to `owner` (`None`: nobody). Every
    /// notification mapped under another owner ended with its server:
    /// forget it and answer it.
    fn owner_changed(&mut self, owner: Option<&str>) -> Vec<u64> {
        let gone: Vec<u64> = self
            .by_local
            .iter()
            .filter(|(_, (o, _))| Some(o.as_str()) != owner)
            .map(|(l, _)| *l)
            .collect();
        for l in &gone {
            if let Some(key) = self.by_local.remove(l) {
                self.by_server.remove(&key);
            }
        }
        self.early.retain(|((o, _), _)| Some(o.as_str()) == owner);
        self.tokens.owner_changed(owner);
        gone
    }
}

struct Live {
    proxy: Proxy<'static>,
}

/// A connection to `address`, else the session bus.
pub(super) async fn connect(address: Option<&str>) -> zbus::Result<Connection> {
    match address {
        Some(a) => zbus::connection::Builder::address(a)?.build().await,
        None => Connection::session().await,
    }
}

/// Connect, and start the tasks that turn the server's signals — and its
/// going away — into [`Event`]s.
async fn open(
    address: Option<&str>,
    ids: &Arc<Mutex<Ids>>,
    sink: &Sink,
) -> Result<Live, NotificationError> {
    let conn = connect(address)
        .await
        .map_err(|e| NotificationError::NoService(format!("no D-Bus session bus: {e}")))?;
    let proxy = Proxy::new(&conn, DEST, PATH, IFACE)
        .await
        .map_err(|e| NotificationError::Platform(e.to_string()))?;
    // One stream for all of the interface's signals, so they are read in the
    // order the server sent them: an `ActivationToken` comes just before the
    // `ActionInvoked` it is for (#3115), and two streams on two tasks could
    // hand the click over first.
    let mut signals = proxy
        .receive_all_signals()
        .await
        .map_err(|e| NotificationError::Platform(e.to_string()))?;
    {
        let ids = ids.clone();
        let sink = sink.clone();
        tokio::spawn(async move {
            while let Some(msg) = signals.next().await {
                if let Some((local, ev)) = read_signal(&msg, &ids) {
                    sink(local, ev);
                }
            }
        });
    }
    let mut owners = proxy
        .receive_owner_changed()
        .await
        .map_err(|e| NotificationError::Platform(e.to_string()))?;
    {
        let ids = ids.clone();
        let sink = sink.clone();
        tokio::spawn(async move {
            while let Some(owner) = owners.next().await {
                let gone = ids
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .owner_changed(owner.as_ref().map(|o| o.as_str()));
                for local in gone {
                    sink(local, Event::Dismissed(DismissReason::Unknown));
                }
            }
        });
    }
    Ok(Live { proxy })
}

/// What the server's signal `msg` means for one of rinch's notifications:
/// its rinch id and the [`Event`]. An `ActivationToken` is kept in `ids`'s
/// tokens for the `ActionInvoked` that follows it, which carries it
/// ([`Event::Activated`]); a close drops it.
fn read_signal(msg: &zbus::Message, ids: &Mutex<Ids>) -> Option<(u64, Event)> {
    let sender = sender_of(msg)?;
    let header = msg.header();
    let mut ids = ids.lock().unwrap_or_else(|p| p.into_inner());
    let tokens = &mut ids.tokens;
    let ev = match header.member()?.as_str() {
        "ActivationToken" => {
            let (server, token) = msg.body().deserialize::<(u32, String)>().ok()?;
            if !token.is_empty() {
                tokens.insert(&sender, server, token);
            }
            return None;
        }
        "ActionInvoked" => {
            let (server, key) = msg.body().deserialize::<(u32, String)>().ok()?;
            let token = tokens.take(&sender, server);
            (server, with_token(action_event(&key)?, token))
        }
        "NotificationClosed" => {
            let (server, reason) = msg.body().deserialize::<(u32, u32)>().ok()?;
            tokens.forget(&sender, server);
            (server, Event::Dismissed(dismiss_reason(reason)))
        }
        _ => return None,
    };
    let (server, ev) = ev;
    let local = ids.take(&sender, server, ev.clone())?;
    Some((local, ev))
}

/// The unique name that owns the notification service now.
async fn current_owner(live: &Live) -> Option<String> {
    let dbus = zbus::fdo::DBusProxy::new(live.proxy.connection())
        .await
        .ok()?;
    let name = zbus::names::BusName::try_from(DEST).ok()?;
    dbus.get_name_owner(name).await.ok().map(|o| o.to_string())
}

fn sender_of(msg: &zbus::Message) -> Option<String> {
    msg.header().sender().map(|s| s.to_string())
}

/// The specification's `NotificationClosed` reasons.
pub(crate) fn dismiss_reason(reason: u32) -> DismissReason {
    match reason {
        1 => DismissReason::Expired,
        2 => DismissReason::Dismissed,
        3 => DismissReason::Closed,
        _ => DismissReason::Unknown,
    }
}

fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                uri.push(b as char)
            }
            _ => uri.push_str(&format!("%{b:02X}")),
        }
    }
    uri
}

fn method_error(e: zbus::Error) -> NotificationError {
    call_error(
        e,
        NO_OWNER,
        &format!("no notification server ({DEST}) on the session bus"),
    )
}

/// The errors a call gets when nothing owns the name it was sent to.
pub(super) const NO_OWNER: &[&str] = &[
    "org.freedesktop.DBus.Error.ServiceUnknown",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
];

/// What a failed call to a notification service means: `missing` (a
/// [`NotificationError::NoService`] message) for an error named in `absent`
/// (nothing on the bus answers for that service), `NoService` for a bus that
/// went away, else [`NotificationError::Platform`].
pub(super) fn call_error(e: zbus::Error, absent: &[&str], missing: &str) -> NotificationError {
    match &e {
        zbus::Error::MethodError(name, _, _) if absent.contains(&name.as_str()) => {
            NotificationError::NoService(missing.to_string())
        }
        zbus::Error::InputOutput(_) => {
            NotificationError::NoService(format!("the D-Bus session bus went away: {e}"))
        }
        _ => NotificationError::Platform(e.to_string()),
    }
}

/// `Notify`: the server's id, and the unique name of the server that issued it.
async fn notify(live: &Live, req: &Request) -> zbus::Result<(String, u32)> {
    let actions = notify_actions(req);
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("desktop-entry", Value::from(req.app_id.as_str()));
    let image = req.icon.as_deref().map(file_uri);
    if let Some(image) = &image {
        hints.insert("image-path", Value::from(image.as_str()));
    }
    let reply = live
        .proxy
        .call_method(
            "Notify",
            &(
                req.app_name.as_str(),
                0u32,
                "",
                req.title.as_str(),
                req.body.as_str(),
                &actions,
                hints,
                -1i32,
            ),
        )
        .await?;
    let id: u32 = reply.body().deserialize()?;
    let sender = sender_of(&reply).unwrap_or_default();
    Ok((sender, id))
}

/// The connection, made now if there is none.
async fn ensure_live<'a>(
    live: &'a mut Option<Live>,
    address: Option<&str>,
    ids: &Arc<Mutex<Ids>>,
    sink: &Sink,
) -> Result<&'a Live, NotificationError> {
    if live.is_none() {
        *live = Some(open(address, ids, sink).await?);
    }
    Ok(live.as_ref().expect("set above"))
}

/// `GetCapabilities`, read for what rinch uses.
async fn get_capabilities(live: &Live) -> zbus::Result<Capabilities> {
    let reply = live.proxy.call_method("GetCapabilities", &()).await?;
    let caps: Vec<String> = reply.body().deserialize()?;
    Ok(capabilities_from(&caps))
}

/// What a server's capability list means to rinch.
pub(crate) fn capabilities_from(caps: &[String]) -> Capabilities {
    if caps.iter().any(|c| c == "actions") {
        Capabilities::with_actions(None)
    } else {
        Capabilities::NO_ACTIONS
    }
}

/// Serve the worker's commands with the server, until the backend is gone.
pub(super) async fn run(address: Option<String>, mut rx: UnboundedReceiver<Cmd>, sink: Sink) {
    let ids = Arc::new(Mutex::new(Ids::default()));
    let mut live: Option<Live> = None;
    while let Some(cmd) = rx.recv().await {
        match cmd {
            Cmd::Capabilities(reply) => {
                let l = match ensure_live(&mut live, address.as_deref(), &ids, &sink).await {
                    Ok(l) => l,
                    Err(e) => {
                        reply.send(Err(e));
                        continue;
                    }
                };
                match get_capabilities(l).await {
                    Ok(caps) => reply.send(Ok(caps)),
                    Err(e) => {
                        if matches!(e, zbus::Error::InputOutput(_)) {
                            live = None;
                        }
                        reply.send(Err(method_error(e)));
                    }
                }
            }
            Cmd::Show(req) => {
                let l = match ensure_live(&mut live, address.as_deref(), &ids, &sink).await {
                    Ok(l) => l,
                    Err(e) => {
                        sink(req.id, Event::Failed(e));
                        continue;
                    }
                };
                match notify(l, &req).await {
                    Ok((sender, server)) => {
                        let mut stale = Vec::new();
                        let early = ids
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .insert(&sender, server, req.id, &mut stale);
                        for old in stale {
                            sink(old, Event::Dismissed(DismissReason::Unknown));
                        }
                        if let Some(ev) = early {
                            sink(req.id, ev);
                        }
                    }
                    Err(e) => {
                        // A dead connection is made again on the next show.
                        if matches!(e, zbus::Error::InputOutput(_)) {
                            live = None;
                        }
                        sink(req.id, Event::Failed(method_error(e)));
                    }
                }
            }
            Cmd::Close(local) => {
                let mapped = ids
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .by_local
                    .get(&local)
                    .cloned();
                let (Some((owner, server)), Some(l)) = (mapped, &live) else {
                    continue;
                };
                // Only to the server that issued the id: after a restart the
                // same number names someone else's notification.
                let now = current_owner(l).await;
                if now.as_deref() != Some(owner.as_str()) {
                    let gone = ids
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .owner_changed(now.as_deref());
                    for g in gone {
                        sink(g, Event::Dismissed(DismissReason::Unknown));
                    }
                    continue;
                }
                // The server answers with NotificationClosed(reason 3).
                let _ = l
                    .proxy
                    .call::<_, _, ()>("CloseNotification", &(server,))
                    .await;
            }
        }
    }
}

#[cfg(test)]
mod ids_tests {
    use super::*;

    #[test]
    fn a_reused_id_from_the_same_server_ends_the_old_mapping() {
        let mut ids = Ids::default();
        let mut stale = Vec::new();
        assert_eq!(ids.insert(":1.5", 41, 7, &mut stale), None);
        assert_eq!(ids.insert(":1.5", 41, 8, &mut stale), None);
        assert_eq!(stale, vec![7]);
        assert_eq!(ids.by_local.get(&7), None, "close(7) must not reach 8's id");
        assert_eq!(ids.take(":1.5", 41, Event::Clicked), Some(8));
    }

    #[test]
    fn a_signal_from_another_owner_is_not_ours() {
        let mut ids = Ids::default();
        let mut stale = Vec::new();
        ids.insert(":1.5", 41, 7, &mut stale);
        assert_eq!(ids.take(":1.9", 41, Event::Clicked), None);
        assert_eq!(ids.take(":1.5", 41, Event::Clicked), Some(7));
    }

    #[test]
    fn an_owner_change_ends_every_other_owners_notifications() {
        let mut ids = Ids::default();
        let mut stale = Vec::new();
        ids.insert(":1.5", 41, 7, &mut stale);
        ids.insert(":1.5", 42, 8, &mut stale);
        ids.insert(":1.9", 41, 9, &mut stale);
        let mut gone = ids.owner_changed(Some(":1.9"));
        gone.sort();
        assert_eq!(gone, vec![7, 8]);
        assert_eq!(ids.owner_changed(None), vec![9]);
        assert!(ids.by_local.is_empty() && ids.by_server.is_empty());
    }

    /// A token whose click never came, from a server that has since gone,
    /// can never be taken (signals are matched on the sender), so the owner
    /// change drops it rather than leaving it until the cap evicts it (#3626).
    #[test]
    fn an_owner_change_drops_the_old_owners_unclaimed_tokens_3626() {
        let mut ids = Ids::default();
        ids.tokens.insert(":1.5", 41, "old".into());
        ids.tokens.insert(":1.9", 41, "new".into());
        ids.owner_changed(Some(":1.9"));
        assert_eq!(ids.tokens.len(), 1, "only the new owner's token stays");
        assert_eq!(ids.tokens.take(":1.9", 41).as_deref(), Some("new"));
        ids.tokens.insert(":1.9", 42, "t".into());
        ids.owner_changed(None);
        assert_eq!(ids.tokens.len(), 0, "nobody owns the name: none stay");
    }
}
