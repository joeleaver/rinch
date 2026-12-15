//! Action buttons and capability queries (#3307): the main-thread half over
//! the fake backend, and the platform-neutral naming of each backend.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rinch_core::reactive::{Scope, Signal};

use super::{counter, fake, request};
use crate::notification::*;

#[test]
fn an_action_runs_its_own_callback_and_ends_the_notification() {
    let backend = fake();
    let (clicks, on_click) = counter();
    let (not_now, on_not_now) = counter();
    let (joins, on_join) = counter();
    let dismissed = Rc::new(Cell::new(false));
    let d = dismissed.clone();
    let before = registered_count();
    let h = show_with(
        Ok(backend),
        Notification::new("Bob started a call")
            .body("standup · Rust Audio")
            .action("not-now", "Not now", on_not_now)
            .action("join", "Join", on_join)
            .on_click(on_click)
            .on_dismiss(move |_| d.set(true)),
    )
    .unwrap();
    let shown = backend.shown.lock().unwrap().clone();
    assert_eq!(shown[0].actions, vec!["Not now".to_string(), "Join".into()]);
    assert!(shown[0].wants_click);

    // Index 1, off the fixed point where index and "the first" agree.
    deliver(h.id(), Event::Action(1));
    assert_eq!((joins.get(), not_now.get(), clicks.get()), (1, 0, 0));
    // What a Linux server reports after an action is not a dismissal, and a
    // second press finds nothing.
    deliver(h.id(), Event::Dismissed(DismissReason::Dismissed));
    deliver(h.id(), Event::Action(0));
    deliver(h.id(), Event::Clicked);
    assert!(!dismissed.get(), "an action ends the notification");
    assert_eq!((joins.get(), not_now.get(), clicks.get()), (1, 0, 0));
    assert_eq!(registered_count(), before);
}

#[test]
fn the_first_action_is_index_zero() {
    let backend = fake();
    let (first, on_first) = counter();
    let (second, on_second) = counter();
    let h = show_with(
        Ok(backend),
        Notification::new("t")
            .action("a", "A", on_first)
            .action("b", "B", on_second),
    )
    .unwrap();
    deliver(h.id(), Event::Action(0));
    assert_eq!((first.get(), second.get()), (1, 0));
}

