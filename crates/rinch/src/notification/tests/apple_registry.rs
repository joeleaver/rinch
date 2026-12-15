//! The macOS category registry (#3307 review): writes go one at a time, and
//! no notification is added under a category the center does not have yet.

use crate::notification::backend::apple_actions::{
    Category, MAX_CATEGORIES, Registry, Step, category_for,
};

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

/// The category for buttons only.
fn cat(labels: &[String]) -> Category {
    Category::new(labels, false)
}

fn category_id(labels: &[String]) -> String {
    cat(labels).id
}

fn ids(set: &[Category]) -> Vec<String> {
    set.iter().map(|c| c.id.clone()).collect()
}

#[test]
fn the_same_buttons_back_to_back_wait_for_the_first_write() {
    let mut reg = Registry::default();
    let call = labels(&["Not now", "Join"]);
    let Step::Write(set) = reg.request(1, cat(&call)) else {
        panic!("the first show writes")
    };
    assert_eq!(ids(&set), vec![category_id(&call)]);
    // The second show arrives before the center has the category: it must
    // not be added yet, or it shows without buttons.
    assert_eq!(reg.request(2, cat(&call)), Step::Queued);
    let (ready, next) = reg.written(&set);
    assert_eq!(ready, vec![1, 2]);
    assert_eq!(next, None);
    // Written and idle: the next one goes straight in.
    assert_eq!(reg.request(3, cat(&call)), Step::AddNow(3));
}

#[test]
fn racing_shows_with_different_buttons_never_write_over_each_other() {
    let mut reg = Registry::default();
    let a = labels(&["Join"]);
    let b = labels(&["Reply", "Mute"]);
    let Step::Write(first) = reg.request("a", cat(&a)) else {
        panic!()
    };
    // B asks while A's write is in flight: it is not written alongside, so
    // A's later write cannot drop it.
    assert_eq!(reg.request("b", cat(&b)), Step::Queued);
    let (ready, next) = reg.written(&first);
    assert_eq!(ready, vec!["a"]);
    let next = next.expect("B's category still has to be written");
    assert_eq!(ids(&next), vec![category_id(&a), category_id(&b)]);
    let (ready, next) = reg.written(&next);
    assert_eq!(ready, vec!["b"]);
    assert_eq!(next, None);
    assert_eq!(reg.request("a2", cat(&a)), Step::AddNow("a2"));
    assert_eq!(reg.request("b2", cat(&b)), Step::AddNow("b2"));
}

#[test]
fn a_known_category_asked_for_during_a_write_waits_for_it() {
    let mut reg = Registry::default();
    let a = labels(&["Join"]);
    let b = labels(&["Mute"]);
    let Step::Write(set) = reg.request(1, cat(&a)) else {
        panic!()
    };
    reg.written(&set);
    let Step::Write(set) = reg.request(2, cat(&b)) else {
        panic!()
    };
    // A is written already, but a write is in flight: the center is between
    // sets, so A's next notification waits for it too.
    assert_eq!(reg.request(3, cat(&a)), Step::Queued);
    let (ready, next) = reg.written(&set);
    assert_eq!(ready, vec![2, 3]);
    assert_eq!(next, None);
}

#[test]
fn categories_are_bounded_least_recently_used_first() {
    let mut reg: Registry<usize> = Registry::default();
    let first = labels(&["Join"]);
    let Step::Write(set) = reg.request(0, cat(&first)) else {
        panic!()
    };
    reg.written(&set);
    let mut last = Vec::new();
    // `first` plus MAX_CATEGORIES new sets: one past the bound.
    for i in 1..=MAX_CATEGORIES + 1 {
        // `first` used again halfway: it is then not the least recent.
        let l = if i == MAX_CATEGORIES / 2 {
            first.clone()
        } else {
            labels(&[&format!("Reply to {i}")])
        };
        if let Step::Write(set) = reg.request(i, cat(&l)) {
            last = set.clone();
            reg.written(&set);
        }
    }
    assert_eq!(last.len(), MAX_CATEGORIES, "bounded");
    assert!(
        ids(&last).contains(&category_id(&first)),
        "a recently used one stays"
    );
    assert!(
        !ids(&last).contains(&category_id(&labels(&["Reply to 1"]))),
        "the least recently used went"
    );
    assert!(ids(&last).contains(&category_id(&labels(&[&format!(
        "Reply to {}",
        MAX_CATEGORIES + 1
    )]))));
}

