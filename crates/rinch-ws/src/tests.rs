use super::*;
use rinch_core::Signal;
use rinch_core::reactive::Scope;
use std::cell::Cell;
use std::rc::Rc;

// Sets `capture_debug`'s subscriber before `main`, before any test thread can
// reach a callsite (`rinch_core::log_capture`'s docs say why it must).
rinch_core::install_log_capture!();

#[test]
fn connect_rejects_non_ws_scheme() {
    for url in [
        "http://example.com",
        "https://example.com/x",
        "example.com",
        "",
    ] {
        match connect(url) {
            Err(WsError::InvalidUrl(_)) => {}
            Err(e) => panic!("expected InvalidUrl for {url:?}, got {e:?}"),
            Ok(_) => panic!("expected InvalidUrl for {url:?}, got Ok"),
        }
    }
}

#[test]
fn message_accessors() {
    let t = WsMessage::Text("hi".to_string());
    assert_eq!(t.as_text(), Some("hi"));
    assert_eq!(t.as_bytes(), None);

    let b = WsMessage::Binary(vec![1, 2, 3]);
    assert_eq!(b.as_bytes(), Some(&[1u8, 2, 3][..]));
    assert_eq!(b.as_text(), None);
}

#[test]
fn invoke_dispatches_and_is_reentrant() {
    // Register a connection by hand (no real socket) and drive the dispatch
    // path directly, including a callback that re-enters the registry.
    let id = 424242;
    HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));

    let seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let s = seen.clone();
    install(
        id,
        |h| &mut h.on_message,
        Box::new(move |m| {
            if let WsMessage::Text(t) = m {
                s.borrow_mut().push(t);
            }
            // Re-enter the registry from inside the callback: must not
            // double-borrow.
            let present = HANDLERS.with(|h| h.borrow().contains_key(&id));
            assert!(present);
        }),
    );

    dispatch(id, WsEvent::Message(WsMessage::Text("a".to_string())));
    dispatch(id, WsEvent::Message(WsMessage::Text("b".to_string())));
    assert_eq!(*seen.borrow(), vec!["a".to_string(), "b".to_string()]);

    // Unknown ids are a silent no-op.
    dispatch(999_999, WsEvent::Open);

    HANDLERS.with(|h| {
        h.borrow_mut().remove(&id);
    });
}

/// A callback registered while a component was rendering must not run once
/// that component is gone: it captured the component's `Signal`s, disposal
/// freed them, and a read of a freed signal panics (issue #183, #141 PR4).
#[test]
fn a_callback_registered_in_a_scope_is_not_invoked_after_the_scope_disposes() {
    let id = 424_243;
    HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));

    let ran = Rc::new(Cell::new(false));
    let flag = ran.clone();
    let scope = Scope::new();
    scope.run(|| {
        install(id, |h| &mut h.on_message, Box::new(move |_| flag.set(true)));
    });

    scope.dispose();
    dispatch(
        id,
        WsEvent::Message(WsMessage::Text("after-unmount".to_string())),
    );

    assert!(
        !ran.get(),
        "a callback registered by a since-disposed scope must not be invoked"
    );

    HANDLERS.with(|h| {
        h.borrow_mut().remove(&id);
    });
}

