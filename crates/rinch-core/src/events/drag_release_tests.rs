use super::*;
use std::cell::Cell;

// ── a swallowed release heals the drag (issue #189) ─────────────────────

/// A move that reports the primary button released ends the drag through
/// `on_cancel`, not `on_end`.
///
/// The release was never delivered — a native context menu, a modal dialog,
/// a window-manager grab, the pointer leaving a non-capturing surface — so
/// there is no trustworthy commit position. `on_end` is the commit callback;
/// firing it here would write a value taken from a pointer the user stopped
/// pressing at some unknown earlier point.
#[test]
fn a_move_with_the_button_released_cancels_the_drag_instead_of_committing() {
    let moves = Rc::new(Cell::new(0));
    let end_fired = Rc::new(Cell::new(false));
    let cancel_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

    let m = moves.clone();
    let e = end_fired.clone();
    let c = cancel_pos.clone();
    Drag::absolute()
        .on_move(move |_, _| m.set(m.get() + 1))
        .on_end(move |_, _| e.set(true))
        .on_cancel(move |x, y| c.set(Some((x, y))))
        .start();

    // One honest move with the button held.
    assert_eq!(
        update_drag_with_button(42.0, 17.0, PrimaryButton::Down),
        (true, false)
    );
    assert_eq!(moves.get(), 1);

    // The release was swallowed; the next move reports no button held.
    assert_eq!(
        update_drag_with_button(900.0, 900.0, PrimaryButton::Up),
        (false, false),
        "the healed move drives nothing, so the caller falls through to its \
         ordinary hover work"
    );

    assert_eq!(
        cancel_pos.get(),
        Some((42.0, 17.0)),
        "on_cancel receives the last coordinates actually delivered to \
         on_move — not the position of the phantom move that healed it"
    );
    assert!(!end_fired.get(), "a missed release must not commit");
    assert_eq!(moves.get(), 1, "and the phantom move never reached on_move");
    assert!(!Drag::is_active());
}

/// The heal is keyed on a *positive* report of release. A move that says the
/// button is still down, and a move from a backend that cannot see the
/// button state at all, both drive the drag exactly as before.
#[test]
fn a_drag_is_not_healed_while_the_button_is_still_down() {
    let moves: Rc<RefCell<Vec<(f32, f32)>>> = Rc::new(RefCell::new(Vec::new()));
    let cancel_fired = Rc::new(Cell::new(false));

    let m = moves.clone();
    let c = cancel_fired.clone();
    Drag::absolute()
        .on_move(move |x, y| m.borrow_mut().push((x, y)))
        .on_cancel(move |_, _| c.set(true))
        .start();

    assert_eq!(
        update_drag_with_button(1.0, 2.0, PrimaryButton::Down),
        (true, false)
    );
    // `update_drag` is exactly `PrimaryButton::Unknown` — the shape a
    // backend with no button state (desktop) calls, and never a heal.
    assert_eq!(
        update_drag_with_button(3.0, 4.0, PrimaryButton::Unknown),
        (true, false)
    );
    assert_eq!(update_drag(5.0, 6.0), (true, false));

    assert_eq!(*moves.borrow(), vec![(1.0, 2.0), (3.0, 4.0), (5.0, 6.0)]);
    assert!(!cancel_fired.get(), "nothing is ended on a guess");
    assert!(Drag::is_active(), "and the drag is still armed");

    finish_drag(5.0, 6.0);
}

/// Healing is idempotent: the moves that follow it — the rest of a session
/// of ordinary mouse motion with no button held — find nothing to end and
/// fire nothing a second time.
#[test]
fn healing_a_released_drag_happens_once_and_only_once() {
    let cancels = Rc::new(Cell::new(0));
    let ends = Rc::new(Cell::new(0));

    let c = cancels.clone();
    let e = ends.clone();
    Drag::absolute()
        .on_cancel(move |_, _| c.set(c.get() + 1))
        .on_end(move |_, _| e.set(e.get() + 1))
        .start();

    update_drag_with_button(10.0, 10.0, PrimaryButton::Up);
    assert_eq!(cancels.get(), 1);

    for _ in 0..5 {
        assert_eq!(
            update_drag_with_button(20.0, 20.0, PrimaryButton::Up),
            (false, false)
        );
    }
    // Nor does a release that finally does arrive resurrect a commit.
    finish_drag(20.0, 20.0);

    assert_eq!(cancels.get(), 1, "on_cancel fires once");
    assert_eq!(ends.get(), 0, "and on_end never");
    assert!(!Drag::is_active());
}

/// An `on_cancel` fired by the heal may re-enter the drag API freely: the
/// heal goes through `Drag::cancel`, which takes the state out and drops the
/// borrow before invoking user code.
#[test]
fn a_heal_may_re_enter_the_drag_api_from_on_cancel() {
    let saw_inactive = Rc::new(Cell::new(false));

    let saw = saw_inactive.clone();
    Drag::absolute()
        .on_cancel(move |_, _| {
            saw.set(!Drag::is_active());
            // Re-entrant queries and a re-cancel must not panic.
            let _ = Drag::start_context();
            Drag::cancel();
        })
        .start();

    update_drag_with_button(1.0, 1.0, PrimaryButton::Up);

    assert!(saw_inactive.get());
}

