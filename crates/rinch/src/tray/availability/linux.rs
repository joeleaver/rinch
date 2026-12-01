//! Availability on Linux: is there a StatusNotifierWatcher, did the item
//! register with it, and on Plasma, is there a host to show it?
//!
//! The bus answers the first and the last: [`Watch`] follows the owners of the
//! watcher's and the hosts' names on a connection of its own. (ksni tells of
//! the watcher only, and `IsStatusNotifierHostRegistered` is always true on
//! Plasma and on GNOME.) ksni answers the second, through [`Reach::registered`].
//! A watcher counts once it has answered a ping: a frozen one can take its name
//! and never register anything, which ksni waits for without a word.
//!
//! On Plasma the watcher is kded's and the host is plasmashell's, so the
//! watcher outlives a panel that died: no host name, no tray. Elsewhere the
//! watcher *is* the panel, and need not own a host name (GNOME's extension
//! does not), so host names are asked about on Plasma alone.

use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use futures_lite::StreamExt;
use zbus::fdo::DBusProxy;
use zbus::message::Type;
use zbus::{MatchRule, MessageStream};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const HOST: &str = "org.kde.StatusNotifierHost";

/// How long a build waits for the bus's first answer. The daemon itself
/// answers it, in a millisecond or so; past this, the tray counts as
/// unavailable until the answer comes.
const FIRST_READING: Duration = Duration::from_secs(1);

/// What is known of the tray.
struct Reading {
    /// The bus has been read at least once.
    read: bool,
    /// Who owns [`WATCHER`], and whether it has answered.
    watcher: Option<(String, bool)>,
    /// The [`HOST`] names that have an owner.
    hosts: BTreeSet<String>,
    /// The item is not known to have failed to register.
    registered: bool,
    /// No host name means no tray.
    needs_host: bool,
}

impl Reading {
    fn available(&self) -> bool {
        self.read
            && self.registered
            && matches!(self.watcher, Some((_, true)))
            && (!self.needs_host || !self.hosts.is_empty())
    }
}

