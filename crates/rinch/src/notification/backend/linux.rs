//! Linux: the worker thread, and the choice between the two D-Bus services
//! a notification can go to.
//!
//! - **`org.freedesktop.Notifications`** ([`super::freedesktop`]), the
//!   notification server itself (KDE, GNOME, dunst, mako). The default.
//! - **The xdg-desktop-portal `Notification` interface** ([`super::portal`],
//!   #3373), for a sandboxed app: a Flatpak's bus proxy hides the server
//!   unless the manifest asks for it (`--talk-name`), and the portal is how a
//!   sandboxed app is meant to reach it.
//!
//! [`Route::from_env`] decides which. Inside a Flatpak (`/.flatpak-info`
//! exists) the portal is used when it answers a `version` of 1 or more, and
//! the server otherwise (a manifest may still grant the name);
//! `RINCH_NOTIFICATION_BACKEND` (`portal` or `freedesktop`) overrides. The
//! choice is made once, on the worker, before the first command is read, so
//! `show` still makes no IPC call on the calling thread.
//!
//! **Why a current-thread tokio runtime** (the reasoning #1521's portal
//! backend gives): `zbus` runs its internal tasks on its own executor in
//! `async-io` mode and on `tokio::spawn` in tokio mode, and another crate in
//! the app (the `system-tray` feature's `ksni`) can switch it to tokio mode.
//! Running everything inside a tokio runtime is right in both.

use std::path::Path;

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{freedesktop, portal};
use crate::notification::{Backend, NotificationError, Reply, Request, Sink};

/// The environment variable that overrides the choice: `portal` or
/// `freedesktop`.
pub(crate) const OVERRIDE_VAR: &str = "RINCH_NOTIFICATION_BACKEND";

/// What the worker is asked to do, by either service's loop.
pub(super) enum Cmd {
    Show(Request),
    Close(u64),
    Capabilities(Reply),
}

/// Which service notifications go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    /// `org.freedesktop.Notifications`.
    Freedesktop,
    /// The xdg-desktop-portal `Notification` interface.
    Portal,
    /// The portal if `sandboxed` and it answers a `version` of 1 or more,
    /// else the server.
    Auto { sandboxed: bool },
}

impl Route {
    /// The route for this process: [`OVERRIDE_VAR`], else [`Route::Auto`],
    /// sandboxed inside a Flatpak.
    pub(crate) fn from_env() -> Route {
        route_for(
            std::env::var(OVERRIDE_VAR).ok().as_deref(),
            Path::new("/.flatpak-info").exists(),
        )
    }
}

/// The route for an override value (`None`: unset) and whether the process
/// runs inside a Flatpak. An unknown override is logged and ignored.
pub(crate) fn route_for(over: Option<&str>, flatpak: bool) -> Route {
    match over.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("portal") => Route::Portal,
        Some(v) if v.eq_ignore_ascii_case("freedesktop") => Route::Freedesktop,
        Some(v) if !v.is_empty() => {
            tracing::warn!(
                "notifications: {OVERRIDE_VAR}={v:?} is neither `portal` nor `freedesktop`; ignored"
            );
            Route::Auto { sandboxed: flatpak }
        }
        _ => Route::Auto { sandboxed: flatpak },
    }
}

/// The Linux backend: a worker thread speaking to the service [`Route`]
/// chose.
pub(crate) struct LinuxBackend {
    tx: UnboundedSender<Cmd>,
}

impl LinuxBackend {
    /// Start the worker. `address` is a D-Bus address to use instead of the
    /// session bus (tests run a private one).
    pub(crate) fn start(
        address: Option<String>,
        route: Route,
        sink: Sink,
    ) -> Result<Self, NotificationError> {
        let (tx, rx) = unbounded_channel::<Cmd>();
        std::thread::Builder::new()
            .name("rinch-notifications".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        tracing::warn!("notifications: no runtime: {e}");
                        return;
                    }
                };
                rt.block_on(run(address, route, rx, sink));
            })
            .map_err(|e| NotificationError::Platform(e.to_string()))?;
        Ok(LinuxBackend { tx })
    }
}

impl Backend for LinuxBackend {
    fn show(&self, req: Request) -> Result<(), NotificationError> {
        self.tx
            .send(Cmd::Show(req))
            .map_err(|_| NotificationError::Platform("the notification thread has stopped".into()))
    }

    fn close(&self, id: u64) {
        let _ = self.tx.send(Cmd::Close(id));
    }

    fn capabilities(&self, reply: Reply) {
        // A worker that has stopped drops the command, and the reply's drop
        // answers the query with an error.
        let _ = self.tx.send(Cmd::Capabilities(reply));
    }
}

async fn run(address: Option<String>, route: Route, rx: UnboundedReceiver<Cmd>, sink: Sink) {
    let use_portal = match route {
        Route::Freedesktop => false,
        Route::Portal => true,
        Route::Auto { sandboxed: false } => false,
        Route::Auto { sandboxed: true } => {
            let available = portal::available(address.as_deref()).await;
            if !available {
                tracing::debug!(
                    "notifications: sandboxed, but no notification portal answers; \
                     using org.freedesktop.Notifications"
                );
            }
            available
        }
    };
    if use_portal {
        portal::run(address, rx, sink).await;
    } else {
        freedesktop::run(address, rx, sink).await;
    }
}
