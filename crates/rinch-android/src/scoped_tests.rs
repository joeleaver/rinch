//! Tests for the owner-checked callback registries (`scoped.rs`).

use super::*;
use rinch_core::Signal;
use rinch_core::reactive::Scope;
use std::cell::Cell;

thread_local! {
    static SLOT: ScopedSlot<dyn Fn()> = const { ScopedSlot::new() };
    static LIST: ScopedList<dyn Fn()> = const { ScopedList::new() };
    static MAP: ScopedMap<u8, dyn Fn()> = ScopedMap::new();
    static ONCE: ScopedOnceMap<u8, u32> = ScopedOnceMap::new();
}

fn allocate_a_signal() -> Rc<dyn Fn()> {
    Rc::new(|| {
        let _owned = Signal::new(0u32);
    })
}

/// An ownerless callback has app lifetime, so what it allocates must not be
/// handed to whatever scope the drain happened to be nested inside — the
/// owner stack is not an ancestor chain, and that scope may unmount first.
#[test]
fn an_ownerless_callback_does_not_allocate_into_the_dispatching_scope() {
    // Deliberately not inside a `Scope::run`.
    SLOT.with(|slot| slot.install(allocate_a_signal()));

    let unrelated = Scope::new();
    let before = unrelated.owned_counts().signals;
    unrelated.run(|| {
        SLOT.with(|slot| slot.dispatch(|cb| cb()));
    });
    let after = unrelated.owned_counts().signals;

    assert_eq!(
        after, before,
        "an app-lifetime callback must not allocate into the scope that \
         happened to be ambient at dispatch"
    );
    unrelated.dispose();
}

/// A platform callback runs under the document and in the context root it
/// was registered in (issue #1032), as a timer does (#963) — a sensor
/// reading or an activity result arrives from the frame drain, under no
/// document, so an interceptor it registers or clears reached every
/// document on the thread. Dispatched from inside root 4 / document 2, off
/// the fixed point; a registration made outside any document answers none.
#[test]
fn a_callback_runs_under_the_document_and_root_that_registered_it() {
    type Seen = Rc<RefCell<Vec<(u64, Option<u64>)>>>;
    use rinch_core::{
        current_context_root, current_dispatching_doc, push_context_root, push_dispatching_doc,
    };

    let seen: Seen = Rc::new(RefCell::new(Vec::new()));
    let record = |s: Seen| -> Rc<dyn Fn()> {
        Rc::new(move || {
            s.borrow_mut()
                .push((current_context_root(), current_dispatching_doc()))
        })
    };
    {
        let _root = push_context_root(9);
        let _doc = push_dispatching_doc(1);
        SLOT.with(|slot| slot.install(record(seen.clone())));
        LIST.with(|list| list.install(record(seen.clone())));
    }
    LIST.with(|list| list.install(record(seen.clone())));
    {
        let _root = push_context_root(4);
        let _doc = push_dispatching_doc(2);
        SLOT.with(|slot| slot.dispatch(|cb| cb()));
        LIST.with(|list| list.dispatch(|cb| cb()));
        assert_eq!(
            (current_context_root(), current_dispatching_doc()),
            (4, Some(2))
        );
    }
    assert_eq!(
        *seen.borrow(),
        [(9, Some(1)), (9, Some(1)), (0, None)],
        "slot, then the list in registration order"
    );
    SLOT.with(|slot| slot.clear());
    LIST.with(|list| list.clear_for_test());
}

/// And the mirror image: a callback with an owner is attributed to *that*
/// scope, not to the one the dispatch is nested inside.
#[test]
fn a_callback_is_attributed_to_its_registering_scope_not_the_dispatching_one() {
    let registrar = Scope::new();
    registrar.run(|| MAP.with(|map| map.install(1, allocate_a_signal())));

    let dispatcher = Scope::new();
    let registrar_before = registrar.owned_counts().signals;
    let dispatcher_before = dispatcher.owned_counts().signals;
    dispatcher.run(|| {
        MAP.with(|map| map.dispatch(&1, |cb| cb()));
    });

    assert_eq!(
        registrar.owned_counts().signals,
        registrar_before + 1,
        "the registering scope must own what the callback allocates"
    );
    assert_eq!(
        dispatcher.owned_counts().signals,
        dispatcher_before,
        "the dispatching scope must own nothing the callback allocates"
    );
    registrar.dispose();
    dispatcher.dispose();
    // Leave no dead entry behind: `releasing_dead_entries_leaves_live_siblings_alone`
    // asserts an exact release count, and would see this one too on any
    // runner that shares a thread between tests.
    MAP.with(|map| map.remove(&1));
}

