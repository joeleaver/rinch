use super::*;
use rinch_core::Signal;
use rinch_core::reactive::Scope;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex as StdMutex;

/// The queue is a process-wide `static` and the handler registry is
/// thread-local, so two tests running at once on two threads would share
/// the first and not the second — one test's intents delivered to the other
/// test's handlers, or to nobody. Every test takes this first.
static SERIAL: StdMutex<()> = StdMutex::new(());

struct Guard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

/// Serialise, and start from a queue and a registry that are known empty —
/// the registry because each test gets a fresh thread, the queue because
/// nothing else does.
fn setup() -> Guard {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    INCOMING.lock().unwrap_or_else(|e| e.into_inner()).clear();
    Guard(guard)
}

fn send(text: &str) -> IncomingIntent {
    IncomingIntent {
        action: ACTION_SEND.into(),
        mime_type: Some("text/plain".into()),
        text: Some(text.into()),
        ..Default::default()
    }
}

/// Register a handler that records what it was given, and hand back the log.
fn recording_handler() -> Rc<RefCell<Vec<String>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    on_incoming_intent(move |intent| {
        sink.borrow_mut()
            .push(intent.text.unwrap_or_else(|| intent.action.clone()));
    });
    seen
}

#[test]
fn a_bare_launcher_intent_is_not_an_intent_worth_waking_for() {
    let main = IncomingIntent {
        action: ACTION_MAIN.into(),
        ..Default::default()
    };
    assert!(main.is_bare_launch());
    assert!(!main.has_payload());

    // No action at all and nothing attached is the same non-message.
    assert!(IncomingIntent::default().is_bare_launch());
}

#[test]
fn action_main_carrying_a_shortcut_uri_is_a_real_message() {
    let shortcut = IncomingIntent {
        action: ACTION_MAIN.into(),
        data_uri: Some("setlist://open/42".into()),
        ..Default::default()
    };
    assert!(shortcut.has_payload());
    assert!(
        !shortcut.is_bare_launch(),
        "filtering on the action alone would swallow an app shortcut"
    );
}

#[test]
fn a_share_is_never_mistaken_for_a_launch() {
    assert!(!send("hello").is_bare_launch());
    assert!(
        !IncomingIntent {
            action: ACTION_VIEW.into(),
            data_uri: Some("https://example.com".into()),
            ..Default::default()
        }
        .is_bare_launch()
    );
    assert!(
        !IncomingIntent {
            action: ACTION_SEND_MULTIPLE.into(),
            mime_type: Some("image/*".into()),
            stream_uris: vec!["content://a".into(), "content://b".into()],
            ..Default::default()
        }
        .is_bare_launch()
    );
}

#[test]
fn the_filter_runs_on_the_way_into_the_queue() {
    let _g = setup();
    assert!(!enqueue(IncomingIntent {
        action: ACTION_MAIN.into(),
        ..Default::default()
    }));
    assert!(enqueue(send("kept")));
    assert_eq!(INCOMING.lock().unwrap().len(), 1);
}

#[test]
fn intents_are_delivered_in_the_order_they_arrived() {
    let _g = setup();
    let seen = recording_handler();

    enqueue(send("first"));
    enqueue(send("second"));
    enqueue(send("third"));
    drain_incoming_intents();

    assert_eq!(*seen.borrow(), vec!["first", "second", "third"]);
}

#[test]
fn draining_twice_delivers_once() {
    let _g = setup();
    let seen = recording_handler();

    enqueue(send("only"));
    drain_incoming_intents();
    drain_incoming_intents();
    drain_incoming_intents();

    assert_eq!(*seen.borrow(), vec!["only"]);
}

#[test]
fn the_launch_intent_waits_for_a_handler_instead_of_being_thrown_away() {
    let _g = setup();

    // Cold start: `init` flushes the launch intent through before any app
    // code has run, and the loop takes a frame or two to get going.
    enqueue(send("the share that launched the app"));
    drain_incoming_intents();
    drain_incoming_intents();

    // Only now does the app get around to asking.
    let seen = recording_handler();
    drain_incoming_intents();

    assert_eq!(*seen.borrow(), vec!["the share that launched the app"]);
}

#[test]
fn every_handler_sees_every_intent() {
    let _g = setup();
    let first = recording_handler();
    let second = recording_handler();

    enqueue(send("shared"));
    drain_incoming_intents();

    assert_eq!(*first.borrow(), vec!["shared"]);
    assert_eq!(*second.borrow(), vec!["shared"]);
}

// ── Handler lifetime (#183, #599) ────────────────────────────────────

/// **The defect this registry had**: a handler outliving the component that
/// registered it.
///
/// A handler written inside a `#[component]` captures that component's
/// `Signal`s; since #141 PR4 disposing the component frees them, and a read
/// of a freed signal **panics**. An incoming intent arrives long after
/// mount by nature — a share, a deep link, a shortcut — so the window is the
/// whole life of the app rather than the tail of one event.
#[test]
fn a_handler_stops_firing_once_its_component_unmounts() {
    let _g = setup();
    let seen = Rc::new(RefCell::new(Vec::new()));

    let scope = Scope::new();
    let sink = seen.clone();
    scope.run(|| {
        on_incoming_intent(move |intent| {
            sink.borrow_mut().push(intent.text.unwrap_or_default());
        })
    });

    // Fail-first inside the fixture: prove it fires while mounted, so "it
    // did not fire" below cannot pass for the wrong reason.
    enqueue(send("while mounted"));
    drain_incoming_intents();
    assert_eq!(
        seen.borrow().len(),
        1,
        "precondition: it runs while mounted"
    );

    scope.dispose();
    enqueue(send("after unmount"));
    drain_incoming_intents();
    assert_eq!(
        seen.borrow().len(),
        1,
        "and never again once its component is gone"
    );
}

