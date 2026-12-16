//! Tests for the scoped global callback registries (`scoped.rs`).

use super::*;
use std::cell::Cell;

use crate::reactive::Scope;

type Probe = Rc<dyn Fn() -> u32>;

/// The cleanup reclaims the slot only when it still holds the value that
/// registered it, so an earlier unmount cannot clobber a later install.
#[test]
fn a_scoped_slot_is_reclaimed_only_by_the_scope_that_filled_it() {
    thread_local! {
        static SLOT: RefCell<Option<Probe>> = const { RefCell::new(None) };
    }
    fn read() -> Option<u32> {
        SLOT.with(|s| s.borrow().clone()).map(|f| f())
    }

    let first = Scope::new();
    assert!(
        first.run(|| install_scoped_slot(&SLOT, Rc::new(|| 1u32) as Probe)),
        "a live ambient owner means a cleanup was registered"
    );
    let second = Scope::new();
    second.run(|| install_scoped_slot(&SLOT, Rc::new(|| 2u32) as Probe));

    first.dispose();
    assert_eq!(
        read(),
        Some(2),
        "the first scope must not reclaim a slot it no longer owns"
    );

    second.dispose();
    assert_eq!(read(), None, "the owner of the slot reclaims it");
}

/// Rule 2 on its own, with the `Weak` guard taken out of the picture.
///
/// [`a_scoped_slot_is_reclaimed_only_by_the_scope_that_filled_it`] looks like
/// it covers this and does not: it installs `Rc::new(..)` inline, so when the
/// second scope displaces the first value nothing holds a strong reference to
/// it, the first scope's `Weak` fails to upgrade, and the cleanup returns
/// early without ever reaching the [`Rc::ptr_eq`] comparison. Deleting that
/// comparison entirely leaves that test green.
///
/// Here the caller keeps its own clone alive — an ordinary thing to do, and
/// what an interceptor the component also invokes directly looks like — so
/// the upgrade succeeds and `ptr_eq` is the only thing standing between the
/// first scope's disposal and a clobber of the second's registration.
#[test]
fn a_disposing_scope_whose_value_is_still_alive_elsewhere_does_not_clobber_the_slot() {
    thread_local! {
        static SLOT: RefCell<Option<Probe>> = const { RefCell::new(None) };
    }
    fn read() -> Option<u32> {
        SLOT.with(|s| s.borrow().clone()).map(|f| f())
    }

    // Retained by the caller, so it outlives its eviction from the slot.
    let retained: Probe = Rc::new(|| 1u32);
    let first = Scope::new();
    first.run({
        let retained = retained.clone();
        move || install_scoped_slot(&SLOT, retained)
    });

    let second = Scope::new();
    second.run(|| install_scoped_slot(&SLOT, Rc::new(|| 2u32) as Probe));

    assert_eq!(
        Rc::strong_count(&retained),
        1,
        "precondition: the slot has released the first value, but the test \
         still holds it — so the cleanup's `Weak` will upgrade and the \
         `ptr_eq` guard is actually reached"
    );

    first.dispose();
    assert_eq!(
        read(),
        Some(2),
        "the first scope's value is still alive, so its cleanup upgrades — \
         only the `Rc::ptr_eq` check stops it reclaiming a slot that now \
         belongs to the second scope"
    );

    second.dispose();
    assert_eq!(read(), None);
    drop(retained);
}

/// Registration outside any render has no owner. Nothing removes it, and
/// that is the documented app-lifetime default — not a failure.
#[test]
fn installing_with_no_ambient_owner_returns_false_and_leaves_the_value_installed() {
    thread_local! {
        static SLOT: RefCell<Option<Probe>> = const { RefCell::new(None) };
    }

    assert!(
        !install_scoped_slot(&SLOT, Rc::new(|| 9u32) as Probe),
        "no ambient owner means no cleanup was registered"
    );
    Scope::new().dispose();
    assert_eq!(
        SLOT.with(|s| s.borrow().clone()).map(|f| f()),
        Some(9),
        "an ownerless registration keeps app lifetime"
    );
}