struct Reinstall;

impl Drop for Reinstall {
    fn drop(&mut self) {
        SLOT.with(|slot| slot.install(Rc::new(|| {})));
    }
}

/// The callback being displaced is user code, and its `Drop` may re-enter the
/// registry — an `Rc<WsHandle>`-alike, or anything that deregisters itself.
/// Dropping it inside the `borrow_mut` is a `BorrowMutError`.
#[test]
fn a_displaced_callback_may_reenter_the_slot_from_its_own_drop() {
    let guard = Reinstall;
    SLOT.with(|slot| {
        slot.install(Rc::new(move || {
            let _keep = &guard;
        }))
    });

    // Replacing it drops the first callback, whose `Drop` re-enters `install`.
    SLOT.with(|slot| slot.install(Rc::new(|| {})));

    assert!(
        SLOT.with(|slot| slot.is_installed()),
        "the slot must survive a displaced callback that re-enters it"
    );
    SLOT.with(|slot| slot.clear());
}

/// Whichever registration holds the slot now is the one that dispatches: an
/// earlier component unmounting must not reclaim a later one's callback.
#[test]
fn a_later_registration_survives_the_earlier_scopes_disposal() {
    let ran = Rc::new(Cell::new(false));
    let flag = ran.clone();

    let early = Scope::new();
    early.run(|| SLOT.with(|slot| slot.install(Rc::new(|| unreachable!()))));

    let late = Scope::new();
    late.run(|| {
        SLOT.with(|slot| {
            slot.install(Rc::new(move || flag.set(true)));
        })
    });

    early.dispose();
    SLOT.with(|slot| slot.dispatch(|cb| cb()));

    assert!(ran.get(), "the later registration must still dispatch");
    late.dispose();
    SLOT.with(|slot| slot.clear());
}

/// The sweep releases only what is dead, and reports how much.
#[test]
fn releasing_dead_entries_leaves_live_siblings_alone() {
    let live = Scope::new();
    live.run(|| MAP.with(|map| map.install(10, Rc::new(|| {}))));

    let dead = Scope::new();
    dead.run(|| MAP.with(|map| map.install(11, Rc::new(|| {}))));
    // Ownerless: app lifetime, must never be swept.
    MAP.with(|map| map.install(12, Rc::new(|| {})));

    dead.dispose();
    let released = MAP.with(|map| map.release_dead());

    assert_eq!(released, vec![11], "exactly the one dead entry");
    assert!(MAP.with(|map| map.contains(&10)), "the live entry stays");
    assert!(!MAP.with(|map| map.contains(&11)), "the dead entry goes");
    assert!(
        MAP.with(|map| map.contains(&12)),
        "an ownerless entry has app lifetime and must never be swept"
    );

    live.dispose();
    for key in [10, 11, 12] {
        MAP.with(|map| map.remove(&key));
    }
}

/// The released callbacks are user code, and their `Drop` runs *inside* the
/// sweep — re-registering at the key being released is exactly what a
/// restart looks like. The caller's response to a reported key is to power
/// that hardware down, so a key a live registration reclaimed must be
/// withheld. The keyed half of
/// [`a_displaced_callback_may_reenter_the_slot_from_its_own_drop`].
#[test]
fn a_key_a_live_registration_reclaimed_during_the_sweep_is_not_reported() {
    struct Reregister;

    impl Drop for Reregister {
        fn drop(&mut self) {
            // Ownerless, so app lifetime: this one must survive the sweep.
            MAP.with(|map| map.install(13, Rc::new(|| {})));
        }
    }

    let scope = Scope::new();
    scope.run(|| {
        let guard = Reregister;
        MAP.with(|map| {
            map.install(
                13,
                Rc::new(move || {
                    let _keep = &guard;
                }),
            )
        });
    });
    scope.dispose();

    assert!(
        MAP.with(|map| map.release_dead()).is_empty(),
        "a key a live registration reclaimed during the sweep must not be \
         reported as released"
    );
    assert!(
        MAP.with(|map| map.contains(&13)),
        "and that live registration must still be there"
    );
    MAP.with(|map| map.remove(&13));
}

