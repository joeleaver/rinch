//! What an `outbound` may do (issue #3999): it runs with nothing of the editor
//! borrowed, so the peer it hands a delta to may answer, and it may edit, undo,
//! unmount or end the collaboration, on its own editor too. Every delta goes out
//! once, in the order of the edits.

use super::*;

thread_local! {
    /// The editors [`read_all`] reads, as the web's repaint reads every mounted one.
    static PAGE: RefCell<Vec<EditorHandle>> = const { RefCell::new(Vec::new()) };
}

fn read_all() {
    for h in PAGE.with(|p| p.borrow().clone()) {
        h.update_caret();
    }
}

fn pair() -> (Harness, Harness) {
    let s = schema();
    (
        mount(doc_node(&s, vec![para(&s, "ab")])),
        mount(doc_node(&s, vec![para(&s, "")])),
    )
}

/// `host` hosts with `outbound`, `guest` joins and sends to `host`.
fn join(host: &EditorHandle, guest: &EditorHandle, outbound: impl Fn(Vec<u8>) + 'static) {
    let snapshot = host.start_collaboration_host(outbound).unwrap();
    let back = host.clone();
    guest
        .start_collaboration_guest(&snapshot, move |d| {
            back.collab_receive(&d);
        })
        .unwrap();
}

#[test]
fn a_peers_repaint_and_callbacks_may_read_the_editor_being_edited() {
    let (a, b) = pair();
    let (a, b) = (a.handle.clone(), b.handle.clone());
    PAGE.with(|p| *p.borrow_mut() = vec![a.clone(), b.clone()]);
    crate::registry::set_overlay_refresher(read_all);
    loopback(&a, &b);
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    b.on_selection_change({
        let (a, seen) = (a.clone(), seen.clone());
        move |_| seen.borrow_mut().push(doc_text(&a))
    });
    b.set_selection(Selection::cursor(Pos(3)));
    a.set_selection(Selection::cursor(Pos(1)));
    assert!(a.insert_text("x"));
    assert_eq!((doc_text(&a), doc_text(&b)), ("xab".into(), "xab".into()));
    assert_eq!(
        *seen.borrow(),
        ["ab", "xab"],
        "b's caret moved with the text"
    );
    assert!(b.insert_text("y"));
    assert_eq!((doc_text(&a), doc_text(&b)), ("xaby".into(), "xaby".into()));
}

/// The peer answers a delta with an edit of its own before `outbound` returns, and
/// the sink itself edits and undoes in the editor it belongs to.
#[test]
fn an_answer_and_an_edit_inside_outbound_go_out_once_and_in_order() {
    let (a, b) = pair();
    let (a, b) = (a.handle.clone(), b.handle.clone());
    let log: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let step = Rc::new(Cell::new(0));
    let depth = Rc::new(Cell::new(0));
    join(&a, &b, {
        let (own, peer, log, step) = (a.clone(), b.clone(), log.clone(), step.clone());
        move |d| {
            assert_eq!(depth.replace(1), 0, "one delta at a time");
            step.set(step.get() + 1);
            match step.get() {
                // An edit before this delta was handed on: it waits its turn.
                1 => {
                    assert!(own.insert_text("2"));
                    assert!(own.insert_text("3"));
                }
                2 => assert!(own.command("undo")),
                _ => {}
            }
            log.borrow_mut().push(d.clone());
            assert!(peer.collab_receive(&d), "each brings something new");
            if step.get() == 1 {
                peer.set_selection(Selection::cursor(Pos(1)));
                assert!(peer.insert_text("p"));
            }
            depth.set(0);
        }
    });
    a.set_selection(Selection::cursor(Pos(3)));
    assert!(a.insert_text("1"));
    assert_eq!(doc_text(&a), doc_text(&b));
    assert!(doc_text(&a).starts_with('p'), "{}", doc_text(&a));
    assert_eq!(log.borrow().len(), 4, "three edits and an undo");
    assert!(!b.collab_waits_for_updates());
}

