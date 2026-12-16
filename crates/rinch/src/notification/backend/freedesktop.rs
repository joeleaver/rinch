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

use ordered_stream::OrderedStreamExt;
use tokio::sync::mpsc::UnboundedReceiver;
use zbus::message::Sequence;
use zbus::zvariant::Value;
use zbus::{Connection, Proxy};

use super::click_tokens::with_token;
use super::freedesktop_ids::Ids;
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

struct Live {
    proxy: Proxy<'static>,
    /// The task reading this connection's signals and owner changes. It
    /// ends when the connection does, after handling everything the
    /// connection had read, and then ends the connection's notifications
    /// ([`Ids::lost`], #3645). `None` once [`Live::retire`] has waited for it.
    bus: Option<tokio::task::JoinHandle<()>>,
}

impl Live {
    /// Whether the bus task has ended: the connection is gone, and what it
    /// mapped has been ended.
    fn is_dead(&self) -> bool {
        self.bus.as_ref().is_none_or(|bus| bus.is_finished())
    }

    /// Give up on this connection, which failed (#3645). Its socket is shut,
    /// so the bus task's stream ends once it has read what the socket still
    /// held, and the task is waited for: a click or a close the bus had
    /// delivered is still reported as such, and every other notification of
    /// the connection is ended by the time this returns. Aborting the task
    /// instead lost what it had not handled yet, and left the rest to the
    /// next `show`.
    async fn retire(mut self) {
        // Shutting a socket the peer already closed fails; the stream ends
        // either way. What the kernel still buffers is read before the end.
        let _ = self.proxy.connection().clone().close().await;
        if let Some(bus) = self.bus.take() {
            let _ = bus.await;
        }
    }
}

impl Drop for Live {
    /// A connection dropped without [`Live::retire`] (the backend is gone)
    /// takes its bus task with it: nobody is left to report to.
    fn drop(&mut self) {
        if let Some(bus) = &self.bus {
            bus.abort();
        }
    }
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
    let signals = proxy
        .receive_all_signals()
        .await
        .map_err(|e| NotificationError::Platform(e.to_string()))?;
    // The service's owner changes, joined with the signals in the bus's
    // order and read on the same task (#3635): a server's last signals are
    // handled before its departure, and a restarted server's first ones
    // after it.
    let owners = zbus::fdo::DBusProxy::new(&conn)
        .await
        .map_err(|e| NotificationError::Platform(e.to_string()))?
        .receive_name_owner_changed_with_args(&[(0, DEST)])
        .await
        .map_err(|e| NotificationError::Platform(e.to_string()))?;
    let mut bus = ordered_stream::join(
        OrderedStreamExt::map(signals, Bus::Signal),
        OrderedStreamExt::map(owners, Bus::Owner),
    );
    let ids = ids.clone();
    let sink = sink.clone();
    let bus = tokio::spawn(async move {
        while let Some(item) = OrderedStreamExt::next(&mut bus).await {
            match item {
                Bus::Signal(msg) => {
                    if let Some((local, ev)) = read_signal(&msg, &ids) {
                        sink(local, ev);
                    }
                }
                Bus::Owner(change) => {
                    for local in owner_left(&change, &ids) {
                        sink(local, Event::Dismissed(DismissReason::Unknown));
                    }
                }
            }
        }
        // The connection is gone (the bus died, or it was shut), and
        // everything it read has been handled above: what it still maps
        // can no longer be reached (#3645).
        let gone = ids.lock().unwrap_or_else(|p| p.into_inner()).lost();
        for local in gone {
            sink(local, Event::Dismissed(DismissReason::Unknown));
        }
    });
    Ok(Live {
        proxy,
        bus: Some(bus),
    })
}

/// What the bus task reads: one of the service's signals, or a change of its
/// owner.
enum Bus {
    Signal(zbus::Message),
    Owner(zbus::fdo::NameOwnerChanged),
}

