//! [`Ids`] with plain numbers for bus positions.

use super::*;

type TestIds = Ids<u64>;

const UNKNOWN: Event = Event::Dismissed(DismissReason::Unknown);

#[test]
fn a_reused_id_from_the_same_server_ends_the_old_mapping() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    assert_eq!(ids.insert(":1.5", 41, 7, 1, &mut stale), None);
    assert_eq!(ids.insert(":1.5", 41, 8, 2, &mut stale), None);
    assert_eq!(stale, vec![7]);
    assert_eq!(ids.by_local.get(&7), None, "close(7) must not reach 8's id");
    assert_eq!(ids.take(":1.5", 41, Event::Clicked), Some(8));
}

#[test]
fn a_signal_from_another_owner_is_not_ours() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    ids.insert(":1.5", 41, 7, 1, &mut stale);
    assert_eq!(ids.take(":1.9", 41, Event::Clicked), None);
    assert_eq!(ids.take(":1.5", 41, Event::Clicked), Some(7));
}

#[test]
fn a_departure_ends_that_servers_notifications_only() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    ids.insert(":1.5", 41, 7, 1, &mut stale);
    ids.insert(":1.5", 42, 8, 2, &mut stale);
    ids.insert(":1.9", 41, 9, 3, &mut stale);
    let mut gone = ids.owner_left(":1.5", 4);
    gone.sort();
    assert_eq!(gone, vec![7, 8]);
    assert_eq!(ids.owner_left(":1.9", 5), vec![9]);
    assert!(ids.by_local.is_empty() && ids.by_server.is_empty());
}

/// A token whose click never came, from a server that has since gone,
/// can never be taken (signals are matched on the sender), so its
/// departure drops it rather than leaving it until the cap evicts it (#3626).
#[test]
fn a_departure_drops_that_servers_unclaimed_tokens_3626() {
    let mut ids = TestIds::default();
    ids.tokens.insert(":1.5", 41, "old".into());
    ids.tokens.insert(":1.9", 41, "new".into());
    ids.owner_left(":1.5", 1);
    assert_eq!(ids.tokens.len(), 1, "only the new owner's token stays");
    assert_eq!(ids.tokens.take(":1.9", 41).as_deref(), Some("new"));
    ids.tokens.insert(":1.9", 42, "t".into());
    ids.owner_left(":1.9", 2);
    assert_eq!(ids.tokens.len(), 0, "its server left: none stay");
}

/// #3635, the interleaving forced: the restarted server `:1.9` has sent a
/// token, a close of a notification whose `Notify` reply is not read yet, and
/// answered a `Notify`, and all of it is recorded before the old server's
/// departure is handled (the bus task and the command loop are two actors).
/// The departure must leave all of it. It used to be handled as "the name now
/// belongs to nobody", which ended every server's state, the new one's too:
/// a click without its token, a close never reported, a live notification
/// reported dismissed.
#[test]
fn the_old_servers_departure_leaves_a_restarted_servers_state_3635() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    // The old server's notification.
    assert_eq!(ids.insert(":1.5", 41, 7, 1, &mut stale), None);
    // The restarted server's, recorded first.
    ids.tokens.insert(":1.9", 41, "tok".into());
    let closed = Event::Dismissed(DismissReason::Dismissed);
    assert_eq!(ids.take(":1.9", 42, closed.clone()), None, "kept as early");
    assert_eq!(ids.insert(":1.9", 43, 9, 6, &mut stale), None);
    // The old server's departure (bus position 3), handled last.
    assert_eq!(ids.owner_left(":1.5", 3), vec![7]);
    assert_eq!(ids.tokens.take(":1.9", 41).as_deref(), Some("tok"));
    assert_eq!(
        ids.insert(":1.9", 42, 8, 5, &mut stale),
        Some(closed),
        "the early close is still answered"
    );
    assert_eq!(ids.take(":1.9", 43, Event::Clicked), Some(9));
    assert!(stale.is_empty());
}

/// The other order between the two actors: the departure is handled before
/// a `Notify` reply its server sent before leaving is recorded. That
/// notification went with its server, so it is answered at once instead of
/// staying mapped to a name that will never signal again.
#[test]
fn a_reply_recorded_after_its_servers_departure_is_ended_3635() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    assert_eq!(ids.owner_left(":1.5", 10), Vec::<u64>::new());
    assert_eq!(ids.insert(":1.5", 41, 7, 9, &mut stale), Some(UNKNOWN));
    assert!(ids.by_local.is_empty() && ids.by_server.is_empty());
    // A reply from after the same name took the service back is live, and
    // its next departure ends it.
    assert_eq!(ids.insert(":1.5", 42, 8, 12, &mut stale), None);
    assert_eq!(ids.owner_left(":1.5", 15), vec![8]);
}

