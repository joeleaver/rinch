//! Availability on Linux: has a StatusNotifierWatcher taken the item, and on
//! Plasma, is there a host to show it?
//!
//! [`Watch`] answers both on a bus connection of its own, apart from ksni's.
//! It follows the owners of the watcher's and the hosts' names, and reads the
//! watcher's `RegisteredStatusNotifierItems` whenever the watcher changes or
//! says an item came or went. The tray counts only while that list names its
//! item (issue #3119). A watcher answering a property read is a watcher whose
//! main loop runs: GDBus and Qt answer `Peer.Ping` off it, so a watcher that
//! hung just after appearing used to read as available, and ksni's
//! `watcher_online` comes before its registration, not after.
//!
//! Which item is this tray's: the name ksni's service takes
//! (`org.kde.StatusNotifierItem-<pid>-<n>`) is the one this process's item
//! names gain across [`Watch::around_spawn`], which spawns one service at a
//! time ([`SPAWNING`]). ksni says neither the name nor its connection.
//!
//! On Plasma the watcher is kded's and the host is plasmashell's, so the
//! watcher outlives a panel that died, and keeps the item listed: no host
//! name, no tray. Elsewhere the watcher *is* the panel, and need not own a
//! host name (GNOME's extension does not), so host names are asked about on
//! Plasma alone. (`IsStatusNotifierHostRegistered` cannot say: it is always
//! true on Plasma and on GNOME.)

use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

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

/// How long a build waits for the watcher's list. A live watcher answers in a
/// millisecond or so; past this, the tray counts as unavailable until the
/// answer comes.
const FIRST_READING: Duration = Duration::from_secs(1);

/// How long a build waits for each list of the bus's item names. The first
/// waits for the watch thread to connect and set up too, which a session bus
/// under load at login can take seconds over; past this the item is never
/// known, so it is as long as the build waits for ksni's own setup.
const ITEM_NAMES: Duration = super::super::bounded::BUILD_WAIT;

use super::super::bounded::BoundedError;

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

/// This process's item names on the bus, each with its owner.
type ItemNames = Vec<(String, String)>;