/// A caret reported to peers (presence) names text they have: the selection
/// callback comes after the delta, once, with the selection as it is by then.
#[test]
fn the_selection_is_reported_after_the_delta_and_is_the_current_one() {
    let (a, b) = pair();
    let (a, b) = (a.handle.clone(), b.handle.clone());
    PAGE.with(|p| *p.borrow_mut() = vec![a.clone(), b.clone()]);
    crate::registry::set_overlay_refresher(read_all);
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let first = Cell::new(true);
    join(&a, &b, {
        let (peer, log) = (b.clone(), log.clone());
        move |d| {
            peer.collab_receive(&d);
            if first.replace(false) {
                peer.set_selection(Selection::cursor(Pos(1)));
                assert!(peer.insert_text("pp"));
            }
            log.borrow_mut().push("delta".into());
        }
    });
    a.set_selection(Selection::cursor(Pos(3)));
    a.on_selection_change({
        let log = log.clone();
        move |s| log.borrow_mut().push(format!("caret {}", s.head().0))
    });
    assert!(a.insert_text("1"));
    assert_eq!(doc_text(&a), "ppab1");
    assert_eq!(*log.borrow(), ["delta", "caret 6"]);
}

#[test]
fn outbound_may_end_the_collaboration_and_unmount_its_editor() {
    let (ha, hb) = pair();
    let (a, b) = (ha.handle.clone(), hb.handle.clone());
    let sent = Rc::new(Cell::new(0));
    join(&a, &b, {
        let (own, peer, sent) = (a.clone(), b.clone(), sent.clone());
        move |d| {
            sent.set(sent.get() + 1);
            if sent.get() == 1 {
                // Recorded while collaborating, so it still goes out.
                assert!(own.insert_text("2"));
                own.stop_collaboration();
                own.dispose_node_views();
                assert!(own.insert_text("3"), "local from here");
            }
            peer.collab_receive(&d);
        }
    });
    a.set_selection(Selection::cursor(Pos(3)));
    assert!(a.insert_text("1"));
    assert_eq!(
        (doc_text(&a), doc_text(&b)),
        ("ab123".into(), "ab12".into())
    );
    assert_eq!(sent.get(), 2);
    assert!(!a.is_collaborating());
}

/// A sink that panicked, twice in a row, lost its own deltas and not the ones after
/// them: those go out once each, one queued behind the panic too, and the peer catches
/// up by a sync.
#[test]
fn a_sink_that_panics_does_not_silence_the_next_delta() {
    let (a, b) = pair();
    let (a, b) = (a.handle.clone(), b.handle.clone());
    let calls = Rc::new(Cell::new(0));
    let arrived = Rc::new(Cell::new(0));
    join(&a, &b, {
        let (own, peer, calls, arrived) = (a.clone(), b.clone(), calls.clone(), arrived.clone());
        move |d| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                assert!(own.insert_text("q"), "queued behind the panic");
            }
            assert!(calls.get() > 2, "the first two fail");
            arrived.set(arrived.get() + 1);
            peer.collab_receive(&d);
        }
    });
    let carets = Rc::new(Cell::new(0));
    a.set_selection(Selection::cursor(Pos(3)));
    a.on_selection_change({
        let carets = carets.clone();
        move |_| carets.set(carets.get() + 1)
    });
    for text in ["1", "2"] {
        let edit = std::panic::AssertUnwindSafe(|| a.insert_text(text));
        assert!(std::panic::catch_unwind(edit).is_err());
    }
    assert_eq!((calls.get(), carets.get()), (2, 0));
    assert!(a.insert_text("3"));
    assert_eq!((calls.get(), arrived.get()), (4, 2), "`q`, then `3`");
    assert_eq!(carets.get(), 1);
    assert!(b.collab_waits_for_updates(), "for the two that were lost");
    let missing = a.collab_sync_diff(&b.collab_state_vector().unwrap());
    assert!(b.collab_receive(&missing.unwrap()));
    assert_eq!(
        (doc_text(&a), doc_text(&b)),
        ("ab12q3".into(), "ab12q3".into())
    );
}
