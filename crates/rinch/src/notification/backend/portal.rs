//! Linux, sandboxed: the xdg-desktop-portal `Notification` interface
//! (`org.freedesktop.portal.Notification`, #3373), for a Flatpak whose bus
//! proxy hides `org.freedesktop.Notifications`. [`super::linux`] chooses it.
//!
//! - **Ids are the app's.** `AddNotification(id, notification)` takes a
//!   string the app picks, and the portal keys it by the app's id, so two
//!   processes of one Flatpak share one namespace and a notification outlives
//!   the process that sent it. rinch's id goes out as
//!   `rinch-<process token>-<id>` ([`PortalIds`]): an `ActionInvoked` for
//!   another process's notification (or a previous run's) never matches.
//! - **Actions keep rinch's keys.** The body click is `default-action`
//!   `default`, each button's action is `rinch-action-<index>`
//!   ([`super::freedesktop::action_key`]), so `ActionInvoked` is read by the
//!   same [`action_event`] as the server's signal. No key starts with `app.`,
//!   which the portal would send to the application's `org.freedesktop.Application`
//!   interface instead of signalling.
//! - **The icon goes as bytes** (`("bytes", <ay>)`, a serialized `GBytesIcon`):
//!   the file rinch wrote is inside the sandbox, where the host cannot read it.
//! - **No close reasons.** The portal has no `NotificationClosed`: an expiry
//!   or a user's dismissal is never reported, so `on_dismiss` runs only for
//!   [`NotificationHandle::close`](crate::notification::NotificationHandle::close),
//!   which rinch reports itself ([`DismissReason::Closed`]) once it has sent
//!   `RemoveNotification`.
//! - **No capability query.** The portal gives no way to ask whether the
//!   desktop draws buttons; it takes them on every version, so
//!   [`query_capabilities`](crate::notification::query_capabilities) answers
//!   `actions: true` once the portal answers its `version`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use futures_lite::StreamExt;
use tokio::sync::mpsc::UnboundedReceiver;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{Connection, Proxy};

use super::freedesktop::{NO_OWNER, action_event, action_key, call_error, connect};
use super::linux::Cmd;
use crate::notification::{Capabilities, DismissReason, Event, NotificationError, Request, Sink};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.Notification";
/// The action rinch names the body click (`default-action`).
const DEFAULT_ACTION: &str = "default";

/// The errors that mean no notification portal answers: nothing owns the
/// name, or the portal running has no `Notification` interface.
const ABSENT: &[&str] = &[
    NO_OWNER[0],
    NO_OWNER[1],
    "org.freedesktop.DBus.Error.UnknownInterface",
    "org.freedesktop.DBus.Error.UnknownObject",
    "org.freedesktop.DBus.Error.UnknownMethod",
];

fn missing() -> String {
    format!("no notification portal ({IFACE} on {DEST}) on the session bus")
}

fn portal_error(e: zbus::Error) -> NotificationError {
    call_error(e, ABSENT, &missing())
}

/// What a failed `version` read means, and whether the connection is dead.
/// Any answer but a version (no portal, a portal without the interface or
/// the property) is no notification portal.
fn version_error(e: zbus::Error) -> (NotificationError, bool) {
    match e {
        zbus::Error::InputOutput(io) => (
            NotificationError::NoService(format!("the D-Bus session bus went away: {io}")),
            true,
        ),
        other => (
            NotificationError::NoService(format!("{}: {other}", missing())),
            false,
        ),
    }
}

/// The portal ids of this process's notifications.
#[derive(Debug, Clone)]
pub(crate) struct PortalIds {
    prefix: String,
}