/// The notifications that ended because `change` took the service's name
/// from its owner (none when nobody owned it).
fn owner_left(change: &zbus::fdo::NameOwnerChanged, ids: &Mutex<Ids>) -> Vec<u64> {
    let Ok(args) = change.args() else {
        return Vec::new();
    };
    let Some(old) = args.old_owner().as_ref() else {
        return Vec::new();
    };
    ids.lock()
        .unwrap_or_else(|p| p.into_inner())
        .owner_left(old.as_str(), change.message().recv_position())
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

/// The unique name that owns the notification service now (`None`: nobody
/// does, or the bus refused to say), or an error that means the connection
/// is gone. A proxy that cannot be made counts as gone: that fails only on a
/// broken connection.
async fn current_owner(live: &Live) -> zbus::Result<Option<String>> {
    let dbus = zbus::fdo::DBusProxy::new(live.proxy.connection()).await?;
    let name = zbus::names::BusName::try_from(DEST)?;
    match dbus.get_name_owner(name).await {
        Ok(owner) => Ok(Some(owner.to_string())),
        Err(zbus::fdo::Error::ZBus(e)) if is_gone(&e) => Err(e),
        Err(_) => Ok(None),
    }
}

/// Whether `e` says the connection is gone.
fn is_gone(e: &zbus::Error) -> bool {
    matches!(e, zbus::Error::InputOutput(_))
}

/// Retire the connection in `live`, if there is one (see [`Live::retire`]).
async fn retire(live: &mut Option<Live>) {
    if let Some(l) = live.take() {
        l.retire().await;
    }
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

/// `Notify`: the server's id, the unique name of the server that issued it,
/// and the reply's position on the bus (for [`Ids::insert`]).
async fn notify(live: &Live, req: &Request) -> zbus::Result<(String, u32, Sequence)> {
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
    Ok((sender, id, reply.recv_position()))
}

/// The connection, made now if there is none.
async fn ensure_live<'a>(
    live: &'a mut Option<Live>,
    address: Option<&str>,
    ids: &Arc<Mutex<Ids>>,
    sink: &Sink,
) -> Result<&'a Live, NotificationError> {
    if live.as_ref().is_some_and(Live::is_dead) {
        // The bus task saw the connection end and ended its notifications;
        // wait for it, then make a new one rather than fail this command.
        retire(live).await;
    }
    if live.is_none() {
        // A new connection, perhaps to a new bus: what the last one mapped
        // can no longer be reached, and its bus positions and unique names
        // mean nothing on this one (a restarted daemon numbers both from the
        // start again).
        let gone = ids.lock().unwrap_or_else(|p| p.into_inner()).reset();
        for local in gone {
            sink(local, Event::Dismissed(DismissReason::Unknown));
        }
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
                        if is_gone(&e) {
                            retire(&mut live).await;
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
                    Ok((sender, server, at)) => {
                        let mut stale = Vec::new();
                        let early = ids
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .insert(&sender, server, req.id, at, &mut stale);
                        for old in stale {
                            sink(old, Event::Dismissed(DismissReason::Unknown));
                        }
                        if let Some(ev) = early {
                            sink(req.id, ev);
                        }
                    }
                    Err(e) => {
                        // A dead connection is made again on the next show.
                        if is_gone(&e) {
                            retire(&mut live).await;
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
                // same number names someone else's notification. A server
                // that no longer owns the name took the notification with
                // it; only this one is ended here, the rest of that server's
                // are the bus task's, in the bus's order (#3635).
                let now = match current_owner(l).await {
                    Ok(now) => now,
                    // The bus task ends this one with the rest, after
                    // anything about it the bus had delivered.
                    Err(_) => {
                        retire(&mut live).await;
                        continue;
                    }
                };
                if now.as_deref() != Some(owner.as_str()) {
                    let ended = ids.lock().unwrap_or_else(|p| p.into_inner()).end(local);
                    if ended {
                        sink(local, Event::Dismissed(DismissReason::Unknown));
                    }
                    continue;
                }
                // The server answers with NotificationClosed(reason 3).
                let sent = l
                    .proxy
                    .call::<_, _, ()>("CloseNotification", &(server,))
                    .await;
                if sent.as_ref().is_err_and(is_gone) {
                    retire(&mut live).await;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "freedesktop_tests.rs"]
mod tests;