/// Rule 3: the value being replaced is user code, and its `Drop` may re-enter
/// the registry. Dropping it inside the `borrow_mut` would panic.
#[test]
fn the_displaced_value_is_dropped_after_the_slots_borrow_ends() {
    thread_local! {
        static SLOT: RefCell<Option<Probe>> = const { RefCell::new(None) };
        static DROPPED: Cell<bool> = const { Cell::new(false) };
    }

    struct Reenter;
    impl Drop for Reenter {
        fn drop(&mut self) {
            // Would be a double borrow if the drop ran under the install's
            // `borrow_mut`.
            let occupied = SLOT.with(|s| s.borrow().is_some());
            assert!(occupied, "the replacement is installed by now");
            DROPPED.with(|d| d.set(true));
        }
    }

    let guard = Reenter;
    install_scoped_slot(
        &SLOT,
        Rc::new(move || {
            let _ = &guard;
            1u32
        }) as Probe,
    );
    install_scoped_slot(&SLOT, Rc::new(|| 2u32) as Probe);
    assert!(DROPPED.with(|d| d.get()), "the displaced value was dropped");
    SLOT.with(|s| s.borrow_mut().take());
}

/// Rule 3 for the clear half, which every registry's `clear_*` now routes
/// through: the removed value is user code, and its `Drop` must not run
/// under the slot's `borrow_mut`.
#[test]
fn clear_scoped_slot_drops_the_value_after_the_borrow_ends() {
    thread_local! {
        static SLOT: RefCell<Option<Probe>> = const { RefCell::new(None) };
        static REINSTALLED: Cell<bool> = const { Cell::new(false) };
    }

    struct Reenter;
    impl Drop for Reenter {
        fn drop(&mut self) {
            // A double borrow if the drop ran under `clear_scoped_slot`'s
            // `borrow_mut` — this is the exact shape the rule protects.
            SLOT.with(|s| *s.borrow_mut() = Some(Rc::new(|| 5u32) as Probe));
            REINSTALLED.with(|r| r.set(true));
        }
    }

    let guard = Reenter;
    install_scoped_slot(
        &SLOT,
        Rc::new(move || {
            let _ = &guard;
            1u32
        }) as Probe,
    );
    clear_scoped_slot(&SLOT);
    assert!(
        REINSTALLED.with(|r| r.get()),
        "the cleared value's Drop ran, and outside the borrow"
    );
    SLOT.with(|s| s.borrow_mut().take());
}

// ── the doc-keyed variant (issues #340, #478) ────────────────────────────

/// The cleanup reclaims the entry under the key it *installed* at, however
/// the ambient marker has moved by dispose time — and only while that
/// entry still holds its value.
#[test]
fn a_doc_keyed_cleanup_reclaims_its_own_documents_entry_wherever_disposal_happens() {
    use crate::context::push_dispatching_doc;

    crate::doc_keyed! {
        static SLOT: DocScopedSlotMap<dyn Fn() -> u32> = DocScopedSlotMap::new();
    }

    let scope = Scope::new();
    {
        let _a = push_dispatching_doc(1);
        scope.run(|| install_doc_scoped_slot(&SLOT, Rc::new(|| 1u32) as Probe));
    }
    {
        let _b = push_dispatching_doc(2);
        install_doc_scoped_slot(&SLOT, Rc::new(|| 2u32) as Probe);
    }

    // Disposal happens while document 2 — not 1 — is dispatching.
    {
        let _b = push_dispatching_doc(2);
        scope.dispose();
    }
    {
        let _a = push_dispatching_doc(1);
        assert!(
            read_doc_scoped_slot(&SLOT).is_none(),
            "the cleanup removed document 1's entry, the one it installed"
        );
    }
    {
        let _b = push_dispatching_doc(2);
        assert_eq!(
            read_doc_scoped_slot(&SLOT).map(|f| f()),
            Some(2),
            "document 2's entry — under the marker current at dispose — was not touched"
        );
        clear_doc_scoped_slot(&SLOT);
    }
}