/// A second document reporting "no button held" is reporting about *its*
/// pointer, and must no more cancel this drag than drive it (issue #139).
///
/// The failure this guards is the mirror of the one #139 fixed for `on_end`:
/// two `RinchApp`s or two embedded `RinchContext`s on one thread share the
/// single `ACTIVE_DRAG` slot, and a bare hover in the *other* window — no
/// button anywhere near it, `buttons == 0` on every move — would otherwise
/// tear down a drag the user is actively holding in this one.
#[test]
fn another_documents_released_pointer_does_not_heal_this_documents_drag() {
    use crate::context::push_dispatching_doc;

    let cancel_fired = Rc::new(Cell::new(false));
    let end: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

    {
        let _a = push_dispatching_doc(1);
        let c = cancel_fired.clone();
        let e = end.clone();
        Drag::absolute()
            .on_cancel(move |_, _| c.set(true))
            .on_end(move |x, y| e.set(Some((x, y))))
            .start();
        update_drag_with_button(10.0, 20.0, PrimaryButton::Down);
    }

    {
        let _b = push_dispatching_doc(2);
        // B's pointer is merely hovering: buttons == 0 on every move.
        for _ in 0..3 {
            assert_eq!(
                update_drag_with_button(999.0, 999.0, PrimaryButton::Up),
                (false, false)
            );
        }
    }

    assert!(
        !cancel_fired.get(),
        "B's idle pointer must not tear down A's live drag"
    );

    // The counterfactual: A still owns it, and still commits it normally.
    {
        let _a = push_dispatching_doc(1);
        assert!(Drag::is_active());
        finish_drag(30.0, 40.0);
    }
    assert_eq!(end.get(), Some((30.0, 40.0)));
}

/// A drag armed outside any document — a timer armed from `main`, a menu
/// callback, or rinch-web's pointer stream after a press, which pushes no
/// marker (a gesture may cross roots, #2811) — belongs to nobody and stays
/// drivable by everybody.
#[test]
fn a_drag_armed_outside_any_dispatch_is_drivable_by_any_document() {
    use crate::context::push_dispatching_doc;

    let moves = Rc::new(Cell::new(0));
    let m = moves.clone();
    Drag::absolute()
        .on_move(move |_, _| m.set(m.get() + 1))
        .start();

    {
        let _some_doc = push_dispatching_doc(3);
        assert!(Drag::is_active());
        update_drag(1.0, 1.0);
    }
    update_drag(2.0, 2.0);

    assert_eq!(moves.get(), 2);
    Drag::cancel();
}

// ── a new drag ends the live one through on_cancel (issue #293) ─────────

/// Document B arming a drag while document A's is live ends A's drag
/// through `on_cancel` — it is not dropped with its teardown unrun.
///
/// One pointer, one drag: B's press means A's release was missed (the
/// pointer is grabbed to A's window while its button is held), so this is
/// the #189 ending — no trustworthy commit position, `on_cancel` with the
/// last position A actually delivered.
#[test]
fn a_drag_armed_in_another_document_cancels_the_live_one() {
    use crate::context::push_dispatching_doc;

    let a_cancel: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));
    let a_end = Rc::new(Cell::new(false));
    let b_end: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

    {
        let _a = push_dispatching_doc(1);
        let c = a_cancel.clone();
        let e = a_end.clone();
        Drag::absolute()
            .on_cancel(move |x, y| c.set(Some((x, y))))
            .on_end(move |_, _| e.set(true))
            .start();
        update_drag(13.0, 17.0);
    }
    {
        let _b = push_dispatching_doc(2);
        let e = b_end.clone();
        Drag::absolute()
            .on_end(move |x, y| e.set(Some((x, y))))
            .start();
    }

    assert_eq!(
        a_cancel.get(),
        Some((13.0, 17.0)),
        "A's teardown ran, at the last position A delivered"
    );
    {
        let _a = push_dispatching_doc(1);
        assert!(!Drag::is_active(), "A no longer has a drag");
        finish_drag(50.0, 50.0);
    }
    assert!(!a_end.get(), "and a superseded drag never commits");
    {
        let _b = push_dispatching_doc(2);
        assert!(Drag::is_active(), "B's drag is the live one");
        finish_drag(7.0, 9.0);
    }
    assert_eq!(b_end.get(), Some((7.0, 9.0)));
}

/// The same rule inside one document: a second press arming a drag while
/// one is live (its `MouseUp` was swallowed, #189) cancels the first.
#[test]
fn a_second_drag_in_the_same_document_cancels_the_first() {
    let cancels = Rc::new(Cell::new(0));
    let c = cancels.clone();
    Drag::absolute()
        .on_cancel(move |_, _| c.set(c.get() + 1))
        .start();
    update_drag(3.0, 4.0);
    Drag::absolute().start();
    assert_eq!(cancels.get(), 1, "the superseded drag's on_cancel ran once");
    assert!(Drag::is_active(), "and the new drag is armed");
    Drag::cancel();
    assert_eq!(cancels.get(), 1, "the new drag's end is not the old one's");
}

