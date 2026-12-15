//! What [`Reach`] makes of what the bus says. The bus itself is in
//! `tray::tests::availability`.

use super::*;

fn watched(needs_host: bool) -> (Reach, Arc<Mutex<Vec<bool>>>) {
    let reach = Reach::new(needs_host, Claims::default());
    let told = Arc::new(Mutex::new(Vec::new()));
    let theirs = Arc::clone(&told);
    reach.lock().tell = Some(Box::new(move |a| theirs.lock().unwrap().push(a)));
    (reach, told)
}

const PANEL: &str = "org.kde.StatusNotifierHost-42";
const NAME: &str = "org.kde.StatusNotifierItem-9-1";

/// The item, taken by `:1.3`.
fn exported(reach: &Reach) {
    reach.item(NAME.into(), Some(":1.3".into()));
}

/// The watcher `:1.7` lists `items`.
fn lists(reach: &Reach, items: &[&str]) {
    let read = reach.next_read();
    reach.listed(":1.7", read, items.iter().map(|i| i.to_string()).collect());
}

/// A watcher that is there and has taken the item.
fn up(reach: &Reach) {
    reach.watcher(Some(":1.7".into()));
    lists(reach, &[&format!("{NAME}/StatusNotifierItem")]);
}

#[test]
fn only_the_tray_s_own_names_count() {
    assert!(is_host(PANEL) && is_host(HOST));
    assert!(!is_host("org.kde.StatusNotifierHostess"));
    assert!(is_plasma("KDE") && is_plasma("ubuntu:kde"));
    assert!(!is_plasma("GNOME") && !is_plasma("") && !is_plasma("KDEish"));
    assert!(is_item_of(NAME, 9) && is_item_of("org.kde.StatusNotifierItem-9-12", 9));
    assert!(!is_item_of(NAME, 1) && !is_item_of("org.kde.StatusNotifierItem-90-1", 9));
    assert!(!is_item_of("org.kde.StatusNotifierItem-9-", 9));
    assert!(!is_item_of("org.kde.StatusNotifierItem-9-x", 9));
    assert!(!is_item_of("org.kde.StatusNotifierItemX-9-1", 9));
}

/// KDE lists the name the item gave, GNOME the connection that has it; each
/// with the path after it.
#[test]
fn an_entry_is_the_item_by_either_name() {
    let item = Item {
        name: NAME.into(),
        owner: ":1.3".into(),
        gone: false,
    };
    assert!(item.is(&format!("{NAME}/StatusNotifierItem")));
    assert!(item.is(":1.3/org/ayatana/NotificationItem/x"));
    assert!(item.is(NAME));
    assert!(!item.is("org.kde.StatusNotifierItem-9-2/StatusNotifierItem"));
    assert!(!item.is(":1.30/StatusNotifierItem"));
    assert!(!item.is("/StatusNotifierItem"));
    assert!(!item.is(""));
}

/// Issue #3119: a watcher counts once it has listed the item, not when it
/// has the name, nor when it answers without it.
#[test]
fn a_watcher_counts_once_it_lists_the_item() {
    let (reach, told) = watched(false);
    exported(&reach);
    reach.watcher(Some(":1.7".into()));
    assert!(!reach.lock().reading.read, "the build waits for the answer");
    lists(
        &reach,
        &["org.kde.StatusNotifierItem-9-2/StatusNotifierItem"],
    );
    assert!(reach.lock().reading.read, "an answer");
    assert!(told.lock().unwrap().is_empty(), "another tray's item");
    lists(&reach, &[&format!("{NAME}/StatusNotifierItem")]);
    assert_eq!(*told.lock().unwrap(), [true]);
    lists(&reach, &[]);
    assert_eq!(*told.lock().unwrap(), [true, false], "the item went");
}

/// A read that finishes after a newer one, or that the watcher before this
/// one answers, says nothing.
#[test]
fn a_stale_list_is_dropped() {
    let (reach, told) = watched(false);
    exported(&reach);
    reach.watcher(Some(":1.7".into()));
    let (older, newer) = (reach.next_read(), reach.next_read());
    reach.listed(":1.7", newer, vec![NAME.into()]);
    reach.listed(":1.7", older, Vec::new());
    assert_eq!(*told.lock().unwrap(), [true]);
    reach.watcher(Some(":1.8".into()));
    let read = reach.next_read();
    reach.listed(":1.7", read, vec![NAME.into()]);
    assert_eq!(*told.lock().unwrap(), [true, false], "not the watcher now");
}

