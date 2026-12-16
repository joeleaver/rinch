use super::*;
use crate::events::set_click_context;
use std::cell::Cell;

#[test]
fn test_cancel_fires_on_cancel_not_on_end() {
    let end_fired = Rc::new(Cell::new(false));
    let cancel_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

    let end = end_fired.clone();
    let cancel = cancel_pos.clone();
    Drag::absolute()
        .on_end(move |_, _| end.set(true))
        .on_cancel(move |x, y| cancel.set(Some((x, y))))
        .start();
    update_drag(42.0, 17.0);
    Drag::cancel();

    assert_eq!(cancel_pos.get(), Some((42.0, 17.0)));
    assert!(!end_fired.get());
    assert!(!Drag::is_active());
}

#[test]
fn test_cancel_before_any_move_delivers_start_position() {
    let cancel_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

    set_click_context(ClickContext {
        mouse_x: 10.0,
        mouse_y: 20.0,
        ..Default::default()
    });
    let cancel = cancel_pos.clone();
    Drag::absolute()
        .on_cancel(move |x, y| cancel.set(Some((x, y))))
        .start();
    Drag::cancel();

    assert_eq!(cancel_pos.get(), Some((10.0, 20.0)));
    set_click_context(ClickContext::default());
}

#[test]
fn test_cancel_percent_mode_delivers_percent_coords() {
    let cancel_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

    set_click_context(ClickContext {
        element_x: 0.0,
        element_y: 0.0,
        element_width: 100.0,
        element_height: 200.0,
        ..Default::default()
    });
    let cancel = cancel_pos.clone();
    Drag::percent()
        .on_cancel(move |x, y| cancel.set(Some((x, y))))
        .start();
    update_drag(25.0, 100.0);
    Drag::cancel();

    assert_eq!(cancel_pos.get(), Some((0.25, 0.5)));
    set_click_context(ClickContext::default());
}

#[test]
fn test_finish_fires_on_end_not_on_cancel() {
    let end_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));
    let cancel_fired = Rc::new(Cell::new(false));

    let end = end_pos.clone();
    let cancel = cancel_fired.clone();
    Drag::absolute()
        .on_end(move |x, y| end.set(Some((x, y))))
        .on_cancel(move |_, _| cancel.set(true))
        .start();
    finish_drag(5.0, 6.0);

    assert_eq!(end_pos.get(), Some((5.0, 6.0)));
    assert!(!cancel_fired.get());
    assert!(!Drag::is_active());
}

#[test]
fn test_cancel_with_no_active_drag_is_noop() {
    assert!(!Drag::is_active());
    Drag::cancel(); // must not panic
    assert!(!Drag::is_active());
}

#[test]
fn test_on_cancel_reentrancy_does_not_panic() {
    // The state is taken and the borrow released before on_cancel runs,
    // so the callback may query or re-cancel without panicking.
    let saw_inactive = Rc::new(Cell::new(false));

    let saw = saw_inactive.clone();
    Drag::absolute()
        .on_cancel(move |_, _| {
            saw.set(!Drag::is_active());
            Drag::cancel();
        })
        .start();
    Drag::cancel();

    assert!(saw_inactive.get());
}

/// A drag armed inside a component that is then unmounted mid-gesture is
/// dropped rather than driven (issue #141).
///
/// The callbacks close over the component's signals, which disposal has
/// freed, so `on_move` would panic on the first read — and `ACTIVE_DRAG` is
/// a process-lifetime global the dispose fixpoint cannot reach into.
#[test]
fn a_drag_whose_scope_was_disposed_stops_being_driven() {
    use crate::reactive::{Scope, Signal};

    let moves = Rc::new(Cell::new(0));
    let ends = Rc::new(Cell::new(0));

    let scope = Scope::new();
    let m = moves.clone();
    let e = ends.clone();
    scope.run(|| {
        let owned = Signal::new(0);
        Drag::absolute()
            .on_move(move |x, _| {
                // Reads freed state if this is allowed to run post-dispose.
                let _ = owned.get();
                m.set(m.get() + 1);
                owned.set(x as i32);
            })
            .on_end(move |_, _| e.set(e.get() + 1))
            .start();
    });

    assert!(Drag::is_active(), "the drag is armed");
    update_drag(10.0, 10.0);
    assert_eq!(moves.get(), 1, "and driven normally while mounted");

    scope.dispose();

    assert!(
        !Drag::is_active(),
        "an abandoned drag is not reported active"
    );
    update_drag(20.0, 20.0);
    finish_drag(20.0, 20.0);

    assert_eq!(moves.get(), 1, "no further on_move after the scope died");
    assert_eq!(ends.get(), 0, "and an abandoned drag must not commit");
}