/// Pruning, not re-arming: the dead callback is dropped on the first dispatch
/// that finds it, so its captures are released and no later event re-checks
/// it. Putting it back would leave the entry armed forever.
#[test]
fn a_dead_callback_is_dropped_rather_than_restored() {
    struct DropSpy {
        ran: Rc<Cell<bool>>,
        dropped: Rc<Cell<bool>>,
    }
    impl DropSpy {
        fn note_run(&self) {
            self.ran.set(true);
        }
    }
    impl Drop for DropSpy {
        fn drop(&mut self) {
            self.dropped.set(true);
        }
    }

    let id = 424_244;
    HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));

    let ran = Rc::new(Cell::new(false));
    let dropped = Rc::new(Cell::new(false));
    let spy = DropSpy {
        ran: ran.clone(),
        dropped: dropped.clone(),
    };
    let scope = Scope::new();
    scope.run(|| {
        install(id, |h| &mut h.on_message, Box::new(move |_| spy.note_run()));
    });

    scope.dispose();
    dispatch(id, WsEvent::Message(WsMessage::Text("x".to_string())));

    assert!(!ran.get(), "the dead callback must not run");
    let still_armed = HANDLERS.with(|h| h.borrow().get(&id).map(|hs| hs.on_message.is_some()));
    assert_eq!(
        still_armed,
        Some(false),
        "the dead callback must be pruned rather than put back, or every \
         later event re-checks it"
    );
    assert!(
        dropped.get(),
        "pruning must actually drop the callback, releasing what it captured"
    );

    HANDLERS.with(|h| {
        h.borrow_mut().remove(&id);
    });
}

/// Registration from `main`, from startup code or from a detached callback
/// has no ambient owner and therefore app lifetime — the pre-#141 default,
/// which the liveness check must not disturb.
#[test]
fn a_callback_registered_with_no_ambient_owner_still_runs() {
    let id = 424_245;
    HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));

    let seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let s = seen.clone();
    // Deliberately not inside a `Scope::run`.
    install(
        id,
        |h| &mut h.on_message,
        Box::new(move |m| {
            if let WsMessage::Text(t) = m {
                s.borrow_mut().push(t);
            }
        }),
    );

    dispatch(id, WsEvent::Message(WsMessage::Text("a".to_string())));
    dispatch(id, WsEvent::Message(WsMessage::Text("b".to_string())));
    assert_eq!(*seen.borrow(), vec!["a".to_string(), "b".to_string()]);

    HANDLERS.with(|h| {
        h.borrow_mut().remove(&id);
    });
}

/// The callback runs with its registering component as the ambient owner, so
/// whatever it allocates belongs to that component rather than to whatever
/// the event loop happened to be doing.
#[test]
fn a_live_callback_runs_with_its_component_as_ambient_owner() {
    let id = 424_246;
    HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));

    let scope = Scope::new();
    scope.run(|| {
        install(
            id,
            |h| &mut h.on_message,
            Box::new(|_| {
                let _owned_by_the_component = Signal::new(0u32);
            }),
        );
    });

    let before = scope.owned_counts().signals;
    dispatch(id, WsEvent::Message(WsMessage::Text("x".to_string())));
    let after = scope.owned_counts().signals;
    assert_eq!(
        after,
        before + 1,
        "a signal created inside the callback must be attributed to the \
         scope that registered it"
    );

    scope.dispose();
    HANDLERS.with(|h| {
        h.borrow_mut().remove(&id);
    });
}

/// The callback runs under the document whose code registered it (issue
/// #963), not under whichever document the delivery happens to be nested in
/// — so an interceptor it registers or clears is that document's. Delivered
/// here from inside document 2, off the fixed point where "inherit" and
/// "record" agree; a registration made outside any document answers none.
#[test]
fn a_callback_runs_under_the_document_that_registered_it() {
    use rinch_core::{current_dispatching_doc, push_dispatching_doc};

    let seen: Rc<RefCell<Vec<Option<u64>>>> = Rc::new(RefCell::new(Vec::new()));
    for (id, doc) in [(424_250u64, 1u64), (424_251, 0)] {
        HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));
        let _registrar = push_dispatching_doc(doc);
        let s = seen.clone();
        install(
            id,
            |h| &mut h.on_open,
            Box::new(move |()| s.borrow_mut().push(current_dispatching_doc())),
        );
    }
    {
        let _deliverer = push_dispatching_doc(2);
        // Twice each: the slot is taken out for the call and put back
        // after it, and the second delivery must still carry the document.
        for id in [424_250, 424_250, 424_251, 424_251] {
            dispatch(id, WsEvent::Open);
        }
        assert_eq!(current_dispatching_doc(), Some(2));
    }
    assert_eq!(*seen.borrow(), [Some(1), Some(1), None, None]);

    HANDLERS.with(|h| {
        h.borrow_mut().remove(&424_250);
        h.borrow_mut().remove(&424_251);
    });
}