fn is_host(name: &str) -> bool {
    name.strip_prefix(HOST)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// Whether `desktop`, as `XDG_CURRENT_DESKTOP` has it, is Plasma.
fn is_plasma(desktop: &str) -> bool {
    desktop.split(':').any(|d| d.eq_ignore_ascii_case("KDE"))
}

struct State {
    reading: Reading,
    tell: Option<Box<dyn Fn(bool) + Send>>,
}

/// The state the bus thread and the ksni service write.
pub(in crate::tray) struct Reach {
    state: Mutex<State>,
    first: Condvar,
}

impl Reach {
    fn new(needs_host: bool) -> Self {
        Self {
            state: Mutex::new(State {
                reading: Reading {
                    read: false,
                    watcher: None,
                    hosts: BTreeSet::new(),
                    registered: true,
                    needs_host,
                },
                tell: None,
            }),
            first: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Change what is known, and tell if that changes the answer. Told under
    /// the lock, so that answers are told in the order they were reached.
    fn change(&self, f: impl FnOnce(&mut Reading)) {
        let mut state = self.lock();
        let before = state.reading.available();
        f(&mut state.reading);
        let after = state.reading.available();
        if before != after
            && let Some(tell) = &state.tell
        {
            tell(after);
        }
        if state.reading.read {
            self.first.notify_all();
        }
    }

    /// ksni: the item registered, or could not.
    pub(in crate::tray) fn registered(&self, registered: bool) {
        self.change(|r| r.registered = registered);
    }

    /// The bus: the host names that have an owner.
    fn hosts(&self, hosts: BTreeSet<String>) {
        self.change(|r| r.hosts = hosts);
    }

    /// The bus: `name` got an owner, or lost it.
    fn host(&self, name: String, owned: bool) {
        self.change(|r| {
            if owned {
                r.hosts.insert(name);
            } else {
                r.hosts.remove(&name);
            }
        });
    }

    /// The bus: who owns the watcher's name. No one is an answer; one who
    /// does is asked for its own.
    fn watcher(&self, owner: Option<String>) {
        self.change(|r| {
            r.read |= owner.is_none();
            r.watcher = owner.map(|owner| (owner, false));
        });
    }

    /// The watcher that is `owner` answered.
    fn answered(&self, owner: &str) {
        self.change(|r| {
            if let Some((now, answered)) = &mut r.watcher
                && now == owner
            {
                *answered = true;
                r.read = true;
            }
        });
    }
}

/// The thread that follows the tray's names on the session bus. Stops on drop.
pub(in crate::tray) struct Watch {
    reach: Arc<Reach>,
    /// Dropped to stop the thread.
    _stop: tokio::sync::oneshot::Sender<()>,
}

impl Watch {
    /// Start watching the session bus.
    pub(in crate::tray) fn start() -> std::io::Result<Self> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        // A Flatpak's bus proxy hides the host names from it.
        let flatpak = std::path::Path::new("/.flatpak-info").exists();
        let reach = Arc::new(Reach::new(is_plasma(&desktop) && !flatpak));
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let theirs = Arc::clone(&reach);
        std::thread::Builder::new()
            .name("rinch-tray-watch".into())
            .spawn(move || {
                // A current-thread runtime: right whether zbus is in async-io
                // or tokio mode (see `notification::backend::freedesktop`).
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        tracing::warn!("tray: cannot follow the tray's names: {e}");
                        theirs.watcher(None);
                        return;
                    }
                };
                let follow = async {
                    if let Err(e) = follow(&theirs).await {
                        tracing::warn!("tray: cannot follow the tray's names: {e}");
                    }
                    // Nothing can be said of the tray any more.
                    theirs.watcher(None);
                };
                let stopped = async {
                    let _ = stopped.await;
                };
                rt.block_on(futures_lite::future::or(stopped, follow));
            })?;
        Ok(Self { reach, _stop: stop })
    }

    pub(in crate::tray) fn reach(&self) -> Arc<Reach> {
        Arc::clone(&self.reach)
    }

    /// Whether the icon can be shown now, waiting for the bus's first answer
    /// for a bounded time; `tell` hears of every change after it.
    pub(super) fn tell(&self, tell: impl Fn(bool) + Send + 'static) -> bool {
        let (mut state, _) = self
            .reach
            .first
            .wait_timeout_while(self.reach.lock(), FIRST_READING, |s| !s.reading.read)
            .unwrap_or_else(|p| p.into_inner());
        state.tell = Some(Box::new(tell));
        state.reading.available()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // The thread and the service may have a change on its way still.
        self.reach.lock().tell = None;
    }
}

/// Follow the names until the connection ends.
async fn follow(reach: &Arc<Reach>) -> zbus::Result<()> {
    let conn = zbus::Connection::session().await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg0ns("org.kde")?
        .build();
    // Listened to before the names are read, so that no change falls between.
    let mut changes = MessageStream::for_match_rule(rule, &conn, None).await?;
    let bus = DBusProxy::new(&conn).await?;
    let names = bus.list_names().await?;
    let hosts = names.iter().map(|name| name.to_string());
    reach.hosts(hosts.filter(|name| is_host(name)).collect());
    // An error: no one owns it.
    let owner = bus.get_name_owner(WATCHER.try_into()?).await.ok();
    watcher(reach, &conn, owner.map(|owner| owner.to_string()));
    while let Some(change) = changes.next().await {
        let (name, _, new): (String, String, String) = change?.body().deserialize()?;
        if name == WATCHER {
            watcher(reach, &conn, (!new.is_empty()).then_some(new));
        } else if is_host(&name) {
            reach.host(name, !new.is_empty());
        }
    }
    Ok(())
}

