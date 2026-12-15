//! Availability on Linux: has a StatusNotifierWatcher taken the item, and on
//! Plasma, is there a host to show it?
//!
//! [`Watch`] answers both on a bus connection of its own, apart from ksni's.
//! It follows the owners of the watcher's and the hosts' names, learns the
//! name ksni's item takes (`org.kde.StatusNotifierItem-<pid>-<n>`), and reads
//! the watcher's `RegisteredStatusNotifierItems` whenever the watcher changes
//! or says an item came or went. The item counts only once that list names it
//! (issue #3119). A watcher answering a property read is a watcher whose main
//! loop runs: GDBus and Qt answer `Peer.Ping` off it, so a watcher that hung
//! just after appearing used to read as available, and ksni's
//! `watcher_online` comes before its registration, not after.
//!
//! On Plasma the watcher is kded's and the host is plasmashell's, so the
//! watcher outlives a panel that died, and keeps the item listed: no host
//! name, no tray. Elsewhere the watcher *is* the panel, and need not own a
//! host name (GNOME's extension does not), so host names are asked about on
//! Plasma alone. (`IsStatusNotifierHostRegistered` cannot say: it is always
//! true on Plasma and on GNOME.)

use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use futures_lite::StreamExt;
use zbus::fdo::DBusProxy;
use zbus::message::Type;
use zbus::zvariant::Value;
use zbus::{MatchRule, MessageStream};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const HOST: &str = "org.kde.StatusNotifierHost";
/// What ksni names an item, before `-<pid>-<n>`.
const ITEM: &str = "org.kde.StatusNotifierItem";

/// How long a build waits for the bus's first answer, and before that for the
/// watch to be listening. The daemon and a live watcher answer in a
/// millisecond or so; past this, the tray counts as unavailable until the
/// answer comes.
const FIRST_READING: Duration = Duration::from_secs(1);

/// The item rinch exports, as the bus knows it.
#[derive(Debug, PartialEq)]
struct Item {
    /// The well-known name ksni took.
    name: String,
    /// The unique name of the connection that took it.
    owner: String,
    /// The name has lost its owner: the service is down.
    gone: bool,
}

impl Item {
    /// Whether `entry`, from `RegisteredStatusNotifierItems`, is this item.
    /// Watchers write the bus name and then the path: KDE's the name the item
    /// gave, GNOME's extension the unique name of the connection that owns it.
    fn is(&self, entry: &str) -> bool {
        let bus = entry.split('/').next().unwrap_or_default();
        !bus.is_empty() && (bus == self.name || bus == self.owner)
    }
}

/// The current owner of the watcher's name.
struct Watcher {
    owner: String,
    /// What it last listed; `None` until it has answered.
    listed: Option<Vec<String>>,
}

/// What is known of the tray.
struct Reading {
    /// The bus has been read at least once: the watcher's name has no owner,
    /// or its owner has answered.
    read: bool,
    watcher: Option<Watcher>,
    item: Option<Item>,
    /// The [`HOST`] names that have an owner.
    hosts: BTreeSet<String>,
    /// No host name means no tray.
    needs_host: bool,
    /// The newest list read applied (see [`Reach::next_read`]).
    applied: u64,
}

impl Reading {
    /// Whether the watcher lists the item.
    fn taken(&self) -> bool {
        let (Some(watcher), Some(item)) = (&self.watcher, &self.item) else {
            return false;
        };
        let listed = watcher.listed.iter().flatten();
        !item.gone && listed.into_iter().any(|entry| item.is(entry))
    }

    fn available(&self) -> bool {
        self.read && self.taken() && (!self.needs_host || !self.hosts.is_empty())
    }

    /// Whether the read numbered `read`, or a newer one, has been taken in:
    /// what a build waits for.
    fn settled(&self, read: u64) -> bool {
        self.read && (self.watcher.is_none() || (self.item.is_some() && self.applied >= read))
    }
}

fn is_host(name: &str) -> bool {
    name.strip_prefix(HOST)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// Whether `name` is the name ksni gives an item of the process `pid`.
fn is_item_of(name: &str, pid: u32) -> bool {
    let Some((of, n)) = name
        .strip_prefix(ITEM)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.split_once('-'))
    else {
        return false;
    };
    of == pid.to_string() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
}

/// The item names of this process that a live [`Watch`] has taken for its
/// tray's: a name is one tray's, never two.
type Claims = Arc<Mutex<BTreeSet<String>>>;

static CLAIMS: LazyLock<Claims> = LazyLock::new(Claims::default);

/// The instance number of an item name of the process `pid`, if it is one.
fn instance(name: &str, pid: u32) -> Option<u64> {
    is_item_of(name, pid).then(|| name.rsplit('-').next()?.parse().ok())?
}

/// Whether `desktop`, as `XDG_CURRENT_DESKTOP` has it, is Plasma.
fn is_plasma(desktop: &str) -> bool {
    desktop.split(':').any(|d| d.eq_ignore_ascii_case("KDE"))
}