/// A name another tray has claimed is not this one's, and is free again
/// once that tray has gone.
#[test]
fn an_item_is_one_tray_s() {
    let claims = Claims::default();
    let first = Reach::new(false, Arc::clone(&claims));
    let second = Reach::new(false, Arc::clone(&claims));
    first.item(NAME.into(), Some(":1.3".into()));
    second.item(NAME.into(), Some(":1.3".into()));
    assert!(second.item_unknown(), "the first tray's name");
    first.release();
    second.item(NAME.into(), Some(":1.3".into()));
    assert!(!second.item_unknown());
}

/// The bus was slower than the watch's wait: ksni took the item's name
/// before the watch listened. The build's read finds it among the names
/// the bus has: the newest of this process's that no tray has claimed.
#[test]
fn an_item_named_before_the_watch_listened_is_found() {
    let bus = rinch_core::test_dbus::PrivateBus::start("find-item");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let conn = zbus::connection::Builder::address(bus.address())
            .unwrap()
            .build()
            .await
            .unwrap();
        for name in [
            "org.kde.StatusNotifierItem-9-3",
            "org.kde.StatusNotifierItem-9-5",
            "org.kde.StatusNotifierItem-9-x",
            "org.kde.StatusNotifierItem-90-7",
        ] {
            conn.request_name(name).await.unwrap();
        }
        let owner = conn.unique_name().unwrap().to_string();
        let proxy = DBusProxy::new(&conn).await.unwrap();

        let claims = Claims::default();
        let reach = Reach::new(false, Arc::clone(&claims));
        find_item(&reach, &proxy, 9).await;
        let item = reach.lock().reading.item.take().unwrap();
        assert_eq!(
            (item.name.as_str(), item.owner.as_str()),
            ("org.kde.StatusNotifierItem-9-5", owner.as_str())
        );

        let reach = Reach::new(false, Arc::clone(&claims));
        find_item(&reach, &proxy, 9).await;
        let item = reach.lock().reading.item.take().unwrap();
        assert_eq!(item.name, "org.kde.StatusNotifierItem-9-3", "-5 is claimed");

        let reach = Reach::new(false, claims);
        find_item(&reach, &proxy, 9).await;
        assert!(reach.item_unknown(), "every one is claimed");
    });
}

/// The first item name of the process is the tray's; its service going is
/// the item going.
#[test]
fn the_item_is_the_first_name_and_goes_with_it() {
    let (reach, told) = watched(false);
    exported(&reach);
    reach.item("org.kde.StatusNotifierItem-9-2".into(), Some(":1.4".into()));
    assert_eq!(reach.lock().reading.item.as_ref().unwrap().name, NAME);
    up(&reach);
    reach.item("org.kde.StatusNotifierItem-9-2".into(), None);
    assert_eq!(*told.lock().unwrap(), [true], "another tray's service");
    reach.item(NAME.into(), None);
    assert_eq!(*told.lock().unwrap(), [true, false]);
}

#[test]
fn no_watcher_is_a_reading() {
    let (reach, told) = watched(false);
    reach.watcher(None);
    assert!(reach.lock().reading.read && told.lock().unwrap().is_empty());
    assert!(reach.lock().reading.settled(1), "nothing to wait for");
}

/// A build waits for its own read, and for the item's name.
#[test]
fn a_build_waits_for_its_read() {
    let (reach, _) = watched(false);
    reach.watcher(Some(":1.7".into()));
    let (earlier, mine) = (reach.next_read(), reach.next_read());
    reach.listed(":1.7", earlier, Vec::new());
    assert!(!reach.lock().reading.settled(mine), "an earlier read");
    reach.listed(":1.7", mine, Vec::new());
    assert!(!reach.lock().reading.settled(mine), "the item is not known");
    exported(&reach);
    assert!(reach.lock().reading.settled(mine));
}

/// Off Plasma the watcher is the panel: GNOME's owns no host name.
#[test]
fn off_plasma_a_watcher_is_enough() {
    let (reach, told) = watched(false);
    exported(&reach);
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
    exported(&reach);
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