/// The one item name in `after` that is not in `before`: the service spawned
/// between the two took it. None or several (another ksni service of the
/// process took one meanwhile, such as a late one from a build that gave
/// up) is no item: the tray then never counts.
fn new_item(before: &ItemNames, after: ItemNames) -> Option<(String, String)> {
    let mut new = after
        .into_iter()
        .filter(|(name, _)| before.iter().all(|(old, _)| old != name));
    let item = new.next()?;
    new.next().is_none().then_some(item)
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
        self.read && (self.watcher.is_none() || self.applied >= read)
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

/// Whether `desktop`, as `XDG_CURRENT_DESKTOP` has it, is Plasma.
fn is_plasma(desktop: &str) -> bool {
    desktop.split(':').any(|d| d.eq_ignore_ascii_case("KDE"))
}

/// Taken while a tray's ksni service spawns, and its item names are compared
/// before and after: one tray at a time, so that the name gained is its own.
/// Waited for until a deadline, not for ever: a build on another thread that
/// holds it on a watcher that never answers must not double this build's
/// wait (#3586).
static SPAWNING: Turn = Turn {
    taken: Mutex::new(false),
    freed: Condvar::new(),
};

/// A lock that can be waited for until a deadline.
struct Turn {
    taken: Mutex<bool>,
    freed: Condvar,
}

/// [`Turn`] taken, until dropped (a panic included).
struct Taken(&'static Turn);

impl Turn {
    /// The turn, once no one else has it, or `None` at `deadline`.
    fn take(&'static self, deadline: Instant) -> Option<Taken> {
        let mut taken = self.taken.lock().unwrap_or_else(|p| p.into_inner());
        while *taken {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            taken = self
                .freed
                .wait_timeout(taken, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        *taken = true;
        Some(Taken(self))
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        *self.0.taken.lock().unwrap_or_else(|p| p.into_inner()) = false;
        self.0.freed.notify_one();
    }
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
}

impl Reach {
    fn new(needs_host: bool) -> Self {
        Self {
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

    /// The tray's item is `name`, which `owner` holds.
    fn item(&self, name: String, owner: String) {
        self.change(|r| {
            r.item = Some(Item {
                name,
                owner,
                gone: false,
            })
        });
    }

    /// The bus: the item name `name` lost its owner. If it is the tray's, the
    /// service is down. (ksni 0.3 takes its name once, and keeps it.)
    fn item_lost(&self, name: &str) {
        self.change(|r| {
            if let Some(item) = &mut r.item
                && item.name == name
            {
                item.gone = true;
            }
        });
    }
}

/// What a build asks of the watch thread.
enum Ask {
    /// A read of the watcher's list, by number.
    Read(u64),
    /// This process's item names, each with its owner.
    ItemNames(std::sync::mpsc::Sender<ItemNames>),
}

/// The thread that follows the tray's names on the session bus. Stops on drop.
pub(in crate::tray) struct Watch {
    reach: Arc<Reach>,
    asks: tokio::sync::mpsc::UnboundedSender<Ask>,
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
        let (asks, asked) = tokio::sync::mpsc::unbounded_channel();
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
                    if let Err(e) = follow(&theirs, asked).await {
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
        Ok(Self {
            reach,
            asks,
            _stop: stop,
        })
    }

    /// This process's item names on the bus, or `None` if the thread did not
    /// say within `wait`.
    fn item_names(&self, wait: Duration) -> Option<ItemNames> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.asks.send(Ask::ItemNames(tx)).ok()?;
        rx.recv_timeout(wait).ok()
    }

    /// Run `spawn`, which starts the tray's ksni service and waits for it for
    /// the time it is given, and learn the item name it took: the one this
    /// process's item names gained meanwhile. One tray at a time
    /// ([`SPAWNING`]), so no other tray's name is among them. ksni returns
    /// from its spawn only once its name is granted, and the daemon answers
    /// this thread's later `ListNames` after that.
    ///
    /// The wait for the turn and the spawn share `wait` (#3586): a build on
    /// another thread, spawning on a watcher that never answers, costs this
    /// one part of its own wait, not a wait as long again. Out of time before
    /// it could spawn: [`BoundedError::TimedOut`], and nothing spawned.
    pub(in crate::tray) fn around_spawn<T, E>(
        &self,
        wait: Duration,
        spawn: impl FnOnce(Duration) -> Result<T, E>,
    ) -> Result<Result<T, E>, BoundedError> {
        // The watch thread's own setup, waited for before the turn: at login
        // it can take seconds, which no other build should wait out as well.
        let ready = self.item_names(ITEM_NAMES).is_some();
        let deadline = Instant::now() + wait;
        let Some(_turn) = SPAWNING.take(deadline) else {
            return Err(BoundedError::TimedOut(wait));
        };
        let left = || deadline.saturating_duration_since(Instant::now());
        // A thread that did not answer then will not now.
        let before = if ready { self.item_names(left()) } else { None };
        let left = left();
        if left.is_zero() {
            return Err(BoundedError::TimedOut(wait));
        }
        let spawned = match spawn(left) {
            Ok(spawned) => spawned,
            Err(e) => return Ok(Err(e)),
        };
        // No list before: one after cannot help, so it is not waited for.
        // The service is up: the list after has a wait of its own.
        let item = before.and_then(|before| Some((before, self.item_names(ITEM_NAMES)?)));
        match item.and_then(|(before, after)| new_item(&before, after)) {
            Some((name, owner)) => self.reach.item(name, owner),
            None => tracing::warn!(
                "tray: cannot tell which of the bus's tray items is this one; \
                 available() stays false"
            ),
        }
        Ok(Ok(spawned))
    }

    /// Whether the icon can be shown now, after a fresh read of the watcher's
    /// list, waited for for a bounded time; `tell` hears of every change
    /// after it. Called once ksni's service is up, and has registered with a
    /// watcher if there was one.
    pub(super) fn tell(&self, tell: impl Fn(bool) + Send + 'static) -> bool {
        let read = self.reach.next_read();
        // A closed channel: the thread has stopped, and said so.
        let _ = self.asks.send(Ask::Read(read));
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
    }
}

/// Follow the names, read the watcher's list when it may have changed, and
/// answer what `asked` brings, until the connection ends.
async fn follow(
    reach: &Arc<Reach>,
    mut asked: tokio::sync::mpsc::UnboundedReceiver<Ask>,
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
                if name == WATCHER {
                    reach.watcher((!new.is_empty()).then_some(new));
                    read(reach, &conn, reach.next_read());
                } else if is_host(&name) {
                    reach.host(name, !new.is_empty());
                } else if new.is_empty() && is_item_of(&name, pid) {
                    reach.item_lost(&name);
                }
            }
            signal = said.next() => {
                if signal.is_none() { break }
                read(reach, &conn, reach.next_read());
            }
            Some(ask) = asked.recv() => match ask {
                Ask::Read(number) => read(reach, &conn, number),
                // Answered in turn: the build waits for it.
                Ask::ItemNames(reply) => {
                    if let Some(names) = item_names(&bus, pid).await {
                        let _ = reply.send(names);
                    }
                }
            },
        }
    }
    Ok(())
}

/// This process's item names on the bus, each with its owner; `None` if the
/// bus could not say.
async fn item_names(bus: &DBusProxy<'_>, pid: u32) -> Option<ItemNames> {
    let mut names = Vec::new();
    for name in bus.list_names().await.ok()? {
        if is_item_of(name.as_str(), pid) {
            // An error: it lost its owner since; not a name to learn.
            if let Ok(owner) = bus.get_name_owner(name.inner().clone()).await {
                names.push((name.to_string(), owner.to_string()));
            }
        }
    }
    Some(names)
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