/// `heal_missed_release` (issue #381) ends a live drag through `on_cancel`
/// at its last move, and never runs the `on_cancel` of a drag whose scope
/// was disposed — that belongs to the same dead component.
#[test]
fn healing_a_missed_release_cancels_a_live_drag_but_not_an_abandoned_one() {
    use crate::reactive::Scope;

    let cancels = Rc::new(RefCell::new(Vec::new()));
    let c = cancels.clone();
    Drag::absolute()
        .on_cancel(move |x, y| c.borrow_mut().push((x, y)))
        .start();
    update_drag(37.0, 91.0);
    assert!(heal_missed_release());
    assert_eq!(*cancels.borrow(), vec![(37.0, 91.0)]);
    assert!(!Drag::is_active());
    assert!(!heal_missed_release(), "nothing left to heal");

    let scope = Scope::new();
    let c = cancels.clone();
    scope.run(|| {
        Drag::absolute()
            .on_cancel(move |x, y| c.borrow_mut().push((x, y)))
            .start();
    });
    scope.dispose();
    assert!(!heal_missed_release());
    assert_eq!(
        cancels.borrow().len(),
        1,
        "an abandoned drag is dropped silently"
    );
}

/// The other half: a drag armed outside any render keeps app lifetime, so
/// an unrelated scope being disposed must not disturb it.
#[test]
fn a_drag_armed_outside_a_render_is_never_abandoned() {
    use crate::reactive::Scope;

    let moves = Rc::new(Cell::new(0));
    let m = moves.clone();
    Drag::absolute()
        .on_move(move |_, _| m.set(m.get() + 1))
        .start();

    // An unrelated component unmounts.
    Scope::new().dispose();

    assert!(Drag::is_active(), "an ownerless drag survives");
    update_drag(5.0, 5.0);
    assert_eq!(moves.get(), 1, "and is still driven");
    Drag::cancel();
}

// ── per-document routing (issue #139) ────────────────────────────────────

/// A drag armed while document A was dispatching is neither driven nor
/// committed by document B's events.
///
/// Both documents are live — this is not the #141 lifetime question. The
/// coordinates B delivers are in B's own window space, and `on_end` is the
/// *commit*, so an unscoped release over the second window writes a value
/// taken from a surface the user never touched.
#[test]
fn a_drag_is_not_driven_or_committed_by_another_document() {
    use crate::context::push_dispatching_doc;

    let moves: Rc<RefCell<Vec<(f32, f32)>>> = Rc::new(RefCell::new(Vec::new()));
    let end: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

    {
        let _a = push_dispatching_doc(1);
        let m = moves.clone();
        let e = end.clone();
        Drag::absolute()
            .on_move(move |x, y| m.borrow_mut().push((x, y)))
            .on_end(move |x, y| e.set(Some((x, y))))
            .start();
    }

    {
        let _b = push_dispatching_doc(2);
        assert!(
            !Drag::is_active(),
            "document B must not see another document's drag — is_active \
             gates hover, surface events and text selection in B"
        );
        assert!(
            Drag::start_context().is_none(),
            "nor may B read A's start context — every field of it (element \
             bounds, mouse position) is in A's window's coordinate space"
        );
        assert_eq!(update_drag(999.0, 999.0), (false, false));
        finish_drag(999.0, 999.0);
    }

    assert!(
        moves.borrow().is_empty(),
        "B's motion never reached on_move"
    );
    assert_eq!(end.get(), None, "and B's release never committed");

    // The counterfactual: A still owns it, still drives it, still commits it.
    {
        let _a = push_dispatching_doc(1);
        assert!(Drag::is_active(), "the drag is still A's, and still live");
        assert!(
            Drag::start_context().is_some(),
            "and A still reads its own start context"
        );
        assert_eq!(update_drag(10.0, 20.0), (true, false));
        finish_drag(30.0, 40.0);
    }
    assert_eq!(*moves.borrow(), vec![(10.0, 20.0)]);
    assert_eq!(end.get(), Some((30.0, 40.0)));
    assert!(!Drag::is_active());
}