/// The callback also re-enters the **context root** it was registered in
/// (issue #1032), as an effect does (#136), so a socket opened by an
/// embedded `RinchContext`'s component resolves that context's stores.
/// Delivered from inside root 4, off the fixed point.
#[test]
fn a_callback_runs_in_the_context_root_that_registered_it() {
    type Seen = Rc<RefCell<Vec<(u64, Option<u64>)>>>;
    use rinch_core::{
        current_context_root, current_dispatching_doc, push_context_root, push_dispatching_doc,
    };

    let seen: Seen = Rc::new(RefCell::new(Vec::new()));
    for (id, root, doc) in [(424_260u64, 9u64, 1u64), (424_261, 0, 0)] {
        HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));
        let _root = push_context_root(root);
        let _registrar = push_dispatching_doc(doc);
        let s = seen.clone();
        install(
            id,
            |h| &mut h.on_open,
            Box::new(move |()| {
                s.borrow_mut()
                    .push((current_context_root(), current_dispatching_doc()))
            }),
        );
    }
    {
        let _root = push_context_root(4);
        let _deliverer = push_dispatching_doc(2);
        for id in [424_260, 424_260, 424_261] {
            dispatch(id, WsEvent::Open);
        }
        assert_eq!(
            (current_context_root(), current_dispatching_doc()),
            (4, Some(2))
        );
    }
    assert_eq!(*seen.borrow(), [(9, Some(1)), (9, Some(1)), (0, None)]);

    HANDLERS.with(|h| {
        h.borrow_mut().remove(&424_260);
        h.borrow_mut().remove(&424_261);
    });
}

/// The owner is per **callback**, not per connection. Two components may
/// share one handle — a message list and a connection-status badge — and the
/// badge staying mounted must not keep the list's dead `on_message` armed.
#[test]
fn a_live_sibling_registration_does_not_keep_a_dead_callback_armed() {
    let id = 424_247;
    HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));

    let list_ran = Rc::new(Cell::new(false));
    let badge_ran = Rc::new(Cell::new(false));

    let list_flag = list_ran.clone();
    let list = Scope::new();
    list.run(|| {
        install(
            id,
            |h| &mut h.on_message,
            Box::new(move |_| list_flag.set(true)),
        );
    });

    // Registered *after* the list, from a different, longer-lived component.
    let badge_flag = badge_ran.clone();
    let badge = Scope::new();
    badge.run(|| {
        install(
            id,
            |h| &mut h.on_close,
            Box::new(move |_| badge_flag.set(true)),
        );
    });

    list.dispose();
    dispatch(id, WsEvent::Message(WsMessage::Text("x".to_string())));
    assert!(
        !list_ran.get(),
        "the unmounted component's callback must not run just because a \
         sibling component registered later on the same handle"
    );

    dispatch(
        id,
        WsEvent::Close(WsClose {
            code: 1000,
            reason: String::new(),
        }),
    );
    assert!(
        badge_ran.get(),
        "the still-mounted component's callback must keep working"
    );

    badge.dispose();
    HANDLERS.with(|h| {
        h.borrow_mut().remove(&id);
    });
}