impl PortalIds {
    /// Ids for this process: its pid and the time it started them, so
    /// neither another process of the app nor an earlier run with the same
    /// pid shares them.
    pub(crate) fn for_process() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        Self::with_token(&format!("{:x}.{nanos:x}", std::process::id()))
    }

    /// Ids under `token` (tests pick it).
    pub(crate) fn with_token(token: &str) -> Self {
        PortalIds {
            prefix: format!("rinch-{token}-"),
        }
    }

    /// The portal id of rinch's notification `local`.
    pub(crate) fn id(&self, local: u64) -> String {
        format!("{}{local}", self.prefix)
    }

    /// The rinch id a portal id names, if it is one of this process's.
    pub(crate) fn local(&self, id: &str) -> Option<u64> {
        let n = id.strip_prefix(&self.prefix)?;
        // Only the form `id` writes: digits, no leading zero.
        if n.is_empty() || (n.len() > 1 && n.starts_with('0')) {
            return None;
        }
        if !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        n.parse().ok()
    }
}

/// The `notification` dictionary `AddNotification` is sent for `req`, with
/// `icon` the image's PNG bytes.
pub(crate) fn notification_dict<'a>(
    req: &'a Request,
    icon: Option<&'a [u8]>,
) -> HashMap<&'static str, Value<'a>> {
    let mut n: HashMap<&'static str, Value<'a>> = HashMap::new();
    n.insert("title", Value::from(req.title.as_str()));
    if !req.body.is_empty() {
        n.insert("body", Value::from(req.body.as_str()));
    }
    if req.wants_click {
        n.insert("default-action", Value::from(DEFAULT_ACTION));
    }
    if let Some(png) = icon {
        n.insert("icon", Value::from(("bytes", Value::from(png))));
    }
    if !req.actions.is_empty() {
        let buttons: Vec<HashMap<&'static str, Value<'a>>> = req
            .actions
            .iter()
            .enumerate()
            .map(|(i, label)| {
                HashMap::from([
                    ("label", Value::from(label.as_str())),
                    ("action", Value::from(action_key(i))),
                ])
            })
            .collect();
        n.insert("buttons", Value::from(buttons));
    }
    n
}

/// rinch's notifications the portal may still signal about.
type Live = Arc<Mutex<HashSet<u64>>>;

fn lock(live: &Live) -> std::sync::MutexGuard<'_, HashSet<u64>> {
    live.lock().unwrap_or_else(|p| p.into_inner())
}

async fn proxy(conn: &Connection) -> zbus::Result<Proxy<'static>> {
    zbus::proxy::Builder::new(conn)
        .destination(DEST)?
        .path(PATH)?
        .interface(IFACE)?
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// The portal's `Notification` interface version.
async fn version(proxy: &Proxy<'_>) -> zbus::Result<u32> {
    proxy.get_property::<u32>("version").await
}

/// Whether a notification portal answers on `address` (else the session
/// bus) with a `version` of 1 or more.
pub(super) async fn available(address: Option<&str>) -> bool {
    let Ok(conn) = connect(address).await else {
        return false;
    };
    let Ok(proxy) = proxy(&conn).await else {
        return false;
    };
    matches!(version(&proxy).await, Ok(v) if v >= 1)
}

/// Connect, and start the task that turns `ActionInvoked` into [`Event`]s.
async fn open(
    address: Option<&str>,
    ids: &PortalIds,
    live: &Live,
    sink: &Sink,
) -> Result<Proxy<'static>, NotificationError> {
    let conn = connect(address)
        .await
        .map_err(|e| NotificationError::NoService(format!("no D-Bus session bus: {e}")))?;
    let proxy = proxy(&conn).await.map_err(portal_error)?;
    let mut actions = proxy
        .receive_signal("ActionInvoked")
        .await
        .map_err(portal_error)?;
    let ids = ids.clone();
    let live = live.clone();
    let sink = sink.clone();
    tokio::spawn(async move {
        while let Some(msg) = actions.next().await {
            let Ok((id, key, _params)) = msg
                .body()
                .deserialize::<(String, String, Vec<OwnedValue>)>()
            else {
                continue;
            };
            let (Some(local), Some(ev)) = (ids.local(&id), action_event(&key)) else {
                continue;
            };
            // A press ends the notification: a second one reaches nobody.
            if lock(&live).remove(&local) {
                sink(local, ev);
            }
        }
    });
    Ok(proxy)
}