/// Rule 2 per entry: a disposing scope whose value was already replaced by
/// a later registration *from the same document* leaves the entry alone.
#[test]
fn a_doc_keyed_cleanup_does_not_clobber_a_later_registration_under_the_same_key() {
    use crate::context::push_dispatching_doc;

    crate::doc_keyed! {
        static SLOT: DocScopedSlotMap<dyn Fn() -> u32> = DocScopedSlotMap::new();
    }

    // Retained by the caller so the cleanup's `Weak` upgrades and the
    // `ptr_eq` guard is actually reached (see the single-slot twin above).
    let retained: Probe = Rc::new(|| 1u32);
    let first = Scope::new();
    {
        let _a = push_dispatching_doc(1);
        first.run({
            let retained = retained.clone();
            move || install_doc_scoped_slot(&SLOT, retained)
        });
        install_doc_scoped_slot(&SLOT, Rc::new(|| 2u32) as Probe);
    }

    first.dispose();
    {
        let _a = push_dispatching_doc(1);
        assert_eq!(
            read_doc_scoped_slot(&SLOT).map(|f| f()),
            Some(2),
            "the first scope's cleanup must not reclaim an entry that now \
             belongs to a later registration"
        );
        clear_doc_scoped_slot(&SLOT);
    }
    drop(retained);
}

/// Rule 3 on the doc-keyed install path: the displaced value's `Drop` may
/// re-enter the map and must run after the `borrow_mut` ends.
#[test]
fn the_doc_keyed_displaced_value_is_dropped_after_the_maps_borrow_ends() {
    crate::doc_keyed! {
        static SLOT: DocScopedSlotMap<dyn Fn() -> u32> = DocScopedSlotMap::new();
    }
    thread_local! {
        static DROPPED: Cell<bool> = const { Cell::new(false) };
    }

    struct Reenter;
    impl Drop for Reenter {
        fn drop(&mut self) {
            // A double borrow if the drop ran under the install's
            // `borrow_mut`.
            let occupied = SLOT.with(|s| !s.is_empty());
            assert!(occupied, "the replacement is installed by now");
            DROPPED.with(|d| d.set(true));
        }
    }

    let guard = Reenter;
    install_doc_scoped_slot(
        &SLOT,
        Rc::new(move || {
            let _ = &guard;
            1u32
        }) as Probe,
    );
    install_doc_scoped_slot(&SLOT, Rc::new(|| 2u32) as Probe);
    assert!(DROPPED.with(|d| d.get()), "the displaced value was dropped");
    clear_doc_scoped_slot(&SLOT);
}

/// The read half must not hold the slot's borrow across the call, so a
/// callback may install its own replacement (or clear the slot) from inside
/// its own dispatch.
#[test]
fn read_scoped_slot_does_not_hold_the_borrow_across_the_call() {
    thread_local! {
        static SLOT: RefCell<Option<Probe>> = const { RefCell::new(None) };
    }

    install_scoped_slot(
        &SLOT,
        Rc::new(|| {
            // Re-entrant write while the value is being called.
            install_scoped_slot(&SLOT, Rc::new(|| 2u32) as Probe);
            1u32
        }) as Probe,
    );

    assert_eq!(read_scoped_slot(&SLOT).map(|f| f()), Some(1));
    assert_eq!(
        read_scoped_slot(&SLOT).map(|f| f()),
        Some(2),
        "the replacement installed from inside the call is now live"
    );
    clear_scoped_slot(&SLOT);
    assert!(read_scoped_slot(&SLOT).is_none());
}

// ── newest registration wins; a clear clears (review of PR #960) ─────────