/// The watcher's name belongs to `owner` now: ask it to answer, however long
/// it takes, while the names are followed further.
fn watcher(reach: &Arc<Reach>, conn: &zbus::Connection, owner: Option<String>) {
    reach.watcher(owner.clone());
    let Some(owner) = owner else { return };
    let (reach, conn) = (Arc::clone(reach), conn.clone());
    tokio::spawn(async move {
        let ping = conn
            .call_method(
                Some(owner.as_str()),
                "/StatusNotifierWatcher",
                Some("org.freedesktop.DBus.Peer"),
                "Ping",
                &(),
            )
            .await;
        // An error is an answer too. (One the bus sends for an owner that has
        // gone comes with the name's change of owner.)
        if matches!(ping, Ok(_) | Err(zbus::Error::MethodError(..))) {
            reach.answered(&owner);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watched(needs_host: bool) -> (Reach, Arc<Mutex<Vec<bool>>>) {
        let reach = Reach::new(needs_host);
        let told = Arc::new(Mutex::new(Vec::new()));
        let theirs = Arc::clone(&told);
        reach.lock().tell = Some(Box::new(move |a| theirs.lock().unwrap().push(a)));
        (reach, told)
    }

    const PANEL: &str = "org.kde.StatusNotifierHost-42";

    /// A watcher that is there and answers.
    fn up(reach: &Reach) {
        reach.watcher(Some(":1.7".into()));
        reach.answered(":1.7");
    }

    #[test]
    fn only_the_tray_s_own_names_count() {
        assert!(is_host(PANEL) && is_host(HOST));
        assert!(!is_host("org.kde.StatusNotifierHostess"));
        assert!(is_plasma("KDE") && is_plasma("ubuntu:kde"));
        assert!(!is_plasma("GNOME") && !is_plasma("") && !is_plasma("KDEish"));
    }

    /// A frozen watcher has its name and registers nothing.
    #[test]
    fn a_watcher_counts_once_it_answers() {
        let (reach, told) = watched(false);
        reach.watcher(Some(":1.7".into()));
        assert!(!reach.lock().reading.read, "the build waits for the answer");
        reach.watcher(Some(":1.8".into()));
        reach.answered(":1.7");
        assert!(told.lock().unwrap().is_empty(), "an answer of the last one");
        reach.answered(":1.8");
        assert_eq!(*told.lock().unwrap(), [true]);
    }

    #[test]
    fn no_watcher_is_a_reading() {
        let (reach, told) = watched(false);
        reach.watcher(None);
        assert!(reach.lock().reading.read && told.lock().unwrap().is_empty());
    }

    /// Off Plasma the watcher is the panel: GNOME's owns no host name.
    #[test]
    fn off_plasma_a_watcher_is_enough() {
        let (reach, told) = watched(false);
        reach.host(PANEL.into(), true);
        up(&reach);
        reach.host(PANEL.into(), false);
        reach.watcher(None);
        up(&reach);
        assert_eq!(*told.lock().unwrap(), [true, false, true]);
    }

    /// On Plasma the watcher (kded) stays when the panel (plasmashell) goes.
    #[test]
    fn on_plasma_the_last_host_going_is_the_tray_going() {
        let (reach, told) = watched(true);
        up(&reach);
        assert!(told.lock().unwrap().is_empty(), "a watcher with no host");
        reach.host(PANEL.into(), true);
        reach.host("org.kde.StatusNotifierHost-43".into(), true);
        reach.host(PANEL.into(), false);
        assert_eq!(*told.lock().unwrap(), [true], "one host is left");
        reach.host("org.kde.StatusNotifierHost-43".into(), false);
        reach.host(PANEL.into(), true);
        assert_eq!(*told.lock().unwrap(), [true, false, true]);
    }

    #[test]
    fn an_item_that_could_not_register_has_no_tray() {
        let (reach, told) = watched(false);
        up(&reach);
        reach.registered(false);
        reach.registered(false);
        reach.registered(true);
        assert_eq!(*told.lock().unwrap(), [true, false, true]);
    }
}