/// The same defect where it actually bites: the handler reads a `Signal`
/// its own component owned. This fixture fails by **panicking** in
/// `Signal::get`'s freed-read path, which is the crash a user would see.
#[test]
fn an_unmounted_handler_never_reads_the_signal_its_component_owned() {
    let _g = setup();

    let scope = Scope::new();
    scope.run(|| {
        let count = Signal::new(0u32);
        on_incoming_intent(move |_| {
            // Reaching this line after `dispose` is the bug: reading a freed
            // signal panics rather than merely answering something stale.
            let _ = count.get();
        })
    });

    scope.dispose();
    enqueue(send("after unmount"));
    drain_incoming_intents();
}

/// **A dead handler must not swallow the queue**, which is the half of this
/// a use-after-free test cannot see.
///
/// `drain_incoming_intents` deliberately does nothing while nobody is
/// listening, so that the share an app was launched with survives until it
/// registers. If "listening" means "the list is non-empty" rather than "some
/// entry is alive", an unmounted handler takes the queue and delivers it to
/// nobody — and that share is gone, silently, on the one path the whole
/// queue exists to protect.
#[test]
fn a_dead_handler_does_not_swallow_the_queue() {
    let _g = setup();

    let scope = Scope::new();
    scope.run(|| on_incoming_intent(|_| {}));
    scope.dispose();

    enqueue(send("the launch share"));
    drain_incoming_intents();

    let seen = recording_handler();
    drain_incoming_intents();
    assert_eq!(
        seen.borrow().as_slice(),
        ["the launch share"],
        "the share must still have been queued when a real listener arrived"
    );
}

/// The growth half, which no dispatch can reach: an app whose handler's
/// component unmounts and to which **no intent ever arrives**. Nothing
/// prunes on that path, and this registry has no removal API at all, so
/// without the per-frame sweep the callback and everything it captured are
/// held for the life of the process.
#[test]
fn an_unmounted_handler_is_released_even_if_no_intent_ever_arrives() {
    let _g = setup();

    let scope = Scope::new();
    scope.run(|| on_incoming_intent(|_| {}));
    assert_eq!(HANDLERS.with(|h| h.len()), 1, "precondition: it is held");

    scope.dispose();
    // No intent enqueued at all — the drain is the only thing that runs.
    drain_incoming_intents();
    assert_eq!(
        HANDLERS.with(|h| h.len()),
        0,
        "a drain with nothing to deliver must still let go of a dead handler"
    );
}

/// **Rule 1: registration outside any component keeps app lifetime.** An app
/// that registers from `android_main`, before there is a tree at all, must
/// not have its handler collected because some unrelated component
/// unmounted. This is the assertion that stops the fix overshooting.
#[test]
fn a_handler_registered_outside_any_component_keeps_app_lifetime() {
    let _g = setup();
    let seen = recording_handler();

    let unrelated = Scope::new();
    unrelated.run(|| {});
    unrelated.dispose();

    enqueue(send("still listening"));
    drain_incoming_intents();
    assert_eq!(seen.borrow().as_slice(), ["still listening"]);
}

/// Delivery order is registration order, **and survives a prune**.
///
/// With every handler alive this holds for any implementation that iterates
/// the list, which is the fixed point: the cheap prune is a swap-removal,
/// and a swap only reorders when something is actually removed. So the dead
/// handler is registered *between* the two live ones.
#[test]
fn registration_order_survives_a_prune() {
    let _g = setup();
    let log = Rc::new(RefCell::new(Vec::new()));

    for name in ["first", "third"] {
        let sink = log.clone();
        if name == "third" {
            let scope = Scope::new();
            let dead = log.clone();
            scope.run(|| on_incoming_intent(move |_| dead.borrow_mut().push("second")));
            scope.dispose();
        }
        on_incoming_intent(move |_| sink.borrow_mut().push(name));
    }

    enqueue(send("x"));
    drain_incoming_intents();
    assert_eq!(
        log.borrow().as_slice(),
        ["first", "third"],
        "the middle registrant was dead, and removing it must not reorder \
         the two that survive"
    );
}

#[test]
fn a_handler_may_register_another_handler_from_inside_a_delivery() {
    let _g = setup();
    // The double-borrow this guards against is a panic, so the assertion
    // is really "this test finishes at all".
    on_incoming_intent(|_| on_incoming_intent(|_| {}));
    enqueue(send("re-entrant"));
    drain_incoming_intents();
}

#[test]
fn an_app_that_never_listens_does_not_grow_a_queue_forever() {
    let _g = setup();
    for i in 0..(MAX_PENDING + 10) {
        enqueue(send(&format!("share {i}")));
    }
    assert_eq!(INCOMING.lock().unwrap().len(), MAX_PENDING);

    // The oldest went, not the newest: what survives ends at the last one.
    let seen = recording_handler();
    drain_incoming_intents();
    assert_eq!(
        seen.borrow().last().map(String::as_str),
        Some(format!("share {}", MAX_PENDING + 9).as_str())
    );
    assert_eq!(
        seen.borrow().first().map(String::as_str),
        Some(format!("share {}", 10).as_str())
    );
}