/// Since #295 a `RinchApp` mount is marked, so a component body's
/// registration lands under its document — and a later one from a timer,
/// `run_on_main_thread`, an http completion or a `main()` effect, which are
/// all unmarked, lands on the fallback. The newer of the two must win, or a
/// single-document app can never replace its mount-time interceptor.
#[test]
fn the_newer_of_the_documents_entry_and_the_fallback_wins() {
    use crate::context::push_dispatching_doc;

    crate::doc_keyed! {
        static SLOT: DocScopedSlotMap<dyn Fn() -> u32> = DocScopedSlotMap::new();
    }
    let read_as = |doc: u64| {
        let _d = push_dispatching_doc(doc);
        read_doc_scoped_slot(&SLOT).map(|f| f())
    };

    {
        let _a = push_dispatching_doc(1);
        install_doc_scoped_slot(&SLOT, Rc::new(|| 10u32) as Probe); // mount
    }
    install_doc_scoped_slot(&SLOT, Rc::new(|| 20u32) as Probe); // a timer
    assert_eq!(
        read_as(1),
        Some(20),
        "the later, unmarked registration wins"
    );
    {
        let _a = push_dispatching_doc(1);
        install_doc_scoped_slot(&SLOT, Rc::new(|| 30u32) as Probe); // a handler
    }
    assert_eq!(read_as(1), Some(30), "…and a later marked one wins back");
    assert_eq!(
        read_as(2),
        Some(20),
        "another document still sees the fallback"
    );

    // An unmarked clear speaks for every document, as its install serves
    // every document.
    clear_doc_scoped_slot(&SLOT);
    assert_eq!(read_as(1), None, "the clear cleared document 1's entry too");
    assert_eq!(read_as(2), None);
    assert_eq!(read_doc_scoped_slot(&SLOT).map(|f| f()), None);
}

/// A clear made **inside** a document leaves that document with nothing,
/// whichever entry was in effect for it — "clear clears", as the single
/// slot this replaced did. It removes the entry in effect (the #478 rule:
/// when that is the fallback, it goes for everyone); when that is the
/// document's own entry, an older fallback stays for the other documents
/// and is shadowed for this one.
#[test]
fn a_documents_clear_leaves_it_nothing_and_others_untouched() {
    use crate::context::push_dispatching_doc;

    crate::doc_keyed! {
        static SLOT: DocScopedSlotMap<dyn Fn() -> u32> = DocScopedSlotMap::new();
    }
    let read_as = |doc: u64| {
        let _d = push_dispatching_doc(doc);
        read_doc_scoped_slot(&SLOT).map(|f| f())
    };
    let clear_as = |doc: u64| {
        let _d = push_dispatching_doc(doc);
        clear_doc_scoped_slot(&SLOT);
    };

    // Fallback older than the document's entry: the clear must not
    // resurrect the fallback for document 1.
    install_doc_scoped_slot(&SLOT, Rc::new(|| 1u32) as Probe); // main()
    {
        let _a = push_dispatching_doc(1);
        install_doc_scoped_slot(&SLOT, Rc::new(|| 2u32) as Probe);
    }
    clear_as(1);
    assert_eq!(
        read_as(1),
        None,
        "document 1 cleared: nothing, not main()'s"
    );
    assert_eq!(read_as(2), Some(1), "document 2 keeps the fallback");

    // A registration after the clear, from anywhere, is the newest again.
    install_doc_scoped_slot(&SLOT, Rc::new(|| 3u32) as Probe);
    assert_eq!(
        read_as(1),
        Some(3),
        "a later unmarked registration reaches doc 1"
    );

    // Fallback newer than the document's entry: the clear removes both
    // for document 1 (the mount entry must not come back).
    {
        let _a = push_dispatching_doc(1);
        install_doc_scoped_slot(&SLOT, Rc::new(|| 4u32) as Probe);
    }
    install_doc_scoped_slot(&SLOT, Rc::new(|| 5u32) as Probe);
    clear_as(1);
    assert_eq!(
        read_as(1),
        None,
        "neither the fallback nor the older mount entry"
    );
    assert_eq!(
        read_as(2),
        None,
        "the fallback was the entry in effect, and a clear removes the entry in effect (#478)"
    );

    // Two documents' own entries stay isolated through all of it.
    {
        let _b = push_dispatching_doc(2);
        install_doc_scoped_slot(&SLOT, Rc::new(|| 6u32) as Probe);
    }
    clear_as(1);
    assert_eq!(read_as(2), Some(6));
    clear_doc_scoped_slot(&SLOT);
    assert_eq!(read_as(2), None);
}