#[test]
fn a_departure_does_not_end_what_its_server_issued_after_it() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    // Recorded before the (earlier) departure is handled.
    ids.insert(":1.5", 41, 7, 12, &mut stale);
    assert_eq!(ids.owner_left(":1.5", 10), Vec::<u64>::new());
    assert_eq!(ids.take(":1.5", 41, Event::Clicked), Some(7));
}

#[test]
fn departures_are_bounded() {
    let mut ids = TestIds::default();
    for i in 0..(DEPARTED_CAP as u64 + 4) {
        ids.owner_left(&format!(":1.{i}"), i);
    }
    assert_eq!(ids.departed.len(), DEPARTED_CAP);
    ids.owner_left(":1.20", 30);
    ids.owner_left(":1.20", 25);
    let left = ids.departed.iter().find(|(n, _)| n == ":1.20").unwrap().1;
    assert_eq!(left, 30, "the latest departure is kept");
}

#[test]
fn end_forgets_one_mapping() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    ids.insert(":1.5", 41, 7, 1, &mut stale);
    ids.insert(":1.5", 42, 8, 2, &mut stale);
    assert!(ids.end(7));
    assert!(!ids.end(7));
    assert_eq!(ids.take(":1.5", 41, Event::Clicked), None);
    assert_eq!(ids.take(":1.5", 42, Event::Clicked), Some(8));
}

/// A server answers `Notify` (bus position 5), is clicked (6) and leaves (7);
/// the bus task reads the click and the departure before the command loop
/// records the reply. The click is what the app gets, not a dismissal.
#[test]
fn a_click_read_before_its_reply_outlives_the_servers_departure_3635() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    assert_eq!(ids.take(":1.5", 41, Event::Clicked), None);
    assert_eq!(ids.owner_left(":1.5", 7), Vec::<u64>::new());
    assert_eq!(
        ids.insert(":1.5", 41, 7, 5, &mut stale),
        Some(Event::Clicked)
    );
}

/// A new connection starts from nothing: on a restarted bus, positions count
/// from 0 again and the first client gets the unique name an old one had, so
/// a departure kept from the last connection would end a live notification.
#[test]
fn a_reset_forgets_the_last_connections_departures_and_mappings() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    ids.insert(":1.3", 41, 7, 150, &mut stale);
    ids.tokens.insert(":1.3", 41, "t".into());
    assert_eq!(ids.take(":1.3", 42, Event::Clicked), None);
    ids.owner_left(":1.4", 200);
    assert_eq!(ids.reset(), vec![7]);
    assert_eq!(ids.tokens.len(), 0);
    // The new bus's server is `:1.4` again, answering at position 5.
    assert_eq!(ids.insert(":1.4", 41, 8, 5, &mut stale), None);
    assert_eq!(ids.insert(":1.3", 42, 9, 6, &mut stale), None, "no early");
    assert!(stale.is_empty());
}

/// The connection is lost once the bus task has handled all it delivered
/// (#3645): every mapping ends, its tokens go, and a reply recorded later
/// (its `Notify` answered just before the bus died) is ended at once rather
/// than left mapped until the next connection. A click the bus delivered
/// before that reply was recorded is still the click.
#[test]
fn a_lost_connection_ends_its_mappings_and_later_replies_3645() {
    let mut ids = TestIds::default();
    let mut stale = Vec::new();
    ids.insert(":1.5", 41, 7, 1, &mut stale);
    ids.insert(":1.9", 41, 8, 2, &mut stale);
    ids.tokens.insert(":1.5", 42, "t".into());
    assert_eq!(ids.take(":1.5", 43, Event::Clicked), None, "kept as early");
    let mut gone = ids.lost();
    gone.sort();
    assert_eq!(gone, vec![7, 8]);
    assert!(ids.by_local.is_empty() && ids.by_server.is_empty());
    assert_eq!(ids.tokens.len(), 0);
    assert_eq!(ids.insert(":1.5", 44, 9, 3, &mut stale), Some(UNKNOWN));
    assert!(ids.by_local.is_empty(), "nothing maps on a lost connection");
    assert_eq!(
        ids.insert(":1.5", 43, 10, 4, &mut stale),
        Some(Event::Clicked)
    );
    // A new connection is live again.
    assert_eq!(ids.reset(), Vec::<u64>::new());
    assert_eq!(ids.insert(":1.5", 41, 11, 1, &mut stale), None);
    assert!(stale.is_empty());
}