/// A one-shot is removed *before* it is called, so it may register the next
/// step of a chain — even at its own key — without a double borrow.
#[test]
fn a_one_shot_may_register_at_its_own_key_from_inside_its_delivery() {
    let seen = Rc::new(Cell::new(0u32));
    let first = seen.clone();
    ONCE.with(|map| {
        map.install(
            20,
            Box::new(move |v| {
                first.set(v);
                let second = first.clone();
                ONCE.with(|map| map.install(20, Box::new(move |v| second.set(v))));
            }),
        )
    });

    assert_eq!(ONCE.with(|map| map.deliver(&20, 1)), Delivery::Ran);
    assert_eq!(ONCE.with(|map| map.deliver(&20, 2)), Delivery::Ran);
    assert_eq!(
        seen.get(),
        2,
        "the replacement must be installed and delivered"
    );
    assert_eq!(
        ONCE.with(|map| map.deliver(&20, 3)),
        Delivery::Unregistered,
        "a one-shot is removed on delivery"
    );
}

/// A one-shot whose component is gone is dropped undelivered, and says so —
/// the caller must not log it as "nothing was registered".
#[test]
fn a_dead_one_shot_reports_dropped_rather_than_unregistered() {
    let scope = Scope::new();
    scope.run(|| ONCE.with(|map| map.install(21, Box::new(|_| unreachable!()))));
    scope.dispose();

    assert_eq!(ONCE.with(|map| map.deliver(&21, 1)), Delivery::Dropped);
    assert_eq!(ONCE.with(|map| map.deliver(&21, 1)), Delivery::Unregistered);
}

// ── ScopedList (#599) ────────────────────────────────────────────────
//
// **These test `dispatch` directly, and they have to.** `intent.rs` sweeps
// with `release_dead` at the top of every drain, so by the time its
// `dispatch` runs there is nothing dead left to prune — measured: three
// separate mutants of `dispatch` (keep-and-call the dead, `has_live` as
// `is_empty`, swap-removal) all survived the intent-level suite, because
// the sweep had already removed the entry each of them needed to see.
// A consumer's convenience is not a reason for the template's own
// behaviour to go unpinned.

fn record(log: &Rc<RefCell<Vec<&'static str>>>, name: &'static str) -> Rc<dyn Fn()> {
    let sink = log.clone();
    Rc::new(move || sink.borrow_mut().push(name))
}

/// An entry stops firing once the component that registered it is gone,
/// and the others carry on.
#[test]
fn a_list_entry_stops_firing_once_its_scope_is_disposed() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    LIST.with(|list| list.install(record(&log, "live")));

    let scope = Scope::new();
    scope.run(|| LIST.with(|list| list.install(record(&log, "doomed"))));

    // Fail-first: prove the doomed one fires while its scope is alive.
    LIST.with(|list| list.dispatch(|cb| cb()));
    assert_eq!(log.borrow().as_slice(), ["live", "doomed"]);

    log.borrow_mut().clear();
    scope.dispose();
    LIST.with(|list| list.dispatch(|cb| cb()));
    assert_eq!(log.borrow().as_slice(), ["live"]);
    LIST.with(|list| list.clear_for_test());
}

/// A dispatch **removes** what it skips rather than merely stepping over
/// it. Leaving it would re-check it on every later event and keep alive
/// everything it captured — and nothing else in this registry would ever
/// let go of it.
#[test]
fn a_dispatch_prunes_the_entry_it_skips() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let scope = Scope::new();
    scope.run(|| LIST.with(|list| list.install(record(&log, "doomed"))));
    LIST.with(|list| list.install(record(&log, "live")));
    scope.dispose();

    assert_eq!(LIST.with(|list| list.len()), 2, "precondition: both held");
    LIST.with(|list| list.dispatch(|cb| cb()));
    assert_eq!(
        LIST.with(|list| list.len()),
        1,
        "the dead entry must be gone after a dispatch, not merely skipped"
    );
    LIST.with(|list| list.clear_for_test());
}