/// A slot that will never be dispatched again (`on_open` after the
/// handshake, `on_error` on a healthy socket) would otherwise hold its
/// component's captures for the life of the process, so the first dead
/// dispatch sweeps the connection's other dead slots too.
#[test]
fn pruning_one_slot_sweeps_the_connections_other_dead_slots() {
    struct DropFlag(Rc<Cell<bool>>);
    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    let id = 424_248;
    HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));

    let open_dropped = Rc::new(Cell::new(false));
    let open_guard = DropFlag(open_dropped.clone());
    let scope = Scope::new();
    scope.run(|| {
        install(
            id,
            |h| &mut h.on_open,
            Box::new(move |()| {
                // Keeps the guard (and so the component's captures) alive.
                let _ = &open_guard;
            }),
        );
        install(id, |h| &mut h.on_message, Box::new(|_| {}));
    });

    scope.dispose();
    // `on_open` has already fired for this connection and never will again;
    // only the message dispatch is left to notice.
    dispatch(id, WsEvent::Message(WsMessage::Text("x".to_string())));

    let armed = HANDLERS.with(|h| {
        h.borrow()
            .get(&id)
            .map(|hs| (hs.on_open.is_some(), hs.on_message.is_some()))
    });
    assert_eq!(
        armed,
        Some((false, false)),
        "a dead dispatch must sweep the connection's other dead slots"
    );
    assert!(
        open_dropped.get(),
        "sweeping must actually drop the swept callback, releasing what it \
         captured"
    );

    HANDLERS.with(|h| {
        h.borrow_mut().remove(&id);
    });
}

/// The twin of `main_thread`'s pin (issue #374): an ownerless socket
/// callback dispatched from inside a live one runs under `unowned`, so what
/// it allocates is not attributed to the live one's component. #373 made
/// the change; nothing pinned it.
#[test]
fn an_ownerless_callback_dispatched_inside_a_live_one_does_not_allocate_under_it() {
    let (outer, inner) = (424_250, 424_251);
    HANDLERS.with(|h| {
        let mut h = h.borrow_mut();
        h.insert(outer, Handlers::default());
        h.insert(inner, Handlers::default());
    });

    install(
        inner,
        |h| &mut h.on_message,
        Box::new(|_| {
            let _app_lifetime = Signal::new(0u32);
        }),
    );
    let component = Scope::new();
    component.run(|| {
        install(
            outer,
            |h| &mut h.on_message,
            Box::new(move |_| dispatch(inner, WsEvent::Message(WsMessage::Text("in".to_string())))),
        );
    });

    let before = component.owned_counts().signals;
    dispatch(outer, WsEvent::Message(WsMessage::Text("out".to_string())));
    assert_eq!(
        component.owned_counts().signals,
        before,
        "the ownerless callback's signal must not be attributed to the \
         component whose callback happened to dispatch it"
    );

    component.dispose();
    HANDLERS.with(|h| {
        let mut h = h.borrow_mut();
        h.remove(&outer);
        h.remove(&inner);
    });
}

/// A dead callback is pruned *audibly* (issue #374): an app whose socket
/// messages stop arriving after a route change — the handler's component
/// unmounted, the `WsHandle` stayed parked in a store — has one `debug!`
/// line to find, worded like `resume_main_callback`'s for the same reason.
#[test]
fn pruning_a_dead_callback_logs_why() {
    let id = 424_249;
    HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));

    let scope = Scope::new();
    scope.run(|| {
        install(id, |h| &mut h.on_message, Box::new(|_| {}));
    });

    // Positive control first: a live dispatch logs nothing, so the
    // capture below is attributable to the prune and not to dispatch.
    let live = capture_debug(|| {
        dispatch(id, WsEvent::Message(WsMessage::Text("live".to_string())));
    });
    assert!(live.is_empty(), "a live dispatch must not log: {live:?}");

    scope.dispose();
    let lines = capture_debug(|| {
        dispatch(id, WsEvent::Message(WsMessage::Text("dead".to_string())));
    });
    assert_eq!(
        lines,
        vec![format!(
            "dropping socket callback on connection {id}: the component that \
             registered it was unmounted"
        )],
        "pruning must say what it dropped and why"
    );

    HANDLERS.with(|h| {
        h.borrow_mut().remove(&id);
    });
}

/// Every `DEBUG`-or-louder event's message emitted while `f` runs on this
/// thread. Through `rinch_core`'s process-wide capture (installed above), not
/// a scoped subscriber: a scoped one lost this test's line when another test
/// thread reached the same callsite first (its module docs say why).
fn capture_debug(f: impl FnOnce()) -> Vec<String> {
    rinch_core::log_capture::capture_events(tracing::Level::DEBUG, f).1
}