#[test]
fn a_notification_closed_while_waiting_is_never_added() {
    // #3377: the app closes a notification while its category is being
    // written; the write's completion must not add it.
    let mut reg = Registry::default();
    let call = labels(&["Join"]);
    let Step::Write(set) = reg.request(1, cat(&call)) else {
        panic!("the first show writes")
    };
    assert_eq!(reg.request(2, cat(&call)), Step::Queued);
    assert!(reg.cancel(|id| *id == 1), "1 was waiting");
    assert!(!reg.cancel(|id| *id == 1), "and is gone");
    let (ready, next) = reg.written(&set);
    assert_eq!(ready, vec![2], "the closed one is not added");
    assert_eq!(next, None);
}

#[test]
fn cancelling_the_only_waiting_notification_still_ends_the_write() {
    let mut reg = Registry::default();
    let a = labels(&["Join"]);
    let Step::Write(set) = reg.request(1, cat(&a)) else {
        panic!()
    };
    reg.cancel(|id| *id == 1);
    let (ready, next) = reg.written(&set);
    assert!(ready.is_empty());
    assert_eq!(next, None, "nothing more to write");
    // Idle again: the category is written, so the next one goes straight in.
    assert_eq!(reg.request(2, cat(&a)), Step::AddNow(2));
}

#[test]
fn a_cancelled_notification_no_longer_holds_its_category() {
    // Eviction never drops a category a waiting notification needs; once the
    // notification is closed, nothing needs it.
    let mut reg: Registry<usize> = Registry::default();
    let held = labels(&["Held"]);
    let Step::Write(_) = reg.request(0, cat(&held)) else {
        panic!()
    };
    reg.cancel(|id| *id == 0);
    let mut queued = Vec::new();
    for i in 1..=MAX_CATEGORIES {
        assert_eq!(
            reg.request(i, cat(&labels(&[&format!("Reply to {i}")]))),
            Step::Queued
        );
        queued.push(i);
    }
    // The write in flight completes; the next set no longer carries `Held`.
    let (_, next) = reg.written(&[]);
    let next = next.expect("the queued ones still need their categories");
    assert_eq!(next.len(), MAX_CATEGORIES);
    assert!(!ids(&next).contains(&category_id(&held)));
    let (ready, _) = reg.written(&next);
    assert_eq!(ready, queued);
}

#[test]
fn a_dismiss_listener_gets_the_dismiss_option() {
    // #3374: macOS reports a user's dismissal only under a category with
    // `UNNotificationCategoryOptionCustomDismissAction`.
    assert_eq!(category_for(&[], false), None, "nothing to register");
    let plain = category_for(&[], true).expect("a category for the dismissal alone");
    assert!(plain.custom_dismiss);
    assert!(plain.labels.is_empty());
    let join = labels(&["Join"]);
    let buttons = category_for(&join, false).unwrap();
    assert!(!buttons.custom_dismiss);
    assert_eq!(buttons.labels, join);
    let both = category_for(&join, true).unwrap();
    assert!(both.custom_dismiss);
    assert_eq!(both.labels, join);
    // Each is its own category, so one never gives another its option.
    assert_ne!(both.id, buttons.id);
    assert_ne!(plain.id, buttons.id);
    assert_ne!(plain.id, category_for(&labels(&[""]), false).unwrap().id);
    assert_ne!(
        plain.id,
        category_for(&labels(&["dismiss"]), false).unwrap().id
    );
}

#[test]
fn categories_with_and_without_the_dismiss_option_are_written_apart() {
    let mut reg = Registry::default();
    let join = labels(&["Join"]);
    let Step::Write(set) = reg.request(1, Category::new(&join, false)) else {
        panic!()
    };
    reg.written(&set);
    // The same buttons with a dismiss listener need the other category.
    let Step::Write(set) = reg.request(2, Category::new(&join, true)) else {
        panic!("the dismiss variant is not written yet")
    };
    assert_eq!(set.len(), 2);
    assert_eq!(set.iter().filter(|c| c.custom_dismiss).count(), 1);
    let (ready, next) = reg.written(&set);
    assert_eq!(ready, vec![2]);
    assert_eq!(next, None);
    assert_eq!(reg.request(3, Category::new(&join, false)), Step::AddNow(3));
    assert_eq!(reg.request(4, Category::new(&join, true)), Step::AddNow(4));
}