/// A superseded drag whose arming scope is gone is dropped silently, as
/// everywhere else: its `on_cancel` would read freed signals.
#[test]
fn superseding_an_abandoned_drag_does_not_run_its_cancel() {
    use crate::reactive::{Scope, Signal};

    let cancels = Rc::new(Cell::new(0));
    let scope = Scope::new();
    let c = cancels.clone();
    scope.run(|| {
        let owned = Signal::new(0);
        Drag::absolute()
            .on_cancel(move |_, _| {
                let _ = owned.get();
                c.set(c.get() + 1);
            })
            .start();
    });
    scope.dispose();

    Drag::absolute().start();
    assert_eq!(cancels.get(), 0);
    Drag::cancel();
}

/// `on_cancel` runs with the slot empty and may arm a drag of its own;
/// the start that superseded it still wins, and the drag the callback
/// armed is itself ended through its `on_cancel`, not dropped.
#[test]
fn a_superseded_drags_cancel_may_re_enter_start() {
    let inner_cancels = Rc::new(Cell::new(0));
    let saw_inactive = Rc::new(Cell::new(false));
    let ic = inner_cancels.clone();
    let saw = saw_inactive.clone();
    Drag::absolute()
        .on_cancel(move |_, _| {
            saw.set(!Drag::is_active());
            let ic = ic.clone();
            Drag::absolute()
                .on_cancel(move |_, _| ic.set(ic.get() + 1))
                .start();
        })
        .start();

    let outer_end = Rc::new(Cell::new(false));
    let oe = outer_end.clone();
    Drag::absolute().on_end(move |_, _| oe.set(true)).start();

    assert!(saw_inactive.get(), "on_cancel ran with no drag active");
    assert_eq!(
        inner_cancels.get(),
        1,
        "the re-armed drag was cancelled too"
    );
    finish_drag(0.0, 0.0);
    assert!(outer_end.get(), "the superseding drag is the live one");
}

/// A superseded drag's `on_cancel` runs under the owner of the component
/// that armed *that* drag, not the one whose press superseded it (review
/// of #942, F1). Otherwise state it creates belongs to the superseding
/// component and is freed when that one unmounts.
#[test]
fn a_superseded_drags_cancel_runs_under_its_own_owner() {
    use crate::reactive::{Scope, Signal};

    let stash: Rc<Cell<Option<Signal<i32>>>> = Rc::new(Cell::new(None));
    let st = stash.clone();
    Drag::absolute()
        .on_cancel(move |_, _| st.set(Some(Signal::new(7))))
        .start();
    let b = Scope::new();
    b.run(|| Drag::absolute().start());
    Drag::cancel();
    b.dispose();

    let sig = stash.take().expect("on_cancel ran");
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sig.get()));
    assert!(
        r.is_ok(),
        "A's on_cancel state must not be owned by B and freed with it"
    );
}

/// The same, for an owned drag: its `on_cancel` runs inside its own scope,
/// so what it creates is freed with *that* scope.
#[test]
fn a_superseded_owned_drags_cancel_runs_inside_its_scope() {
    use crate::reactive::{Scope, Signal, current_owner};

    let ran_in_a = Rc::new(Cell::new(false));
    let a = Scope::new();
    let r = ran_in_a.clone();
    let a_owner = a.run(current_owner);
    a.run(|| {
        Drag::absolute()
            .on_cancel(move |_, _| {
                let _ = Signal::new(0);
                r.set(current_owner() == a_owner);
            })
            .start();
    });
    let b = Scope::new();
    b.run(|| Drag::absolute().start());
    assert!(ran_in_a.get(), "on_cancel ran under the arming scope");
    Drag::cancel();
    b.dispose();
    a.dispose();
}

/// An `on_cancel` that always arms a fresh drag cannot make `start()` loop
/// forever (review of #942, F2): after `MAX_SUPERSEDE_PASSES` cancels the
/// leftover drag is dropped silently and the new drag is armed.
#[test]
fn a_self_rearming_cancel_does_not_loop_forever() {
    thread_local! { static N: Cell<u32> = const { Cell::new(0) }; }
    fn arm() {
        Drag::absolute()
            .on_cancel(|_, _| {
                let n = N.with(|n| {
                    n.set(n.get() + 1);
                    n.get()
                });
                assert!(n <= 1000, "start() looped {n} times");
                arm();
            })
            .start();
    }
    arm();
    let armed = Rc::new(Cell::new(false));
    let a = armed.clone();
    Drag::absolute().on_end(move |_, _| a.set(true)).start();
    assert_eq!(N.with(Cell::get), MAX_SUPERSEDE_PASSES as u32);
    finish_drag(0.0, 0.0);
    assert!(armed.get(), "the superseding drag is the live one");
}