/// The connection, made now if there is none.
async fn ensure_live<'a>(
    conn: &'a mut Option<Proxy<'static>>,
    address: Option<&str>,
    ids: &PortalIds,
    live: &Live,
    sink: &Sink,
) -> Result<&'a Proxy<'static>, NotificationError> {
    if conn.is_none() {
        *conn = Some(open(address, ids, live, sink).await?);
    }
    Ok(conn.as_ref().expect("set above"))
}

/// The image rinch wrote for `req`, read back to go as bytes.
fn icon_bytes(req: &Request) -> Option<Vec<u8>> {
    let path = req.icon.as_ref()?;
    match std::fs::read(path) {
        Ok(png) => Some(png),
        Err(e) => {
            tracing::warn!(
                "notification {}: the icon {} could not be read, so it is shown without it: {e}",
                req.id,
                path.display()
            );
            None
        }
    }
}

/// Serve the worker's commands with the portal, until the backend is gone.
pub(super) async fn run(address: Option<String>, rx: UnboundedReceiver<Cmd>, sink: Sink) {
    run_with(address, PortalIds::for_process(), rx, sink).await;
}

/// [`run`] with the ids given (tests pick the token).
pub(super) async fn run_with(
    address: Option<String>,
    ids: PortalIds,
    mut rx: UnboundedReceiver<Cmd>,
    sink: Sink,
) {
    let live: Live = Arc::default();
    let mut conn: Option<Proxy<'static>> = None;
    while let Some(cmd) = rx.recv().await {
        match cmd {
            Cmd::Capabilities(reply) => {
                let p = match ensure_live(&mut conn, address.as_deref(), &ids, &live, &sink).await {
                    Ok(p) => p,
                    Err(e) => {
                        reply.send(Err(e));
                        continue;
                    }
                };
                match version(p).await {
                    Ok(_) => reply.send(Ok(Capabilities::with_actions(None))),
                    Err(e) => {
                        let (err, dead) = version_error(e);
                        if dead {
                            conn = None;
                        }
                        reply.send(Err(err));
                    }
                }
            }
            Cmd::Show(req) => {
                let p = match ensure_live(&mut conn, address.as_deref(), &ids, &live, &sink).await {
                    Ok(p) => p,
                    Err(e) => {
                        sink(req.id, Event::Failed(e));
                        continue;
                    }
                };
                let icon = icon_bytes(&req);
                let n = notification_dict(&req, icon.as_deref());
                // Live before the call: a press can be signalled before its
                // reply is read.
                lock(&live).insert(req.id);
                let sent = p.call_method("AddNotification", &(ids.id(req.id), n)).await;
                if let Err(e) = sent {
                    lock(&live).remove(&req.id);
                    if matches!(e, zbus::Error::InputOutput(_)) {
                        conn = None;
                    }
                    sink(req.id, Event::Failed(portal_error(e)));
                }
            }
            Cmd::Close(local) => {
                // Not live: pressed, closed already, failed, or not ours.
                if !lock(&live).remove(&local) {
                    continue;
                }
                match ensure_live(&mut conn, address.as_deref(), &ids, &live, &sink).await {
                    Ok(p) => {
                        if let Err(e) = p.call_method("RemoveNotification", &(ids.id(local),)).await
                        {
                            if matches!(e, zbus::Error::InputOutput(_)) {
                                conn = None;
                            }
                            tracing::warn!(
                                "notification {local}: the portal did not remove it: {e}"
                            );
                        }
                    }
                    Err(e) => {
                        tracing::warn!("notification {local}: the portal did not remove it: {e}")
                    }
                }
                // The portal reports no close, so rinch does: the app ended
                // it, and nothing about it will be reported again.
                sink(local, Event::Dismissed(DismissReason::Closed));
            }
        }
    }
}