#[test]
fn a_repeated_id_replaces_that_button_in_place() {
    let backend = fake();
    let (old, on_old) = counter();
    let (new, on_new) = counter();
    let (other, on_other) = counter();
    let n = Notification::new("t")
        .action("join", "Join", on_old)
        .action("later", "Later", on_other)
        .action("join", "Join now", on_new);
    assert!(format!("{n:?}").contains(r#"[("join", "Join now"), ("later", "Later")]"#));
    let h = show_with(Ok(backend), n).unwrap();
    assert_eq!(
        backend.shown.lock().unwrap()[0].actions,
        vec!["Join now".to_string(), "Later".into()]
    );
    deliver(h.id(), Event::Action(0));
    assert_eq!((old.get(), new.get(), other.get()), (0, 1, 0));
}

#[test]
fn a_notification_with_only_actions_keeps_them() {
    let backend = fake();
    let (joins, on_join) = counter();
    let before = registered_count();
    let h = show_with(
        Ok(backend),
        Notification::new("t").action("join", "Join", on_join),
    )
    .unwrap();
    assert!(
        !backend.shown.lock().unwrap()[0].wants_click,
        "no on_click, no default action"
    );
    assert!(
        !backend.shown.lock().unwrap()[0].wants_dismiss,
        "no on_dismiss, no dismiss category"
    );
    assert_eq!(registered_count(), before + 1);
    deliver(h.id(), Event::Action(0));
    assert_eq!(joins.get(), 1);
}

#[test]
fn an_index_past_the_buttons_runs_nothing_and_ends_the_notification() {
    let backend = fake();
    let (joins, on_join) = counter();
    let (clicks, on_click) = counter();
    let before = registered_count();
    let h = show_with(
        Ok(backend),
        Notification::new("t")
            .action("join", "Join", on_join)
            .on_click(on_click),
    )
    .unwrap();
    deliver(h.id(), Event::Action(3));
    assert_eq!((joins.get(), clicks.get()), (0, 0));
    assert_eq!(registered_count(), before);
}

#[test]
fn an_action_set_during_a_render_stops_with_its_component() {
    let backend = fake();
    let (joins, on_join) = counter();
    let scope = Scope::new();
    let n = scope.run(|| Notification::new("owned").action("join", "Join", on_join));
    let h = show_with(Ok(backend), n).unwrap();
    scope.dispose();
    deliver(h.id(), Event::Action(0));
    assert_eq!(joins.get(), 0, "a disposed component's action must not run");
}

#[test]
fn a_live_action_beside_dead_callbacks_is_not_pruned() {
    let backend = fake();
    let (joins, on_join) = counter();
    let scope = Scope::new();
    // on_click owned by a component that goes away; the action is ownerless.
    let n = scope.run(|| Notification::new("t").on_click(|| {}));
    let n = n.action("join", "Join", on_join);
    let h = show_with(Ok(backend), n).unwrap();
    scope.dispose();
    // The next show prunes dead entries; this one must survive it.
    show_with(Ok(backend), Notification::new("other")).unwrap();
    deliver(h.id(), Event::Action(0));
    assert_eq!(joins.get(), 1);
}

#[test]
fn an_entry_whose_only_action_is_dead_is_pruned() {
    let backend = fake();
    let scope = Scope::new();
    let n = scope.run(|| Notification::new("t").action("join", "Join", || {}));
    show_with(Ok(backend), n).unwrap();
    let before = registered_count();
    scope.dispose();
    show_with(Ok(backend), Notification::new("other")).unwrap();
    assert_eq!(registered_count(), before - 1);
}

#[test]
fn an_action_runs_in_one_batch_inside_its_owner() {
    let backend = fake();
    let scope = Scope::new();
    let made: Rc<RefCell<Option<Signal<u32>>>> = Rc::new(RefCell::new(None));
    let m = made.clone();
    let n = scope.run(|| {
        Notification::new("owned").action("join", "Join", move || {
            *m.borrow_mut() = Some(Signal::new(7))
        })
    });
    let h = show_with(Ok(backend), n).unwrap();
    deliver(h.id(), Event::Action(0));
    let signal = made.borrow().expect("the action ran");
    scope.dispose();
    assert!(
        !signal.is_alive(),
        "a signal the action made belongs to the action's component"
    );
}

// ── Capability queries ──────────────────────────────────────────────────────

thread_local! {
    /// What the test hop queued for "the main thread".
    static HOPPED: RefCell<Vec<Box<dyn FnOnce() + Send>>> = RefCell::new(Vec::new());
}

fn test_hop(f: Box<dyn FnOnce() + Send>) {
    HOPPED.with(|h| h.borrow_mut().push(f));
}

fn drain() {
    loop {
        let next = HOPPED.with(|h| {
            let mut h = h.borrow_mut();
            (!h.is_empty()).then(|| h.remove(0))
        });
        match next {
            Some(f) => f(),
            None => break,
        }
    }
}

type Got = Rc<RefCell<Vec<Result<Capabilities, NotificationError>>>>;

fn recorder() -> (
    Got,
    impl FnOnce(Result<Capabilities, NotificationError>) + 'static,
) {
    let got: Got = Rc::new(RefCell::new(Vec::new()));
    let g = got.clone();
    (got, move |caps| g.borrow_mut().push(caps))
}

#[test]
fn a_capability_answer_reaches_the_callback_through_the_main_thread_hop() {
    let backend = fake();
    let (got, f) = recorder();
    query_with(Ok(backend), test_hop, f);
    let reply = backend
        .queries
        .lock()
        .unwrap()
        .pop()
        .expect("the backend was asked");
    // `Reply` is `Send`, so a worker can answer; the hop is what brings the
    // answer back to this thread (the test hop queues on this thread).
    reply.send(Ok(Capabilities::with_actions(Some(5))));
    assert!(
        got.borrow().is_empty(),
        "nothing runs until the main thread drains"
    );
    drain();
    assert_eq!(
        *got.borrow(),
        vec![Ok(Capabilities {
            actions: true,
            max_actions: Some(5)
        })]
    );
}

#[test]
fn no_backend_answers_the_error_show_would_give_later_not_inline() {
    let (got, f) = recorder();
    let err = NotificationError::Unsupported("no notification backend for android".into());
    query_with(Err(err.clone()), test_hop, f);
    assert!(
        got.borrow().is_empty(),
        "the answer never comes before the call returns"
    );
    drain();
    assert_eq!(*got.borrow(), vec![Err(err)]);
}

#[test]
fn a_query_asked_during_a_render_stops_with_its_component() {
    let backend = fake();
    let (got, f) = recorder();
    let scope = Scope::new();
    scope.run(|| query_with(Ok(backend), test_hop, f));
    let before = pending_queries();
    scope.dispose();
    let reply = backend.queries.lock().unwrap().pop().unwrap();
    reply.send(Ok(Capabilities::NO_ACTIONS));
    drain();
    assert!(
        got.borrow().is_empty(),
        "a disposed component's query is not answered"
    );
    assert_eq!(pending_queries(), before - 1, "and it is forgotten");
}

#[test]
fn a_reply_the_backend_drops_answers_an_error() {
    let backend = fake();
    let (got, f) = recorder();
    let before = pending_queries();
    query_with(Ok(backend), test_hop, f);
    // The worker died with the query queued.
    drop(backend.queries.lock().unwrap().pop().unwrap());
    drain();
    assert!(matches!(
        got.borrow()[..],
        [Err(NotificationError::Platform(_))]
    ));
    assert_eq!(pending_queries(), before, "nothing is left waiting");
}

#[test]
fn an_empty_label_shows_the_id() {
    let backend = fake();
    show_with(
        Ok(backend),
        Notification::new("t").action("join", "", || {}),
    )
    .unwrap();
    assert_eq!(
        backend.shown.lock().unwrap()[0].actions,
        vec!["join".to_string()]
    );
}

#[test]
fn queries_are_answered_each_to_its_own_callback() {
    let backend = fake();
    let (first, f1) = recorder();
    let (second, f2) = recorder();
    query_with(Ok(backend), test_hop, f1);
    query_with(Ok(backend), test_hop, f2);
    let mut replies = std::mem::take(&mut *backend.queries.lock().unwrap());
    let r2 = replies.pop().unwrap();
    let r1 = replies.pop().unwrap();
    // Answered out of order.
    r2.send(Ok(Capabilities::NO_ACTIONS));
    r1.send(Ok(Capabilities::with_actions(None)));
    drain();
    assert_eq!(*first.borrow(), vec![Ok(Capabilities::with_actions(None))]);
    assert_eq!(*second.borrow(), vec![Ok(Capabilities::NO_ACTIONS)]);
}

// ── Each backend's names for buttons ────────────────────────────────────────

#[test]
fn toast_xml_carries_the_buttons_and_at_most_five() {
    use crate::notification::backend::toast_xml::{activation_event, toast_xml};
    let mut req = request("t", "", None);
    req.actions = vec!["Not & now".into(), "Join".into()];
    assert_eq!(
        toast_xml(&req),
        "<toast launch=\"rinch-body\"><visual><binding template=\"ToastGeneric\"><text>t</text>\
         </binding></visual><actions>\
         <action content=\"Not &amp; now\" arguments=\"rinch-action:0\" activationType=\"foreground\"/>\
         <action content=\"Join\" arguments=\"rinch-action:1\" activationType=\"foreground\"/>\
         </actions></toast>"
    );
    req.actions = (0..7).map(|i| format!("b{i}")).collect();
    let xml = toast_xml(&req);
    assert_eq!(xml.matches("<action ").count(), 5, "{xml}");
    assert!(xml.contains("rinch-action:4") && !xml.contains("rinch-action:5"));

    assert_eq!(activation_event("rinch-action:3"), Event::Action(3));
    assert_eq!(activation_event("rinch-body"), Event::Clicked);
    assert_eq!(activation_event(""), Event::Clicked);
    // Past the toast's limit, or not a number: not a button rinch made.
    assert_eq!(activation_event("rinch-action:5"), Event::Clicked);
    assert_eq!(activation_event("rinch-action:+1"), Event::Clicked);
    assert_eq!(activation_event("rinch-action:"), Event::Clicked);
}

#[test]
fn macos_names_buttons_and_categories_without_collisions() {
    use crate::notification::backend::apple_actions::{
        CATEGORY_PREFIX, action_event, action_identifier, category_id,
    };
    assert_eq!(action_identifier(2), "rinch-action-2");
    assert_eq!(action_event("rinch-action-2"), Some(Event::Action(2)));
    assert_eq!(action_event("rinch-action-"), None);
    assert_eq!(action_event("rinch-action--1"), None);
    assert_eq!(action_event("rinch-action-01"), None);
    assert_eq!(action_event("join"), None);
    let one = category_id(&["a;1:b".into()], false);
    let two = category_id(&["a".into(), "b".into()], false);
    assert_ne!(one, two, "two label sets never share a category");
    assert_eq!(two, format!("{CATEGORY_PREFIX}1:a;1:b;"));
    assert_eq!(
        category_id(&["a".into(), "b".into()], false),
        two,
        "same set, same category"
    );
    // The dismiss option (#3374) is its own category, and no label set
    // reads like it.
    assert_eq!(
        category_id(&["a".into()], true),
        format!("{CATEGORY_PREFIX}dismiss;1:a;")
    );
    assert_ne!(
        category_id(&[], true),
        category_id(&["dismiss".into()], false)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn freedesktop_keys_never_collide_with_default() {
    use crate::notification::backend::freedesktop::{
        action_event, action_key, capabilities_from, notify_actions,
    };
    let mut req = request("t", "", None);
    req.actions = vec!["Not now".into(), "Join".into()];
    assert_eq!(
        notify_actions(&req),
        [
            "default",
            "Open",
            "rinch-action-0",
            "Not now",
            "rinch-action-1",
            "Join"
        ]
    );
    req.wants_click = false;
    assert_eq!(
        notify_actions(&req),
        ["rinch-action-0", "Not now", "rinch-action-1", "Join"]
    );
    assert_eq!(action_key(1), "rinch-action-1");
    assert_eq!(action_event("default"), Some(Event::Clicked));
    assert_eq!(action_event("rinch-action-1"), Some(Event::Action(1)));
    for foreign in [
        "join",
        "rinch-action-01",
        "rinch-action-",
        "rinch-action-+1",
        "reply",
    ] {
        assert_eq!(action_event(foreign), None, "{foreign}");
    }
    assert_eq!(
        capabilities_from(&["body".into(), "actions".into()]),
        Capabilities::with_actions(None)
    );
    assert_eq!(
        capabilities_from(&["body".into(), "action-icons".into()]),
        Capabilities::NO_ACTIONS,
        "`action-icons` is not `actions`"
    );
}

/// Which callback ran, and the token it saw.
type Seen = Rc<RefCell<Vec<(&'static str, Option<String>)>>>;

/// Issue #3115: a click or an action that came with an activation token runs
/// its callback with the token as the input's, and only while it runs: a
/// `show_current_window` in it raises the window with the token.
#[test]
fn a_click_with_a_token_runs_its_callback_with_the_token_3115() {
    use crate::input_token::input_activation_token;
    let backend = fake();
    let seen: Seen = Rc::default();
    let (c, a) = (seen.clone(), seen.clone());
    let notify = |n: Notification| show_with(Ok(backend), n).unwrap();
    let clicked = notify(
        Notification::new("t")
            .on_click(move || c.borrow_mut().push(("click", input_activation_token()))),
    );
    let pressed = notify(Notification::new("u").action("a", "A", || {}).action(
        "b",
        "B",
        move || a.borrow_mut().push(("b", input_activation_token())),
    ));
    let activated = |token: &str, event| Event::Activated {
        token: token.into(),
        event: Box::new(event),
    };
    deliver(clicked.id(), activated("kwin-5", Event::Clicked));
    deliver(pressed.id(), activated("kwin-6", Event::Action(1)));
    assert_eq!(
        *seen.borrow(),
        [
            ("click", Some("kwin-5".into())),
            ("b", Some("kwin-6".into()))
        ]
    );
    assert_eq!(input_activation_token(), None, "not after the callback");
}
