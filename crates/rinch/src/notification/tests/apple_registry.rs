//! The macOS category registry (#3307 review): writes go one at a time, and
//! no notification is added under a category the center does not have yet.

use crate::notification::backend::apple_actions::{MAX_CATEGORIES, Registry, Step, category_id};

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn ids(set: &[(String, Vec<String>)]) -> Vec<String> {
    set.iter().map(|(c, _)| c.clone()).collect()
}

#[test]
fn the_same_buttons_back_to_back_wait_for_the_first_write() {
    let mut reg = Registry::default();
    let call = labels(&["Not now", "Join"]);
    let Step::Write(set) = reg.request(1, &call) else {
        panic!("the first show writes")
    };
    assert_eq!(ids(&set), vec![category_id(&call)]);
    // The second show arrives before the center has the category: it must
    // not be added yet, or it shows without buttons.
    assert_eq!(reg.request(2, &call), Step::Queued);
    let (ready, next) = reg.written(&set);
    assert_eq!(ready, vec![1, 2]);
    assert_eq!(next, None);
    // Written and idle: the next one goes straight in.
    assert_eq!(reg.request(3, &call), Step::AddNow(3));
}

#[test]
fn racing_shows_with_different_buttons_never_write_over_each_other() {
    let mut reg = Registry::default();
    let a = labels(&["Join"]);
    let b = labels(&["Reply", "Mute"]);
    let Step::Write(first) = reg.request("a", &a) else {
        panic!()
    };
    // B asks while A's write is in flight: it is not written alongside, so
    // A's later write cannot drop it.
    assert_eq!(reg.request("b", &b), Step::Queued);
    let (ready, next) = reg.written(&first);
    assert_eq!(ready, vec!["a"]);
    let next = next.expect("B's category still has to be written");
    assert_eq!(ids(&next), vec![category_id(&a), category_id(&b)]);
    let (ready, next) = reg.written(&next);
    assert_eq!(ready, vec!["b"]);
    assert_eq!(next, None);
    assert_eq!(reg.request("a2", &a), Step::AddNow("a2"));
    assert_eq!(reg.request("b2", &b), Step::AddNow("b2"));
}

#[test]
fn a_known_category_asked_for_during_a_write_waits_for_it() {
    let mut reg = Registry::default();
    let a = labels(&["Join"]);
    let b = labels(&["Mute"]);
    let Step::Write(set) = reg.request(1, &a) else {
        panic!()
    };
    reg.written(&set);
    let Step::Write(set) = reg.request(2, &b) else {
        panic!()
    };
    // A is written already, but a write is in flight: the center is between
    // sets, so A's next notification waits for it too.
    assert_eq!(reg.request(3, &a), Step::Queued);
    let (ready, next) = reg.written(&set);
    assert_eq!(ready, vec![2, 3]);
    assert_eq!(next, None);
}

#[test]
fn categories_are_bounded_least_recently_used_first() {
    let mut reg: Registry<usize> = Registry::default();
    let first = labels(&["Join"]);
    let Step::Write(set) = reg.request(0, &first) else {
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
        if let Step::Write(set) = reg.request(i, &l) {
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