/// The same rules, through the public API of each of the four slots that
/// share this discipline: a mount-time registration (document 1), then one
/// made outside any document, then an unmarked clear.
#[test]
fn each_doc_keyed_slot_honours_last_registration_wins_and_clear_clears() {
    use crate::context::push_dispatching_doc;
    use crate::events::{
        KeyEventData, PasteEventData, SelectionAction, clear_keyboard_interceptor,
        clear_paste_interceptor, clear_selection_callback, clear_selection_sync_callback,
        dispatch_keyboard_event, dispatch_paste_event, dispatch_selection, fire_selection_sync,
        set_keyboard_interceptor, set_paste_interceptor, set_selection_callback,
        set_selection_sync_callback,
    };

    let hits: Rc<RefCell<Vec<String>>> = Rc::default();
    let tag = |slot: &'static str, who: &'static str| {
        let h = hits.clone();
        move || h.borrow_mut().push(format!("{slot}:{who}"))
    };

    for who in ["mount", "outside"] {
        let _mount = (who == "mount").then(|| push_dispatching_doc(1));
        let k = tag("key", who);
        set_keyboard_interceptor(move |_| {
            k();
            false
        });
        let p = tag("paste", who);
        set_paste_interceptor(move |_| {
            p();
            false
        });
        let s = tag("sel", who);
        set_selection_callback(move |_| {
            s();
            Vec::new()
        });
        let y = tag("sync", who);
        set_selection_sync_callback(move |_| y());
    }
    let fire_all = || {
        let _a = push_dispatching_doc(1);
        dispatch_keyboard_event(&KeyEventData::new("q", "KeyQ"));
        dispatch_paste_event(&PasteEventData {
            text: Some("x".into()),
            html: None,
        });
        dispatch_selection(SelectionAction::QueryRanges);
        fire_selection_sync(); // also dispatches a selection query first
    };
    fire_all();
    assert_eq!(
        *hits.borrow(),
        [
            "key:outside",
            "paste:outside",
            "sel:outside",
            "sel:outside",
            "sync:outside"
        ],
        "the newest registration of each slot is the one reached"
    );
    hits.borrow_mut().clear();

    clear_keyboard_interceptor();
    clear_paste_interceptor();
    clear_selection_callback();
    clear_selection_sync_callback();
    fire_all();
    assert!(
        hits.borrow().is_empty(),
        "each clear cleared: {:?}",
        hits.borrow()
    );
}

/// **Pins the slot rule for code genuinely outside any document** (review
/// of PR #960). An unmarked install — from `main`, or a timer armed there —
/// is newer than every document's own entry and shadows them all, and an
/// unmarked clear wipes them all. Registrations *inside* documents stay
/// isolated (the last step). Since #963 a timer, `run_on_main_thread`
/// closure or http/ws completion armed *inside* a document runs under it,
/// so it takes the marked path instead (`timer::tests::a_timer_registers_*`);
/// what is left here is code no document owns.
#[test]
fn an_unmarked_install_or_clear_reaches_every_documents_entry() {
    use crate::context::push_dispatching_doc;
    crate::doc_keyed! {
        static SLOT: DocScopedSlotMap<dyn Fn() -> u32> = DocScopedSlotMap::new();
    }
    let read_as = |doc: u64| {
        let _d = push_dispatching_doc(doc);
        read_doc_scoped_slot(&SLOT).map(|f| f())
    };
    {
        let _a = push_dispatching_doc(1);
        install_doc_scoped_slot(&SLOT, Rc::new(|| 10u32) as Probe);
    }
    {
        let _b = push_dispatching_doc(2);
        install_doc_scoped_slot(&SLOT, Rc::new(|| 20u32) as Probe);
    }
    let mut log = vec![(read_as(1), read_as(2))];
    install_doc_scoped_slot(&SLOT, Rc::new(|| 99u32) as Probe); // A's timer
    log.push((read_as(1), read_as(2)));
    clear_doc_scoped_slot(&SLOT); // A's timer clears
    log.push((read_as(1), read_as(2)));
    {
        let _b = push_dispatching_doc(2);
        install_doc_scoped_slot(&SLOT, Rc::new(|| 21u32) as Probe);
    }
    {
        let _a = push_dispatching_doc(1);
        clear_doc_scoped_slot(&SLOT);
    }
    log.push((read_as(1), read_as(2)));
    assert_eq!(
        log,
        [
            (Some(10), Some(20)),
            (Some(99), Some(99)),
            (None, None),
            (None, Some(21)),
        ]
    );
}