struct State {
    reading: Reading,
    /// Reads numbered so far (see [`Reach::next_read`]).
    reads: u64,
    tell: Option<Box<dyn Fn(bool) + Send>>,
}

/// The state the bus thread writes and the tray reads.
struct Reach {
    state: Mutex<State>,
    changed: Condvar,
    claims: Claims,
}

impl Reach {
    fn new(needs_host: bool, claims: Claims) -> Self {
        Self {
            claims,
            state: Mutex::new(State {
                reading: Reading {
                    read: false,
                    watcher: None,
                    item: None,
                    hosts: BTreeSet::new(),
                    needs_host,
                    applied: 0,
                },
                reads: 0,
                tell: None,
            }),
            changed: Condvar::new(),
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
        self.changed.notify_all();
    }

    /// A number for a read of the watcher's list, newer than every one before.
    /// Reads can finish out of order; an older one never undoes a newer one.
    fn next_read(&self) -> u64 {
        let mut state = self.lock();
        state.reads += 1;
        state.reads
    }

    /// The owner of the watcher's name, if any.
    fn watcher_owner(&self) -> Option<String> {
        let state = self.lock();
        state.reading.watcher.as_ref().map(|w| w.owner.clone())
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
    /// does has listed nothing yet.
    fn watcher(&self, owner: Option<String>) {
        self.change(|r| {
            r.read |= owner.is_none();
            r.watcher = owner.map(|owner| Watcher {
                owner,
                listed: None,
            });
        });
    }

    /// The watcher that is `owner` listed `items` in the read numbered `read`.
    fn listed(&self, owner: &str, read: u64, items: Vec<String>) {
        self.change(|r| {
            if let Some(watcher) = &mut r.watcher
                && watcher.owner == owner
                && read > r.applied
            {
                watcher.listed = Some(items);
                r.applied = read;
                r.read = true;
            }
        });
    }

    /// Whether the tray's item is still to be learned.
    fn item_unknown(&self) -> bool {
        self.lock().reading.item.is_none()
    }

    /// The bus: an item name of this process got the owner `owner`, or lost
    /// it. The first one that no other tray has claimed is this tray's: its
    /// build spawns ksni's service, which takes it, once the watch listens.
    /// (ksni 0.3 takes its name once, as its service starts, and keeps it.)
    fn item(&self, name: String, owner: Option<String>) {
        self.change(|r| match (&mut r.item, owner) {
            (None, Some(owner)) => {
                let mut claims = self.claims.lock().unwrap_or_else(|p| p.into_inner());
                if claims.insert(name.clone()) {
                    r.item = Some(Item {
                        name,
                        owner,
                        gone: false,
                    });
                }
            }
            (Some(item), None) if item.name == name => item.gone = true,
            _ => {}
        });
    }

    /// Whether a tray has taken `name` for its item.
    fn claimed(&self, name: &str) -> bool {
        let claims = self.claims.lock().unwrap_or_else(|p| p.into_inner());
        claims.contains(name)
    }

    /// The tray is going: its item name is no one's.
    fn release(&self) {
        if let Some(item) = &self.lock().reading.item {
            let mut claims = self.claims.lock().unwrap_or_else(|p| p.into_inner());
            claims.remove(&item.name);
        }
    }
}

/// The thread that follows the tray's names on the session bus. Stops on drop.
pub(in crate::tray) struct Watch {
    reach: Arc<Reach>,
    /// Asks the thread for a read of the watcher's list, by number.
    reads: tokio::sync::mpsc::UnboundedSender<u64>,
    /// Dropped to stop the thread.
    _stop: tokio::sync::oneshot::Sender<()>,
}

impl Watch {
    /// Start watching the session bus. Returns once the thread listens for
    /// the names, or [`FIRST_READING`] has passed: the item's name must be
    /// taken after that to be learned.
    pub(in crate::tray) fn start() -> std::io::Result<Self> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        // A Flatpak's bus proxy hides the host names from it.
        let flatpak = std::path::Path::new("/.flatpak-info").exists();
        let needs_host = is_plasma(&desktop) && !flatpak;
        let reach = Arc::new(Reach::new(needs_host, Arc::clone(&CLAIMS)));
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let (reads, asked) = tokio::sync::mpsc::unbounded_channel();
        let (listening, heard) = std::sync::mpsc::channel::<()>();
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
                    if let Err(e) = follow(&theirs, listening, asked).await {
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
        // An error is the thread giving up, which it has said.
        let _ = heard.recv_timeout(FIRST_READING);
        Ok(Self {
            reach,
            reads,
            _stop: stop,
        })
    }

    /// Whether the icon can be shown now, after a fresh read of the watcher's
    /// list, waited for for a bounded time; `tell` hears of every change
    /// after it. Called once ksni's service is up, and has registered with a
    /// watcher if there was one.
    pub(super) fn tell(&self, tell: impl Fn(bool) + Send + 'static) -> bool {
        let read = self.reach.next_read();
        // A closed channel: the thread has stopped, and said so.
        let _ = self.reads.send(read);
        let (mut state, _) = self
            .reach
            .changed
            .wait_timeout_while(self.reach.lock(), FIRST_READING, |s| {
                !s.reading.settled(read)
            })
            .unwrap_or_else(|p| p.into_inner());
        state.tell = Some(Box::new(tell));
        state.reading.available()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // The thread may have a change on its way still.
        self.reach.lock().tell = None;
        self.reach.release();
    }
}

/// Follow the names, and read the watcher's list when it may have changed,
/// until the connection ends. `listening` is told once nothing can be missed;
/// `asked` brings reads the tray asks for.
async fn follow(
    reach: &Arc<Reach>,
    listening: std::sync::mpsc::Sender<()>,
    mut asked: tokio::sync::mpsc::UnboundedReceiver<u64>,
) -> zbus::Result<()> {
    let conn = zbus::Connection::session().await?;
    let names = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg0ns("org.kde")?
        .build();
    // The watcher's own signals: `StatusNotifierItemRegistered` and the like.
    let said = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(WATCHER)?
        .path(WATCHER_PATH)?
        .interface(WATCHER)?
        .build();
    // Listened to before the names are read, so that no change falls between.
    let mut names = MessageStream::for_match_rule(names, &conn, None).await?;
    let mut said = MessageStream::for_match_rule(said, &conn, None).await?;
    let _ = listening.send(());
    let pid = std::process::id();
    let bus = DBusProxy::new(&conn).await?;
    let hosts = bus.list_names().await?.into_iter();
    reach.hosts(
        hosts
            .map(|n| n.to_string())
            .filter(|n| is_host(n))
            .collect(),
    );
    // An error: no one owns it.
    let owner = bus.get_name_owner(WATCHER.try_into()?).await.ok();
    reach.watcher(owner.map(|owner| owner.to_string()));
    read(reach, &conn, reach.next_read());
    loop {
        tokio::select! {
            change = names.next() => {
                let Some(change) = change else { break };
                // A body that is not the daemon's (it never is) says nothing.
                let Ok((name, _, new)) = change?.body().deserialize::<(String, String, String)>()
                else {
                    continue;
                };
                let new = (!new.is_empty()).then_some(new);
                if name == WATCHER {
                    reach.watcher(new);
                    read(reach, &conn, reach.next_read());
                } else if is_host(&name) {
                    reach.host(name, new.is_some());
                } else if is_item_of(&name, pid) {
                    reach.item(name, new);
                }
            }
            signal = said.next() => {
                if signal.is_none() { break }
                read(reach, &conn, reach.next_read());
            }
            Some(number) = asked.recv() => {
                // The build's read. Its item's name may have been taken before
                // the watch listened (a bus slower than `FIRST_READING`).
                if reach.item_unknown() {
                    find_item(reach, &bus, pid).await;
                }
                read(reach, &conn, number);
            }
        }
    }
    Ok(())
}

/// Learn the tray's item from the names the bus has now: of this process's
/// item names that no tray has claimed, the newest (ksni numbers them in
/// the order its services start).
async fn find_item(reach: &Reach, bus: &DBusProxy<'_>, pid: u32) {
    let Ok(names) = bus.list_names().await else {
        return;
    };
    let mut ours: Vec<_> = names
        .into_iter()
        .filter_map(|name| Some((instance(name.as_str(), pid)?, name)))
        .collect();
    ours.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    for (_, name) in ours {
        if reach.claimed(name.as_str()) {
            continue;
        }
        if let Ok(owner) = bus.get_name_owner(name.inner().clone()).await {
            reach.item(name.to_string(), Some(owner.to_string()));
            return;
        }
    }
}

/// Read the watcher's list as the read numbered `number`, however long it
/// takes, while the names are followed further. A watcher that hangs never
/// answers, and its item never counts.
fn read(reach: &Arc<Reach>, conn: &zbus::Connection, number: u64) {
    let Some(owner) = reach.watcher_owner() else {
        return;
    };
    let (reach, conn) = (Arc::clone(reach), conn.clone());
    tokio::spawn(async move {
        let reply = conn
            .call_method(
                Some(owner.as_str()),
                WATCHER_PATH,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(WATCHER, "RegisteredStatusNotifierItems"),
            )
            .await;
        let items = match reply {
            Ok(reply) => reply
                .body()
                .deserialize::<Value<'_>>()
                .ok()
                .and_then(|v| Vec::<String>::try_from(v).ok())
                .unwrap_or_default(),
            // An answer too, from the watcher's own loop (no such object or
            // property): it lists nothing. One the bus sends for an owner
            // that has gone comes with the name's change of owner.
            Err(zbus::Error::MethodError(..)) => Vec::new(),
            Err(e) => {
                tracing::debug!("tray: cannot read the watcher's items: {e}");
                return;
            }
        };
        reach.listed(&owner, number, items);
    });
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
