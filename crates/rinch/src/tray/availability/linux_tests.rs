//! What [`Reach`] makes of what the bus says. The bus itself is in
//! `tray::tests::availability`.

use super::*;

fn watched(needs_host: bool) -> (Reach, Arc<Mutex<Vec<bool>>>) {
    let reach = Reach::new(needs_host);
    let told = Arc::new(Mutex::new(Vec::new()));
    let theirs = Arc::clone(&told);
    reach.lock().tell = Some(Box::new(move |a| theirs.lock().unwrap().push(a)));
    (reach, told)
}

const PANEL: &str = "org.kde.StatusNotifierHost-42";
const NAME: &str = "org.kde.StatusNotifierItem-9-1";

/// The item, taken by `:1.3`.
fn exported(reach: &Reach) {
    reach.item(NAME.into(), ":1.3".into());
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

/// The item is the one name the spawn added to this process's; none or
/// several is no item.
#[test]
fn the_item_is_the_name_the_spawn_added() {
    let names = |list: &[&str]| -> ItemNames {
        list.iter()
            .map(|n| (n.to_string(), format!(":{n}")))
            .collect()
    };
    let before = names(&["a"]);
    assert_eq!(
        new_item(&before, names(&["a", "b"])),
        Some(("b".into(), ":b".into()))
    );
    assert_eq!(new_item(&before, names(&["b"])).unwrap().0, "b", "a went");
    assert_eq!(new_item(&before, names(&["a"])), None, "nothing new");
    assert_eq!(new_item(&before, names(&["a", "b", "c"])), None, "two new");
    assert_eq!(new_item(&names(&[]), names(&["b"])).unwrap().0, "b");
}

/// The tray's item name losing its owner is the service going; another
/// item's is nothing to it.
#[test]
fn the_item_goes_with_its_name() {
    let (reach, told) = watched(false);
    exported(&reach);
    up(&reach);
    reach.item_lost("org.kde.StatusNotifierItem-9-2");
    assert_eq!(*told.lock().unwrap(), [true], "another tray's service");
    reach.item_lost(NAME);
    assert_eq!(*told.lock().unwrap(), [true, false]);
}

/// Unknown, the item never counts.
#[test]
fn an_unknown_item_is_no_tray() {
    let (reach, told) = watched(false);
    up(&reach);
    assert!(reach.lock().reading.read && told.lock().unwrap().is_empty());
}

#[test]
fn no_watcher_is_a_reading() {
    let (reach, told) = watched(false);
    reach.watcher(None);
    assert!(reach.lock().reading.read && told.lock().unwrap().is_empty());
    assert!(reach.lock().reading.settled(1), "nothing to wait for");
}

/// A build waits for its own read, or a newer one.
#[test]
fn a_build_waits_for_its_read() {
    let (reach, _) = watched(false);
    reach.watcher(Some(":1.7".into()));
    let (earlier, mine) = (reach.next_read(), reach.next_read());
    reach.listed(":1.7", earlier, Vec::new());
    assert!(!reach.lock().reading.settled(mine), "an earlier read");
    reach.listed(":1.7", mine, Vec::new());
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