/// `has_live` is about liveness, not emptiness — the distinction a caller
/// that holds events back while nobody is listening depends on entirely.
#[test]
fn has_live_is_about_liveness_and_not_emptiness() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let scope = Scope::new();
    scope.run(|| LIST.with(|list| list.install(record(&log, "doomed"))));
    assert!(LIST.with(|list| list.has_live()), "precondition");

    scope.dispose();
    assert_eq!(
        LIST.with(|list| list.len()),
        1,
        "precondition: the dead entry is still held, so `is_empty` is false"
    );
    assert!(
        !LIST.with(|list| list.has_live()),
        "a list of nothing but dead entries is not a listener"
    );
    LIST.with(|list| list.clear_for_test());
}

/// Pruning must not reorder the survivors.
///
/// **Four entries, with the dead one second — and three is the fixed
/// point.** The cheap prune is a swap-removal, which moves the *last*
/// element into the hole; with `[live, dead, live]` the last element is
/// already the one that belongs in the hole, so the swap and an
/// order-preserving removal agree and the mutant survives. Measured: the
/// three-entry version of this fixture passed against a `swap_remove`
/// prune. With a fourth, the swap answers `first, fourth, third`.
#[test]
fn a_prune_during_dispatch_preserves_registration_order() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    LIST.with(|list| list.install(record(&log, "first")));

    let scope = Scope::new();
    scope.run(|| LIST.with(|list| list.install(record(&log, "second"))));
    LIST.with(|list| list.install(record(&log, "third")));
    LIST.with(|list| list.install(record(&log, "fourth")));
    scope.dispose();

    LIST.with(|list| list.dispatch(|cb| cb()));
    assert_eq!(
        log.borrow().as_slice(),
        ["first", "third", "fourth"],
        "removing the second entry must not bring the last one forward"
    );
    LIST.with(|list| list.clear_for_test());
}

/// What a list callback allocates belongs to the component that registered
/// it, not to whatever scope the dispatch is nested inside — the asymmetry
/// issue #183 records, and the reason `dispatch` runs each entry inside its
/// own `Registrant`.
#[test]
fn a_list_callback_is_attributed_to_its_registering_scope() {
    let registrar = Scope::new();
    registrar.run(|| LIST.with(|list| list.install(allocate_a_signal())));

    let dispatcher = Scope::new();
    let registrar_before = registrar.owned_counts().signals;
    let dispatcher_before = dispatcher.owned_counts().signals;
    dispatcher.run(|| {
        LIST.with(|list| list.dispatch(|cb| cb()));
    });

    assert_eq!(
        registrar.owned_counts().signals,
        registrar_before + 1,
        "the signal belongs to the component that registered the callback"
    );
    assert_eq!(
        dispatcher.owned_counts().signals,
        dispatcher_before,
        "and not to the one that happened to be ambient at dispatch"
    );
    registrar.dispose();
    dispatcher.dispose();
    LIST.with(|list| list.clear_for_test());
}

/// An ownerless registration keeps app lifetime — the rule that stops the
/// prune overshooting into every handler registered from `android_main`.
#[test]
fn an_ownerless_list_entry_keeps_app_lifetime() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    // Deliberately not inside a `Scope::run`.
    LIST.with(|list| list.install(record(&log, "app lifetime")));

    let unrelated = Scope::new();
    unrelated.run(|| {});
    unrelated.dispose();

    assert_eq!(LIST.with(|list| list.release_dead()), 0);
    LIST.with(|list| list.dispatch(|cb| cb()));
    assert_eq!(log.borrow().as_slice(), ["app lifetime"]);
    LIST.with(|list| list.clear_for_test());
}

/// The sweep frees the dead and leaves the living, for the case where no
/// event ever arrives to prune anything.
#[test]
fn releasing_dead_list_entries_leaves_live_siblings_alone() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    LIST.with(|list| list.install(record(&log, "live")));
    let scope = Scope::new();
    scope.run(|| LIST.with(|list| list.install(record(&log, "doomed"))));
    scope.dispose();

    assert_eq!(LIST.with(|list| list.release_dead()), 1, "one freed");
    assert_eq!(LIST.with(|list| list.len()), 1, "and one kept");
    LIST.with(|list| list.dispatch(|cb| cb()));
    assert_eq!(log.borrow().as_slice(), ["live"]);
    LIST.with(|list| list.clear_for_test());
}
