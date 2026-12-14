//! Linux: the XDG desktop portal's colour-scheme setting (#3277).
//!
//! `org.freedesktop.portal.Settings` on `org.freedesktop.portal.Desktop`,
//! namespace `org.freedesktop.appearance`, key `color-scheme`: a `u32`, `0`
//! no preference, `1` prefer dark, `2` prefer light. GNOME and KDE Plasma both
//! publish it, and send `SettingChanged(namespace, key, value)` when it
//! changes. Version 2 of the interface has `ReadOne`, which answers the value;
//! version 1 only `Read`, which answers it wrapped in one more variant.
//!
//! One thread for the life of the process, in a current-thread tokio runtime
//! (the reasoning the notification and hotkey backends give: zbus runs its
//! tasks on its own executor in `async-io` mode and on `tokio::spawn` in tokio
//! mode, which another crate in the app — `ksni` — can switch it to; inside a
//! tokio runtime both work). It subscribes to `SettingChanged` before it
//! reads, so a change made between the two is not lost. No session bus or no
//! portal leaves the system's scheme unknown (light), and says so at debug
//! level.

use std::sync::mpsc::SyncSender;
use std::time::Duration;

use futures_lite::StreamExt;
use zbus::zvariant::{OwnedValue, Value};

use super::ColorScheme;

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

/// How long the app's start waits for the portal's first answer before it
/// opens a window in the scheme it has. A local D-Bus round trip takes a few
/// milliseconds; a portal being started by D-Bus activation can take longer.
pub(crate) const FIRST_READ_WAIT: Duration = Duration::from_millis(500);

/// Where a reading goes: the process's system scheme, or a test's channel.
pub(crate) type Sink = Box<dyn Fn(Option<ColorScheme>) + Send>;

/// Start the listening thread (once per process), and wait for its first
/// reading, at most [`FIRST_READ_WAIT`].
pub(crate) fn start() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let ready = spawn(None, Box::new(super::set_system_color_scheme));
    if let Some(ready) = ready {
        let _ = ready.recv_timeout(FIRST_READ_WAIT);
    }
}

/// Start a listening thread on `address` (the session bus when `None`),
/// handing each reading to `sink`. Answers the channel the first reading (or
/// the failure to make one) is announced on; `None` if no thread could start.
pub(crate) fn spawn(address: Option<String>, sink: Sink) -> Option<std::sync::mpsc::Receiver<()>> {
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
    let spawned = std::thread::Builder::new()
        .name("rinch-color-scheme".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    tracing::debug!("color scheme: no runtime: {e}");
                    let _ = ready_tx.try_send(());
                    return;
                }
            };
            rt.block_on(async {
                if let Err(e) = listen(address.as_deref(), &sink, &ready_tx).await {
                    tracing::debug!("color scheme: the desktop portal is not available: {e}");
                }
                let _ = ready_tx.try_send(());
            });
        });
    spawned.ok().map(|_| ready_rx)
}

async fn listen(address: Option<&str>, sink: &Sink, ready: &SyncSender<()>) -> zbus::Result<()> {
    let conn = match address {
        Some(a) => zbus::connection::Builder::address(a)?.build().await?,
        None => zbus::Connection::session().await?,
    };
    let proxy = zbus::Proxy::new(&conn, DESTINATION, PATH, INTERFACE).await?;
    let mut changes = proxy.receive_signal("SettingChanged").await?;
    sink(read(&proxy).await);
    let _ = ready.try_send(());
    while let Some(msg) = changes.next().await {
        let Ok((namespace, key, value)) = msg.body().deserialize::<(String, String, OwnedValue)>()
        else {
            continue;
        };
        if namespace == NAMESPACE && key == KEY {
            sink(scheme_of_value(&value));
        }
    }
    Ok(())
}

/// The current setting: `ReadOne` (version 2), else `Read` (version 1).
/// `None` when the portal has no such setting or cannot answer.
async fn read(proxy: &zbus::Proxy<'_>) -> Option<ColorScheme> {
    if let Ok(value) = proxy
        .call::<_, _, OwnedValue>("ReadOne", &(NAMESPACE, KEY))
        .await
    {
        return scheme_of_value(&value);
    }
    match proxy
        .call::<_, _, OwnedValue>("Read", &(NAMESPACE, KEY))
        .await
    {
        Ok(value) => scheme_of_value(&value),
        Err(e) => {
            tracing::debug!("color scheme: the portal has no {NAMESPACE} {KEY}: {e}");
            None
        }
    }
}

/// The scheme a portal value names, through any variant wrapping (`Read`
/// answers the `u32` inside one more variant).
pub(crate) fn scheme_of_value(value: &Value<'_>) -> Option<ColorScheme> {
    match value {
        Value::Value(inner) => scheme_of_value(inner),
        Value::U32(v) => scheme_of_setting(*v),
        _ => None,
    }
}

/// The portal's setting: `1` prefers dark, `2` prefers light, anything else
/// (`0`, no preference) states none.
pub(crate) fn scheme_of_setting(value: u32) -> Option<ColorScheme> {
    match value {
        1 => Some(ColorScheme::Dark),
        2 => Some(ColorScheme::Light),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
