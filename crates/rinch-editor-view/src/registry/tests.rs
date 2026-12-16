use super::*;

/// A focused editor that is not registered gets no blink clock (#1149,
/// review of #1168): the arbiter keeps naming an unmounted editor until
/// the next key, and a clock made for it outlived its document.
#[test]
fn a_blink_tick_for_an_unregistered_editor_keeps_no_clock() {
    let dk = 9_101;
    assert!(crate::caret_blink_tick(dk, Some(99)).is_none());
    assert_eq!(crate::blink::target(dk), None, "a clock for no editor");
}

/// An editor that unregisters takes its document's blink clock with it
/// (#1149): it is what releases the clock of a context dropped with its
/// editor still focused.
#[test]
fn unregistering_the_blinking_editor_drops_its_clock() {
    let dk = 9_102;
    register_editor(dk, 5, crate::create_editor());
    crate::blink::set_target(dk, Some(5));
    unregister_editor(dk, 6);
    assert_eq!(
        crate::blink::target(dk),
        Some(5),
        "another editor's clock went"
    );
    unregister_editor(dk, 5);
    assert_eq!(
        crate::blink::target(dk),
        None,
        "the clock outlived its editor"
    );
}

/// The drag-select anchor is per-document (issue #139).
///
/// Container ids are per-document slab indices, so two documents on one
/// thread — a desktop window and its DevTools panel, two embedded
/// `RinchContext`s — routinely hold editors at the *same* container id.
/// Unkeyed, B applies A's anchor to B's own document, and any mouseup in B
/// silently ends the drag-select the user is still making in A.
#[test]
fn a_drag_select_belongs_to_the_document_that_began_it() {
    let (dk_a, dk_b) = (11, 22);
    end_drag(None); // defensive: the slot is thread-local, but reset it anyway

    begin_drag(Some(dk_a), 7, 3);
    assert_eq!(
        drag_anchor(Some(dk_b)),
        None,
        "another document must not see A's drag-select"
    );
    assert_eq!(
        drag_anchor(Some(dk_a)),
        Some((7, 3)),
        "…while A itself still does"
    );

    end_drag(Some(dk_b));
    assert_eq!(
        drag_anchor(Some(dk_a)),
        Some((7, 3)),
        "and B's mouseup must not end A's drag-select"
    );

    end_drag(Some(dk_a));
    assert_eq!(drag_anchor(Some(dk_a)), None, "A's own mouseup ends it");
}

/// Two documents may drag-select **at once**, and neither one's mousedown
/// disturbs the other's anchor (issue #139).
///
/// Scoping only the *reads* would be half a fix: with a single shared slot
/// B's mousedown still overwrites the anchor A is dragging from, and A's
/// mouseup can then no longer clear the entry — because A no longer owns it
/// — so B's stale anchor outlives its own gesture and A's is simply gone.
#[test]
fn two_documents_drag_select_without_disturbing_each_other() {
    let (dk_a, dk_b) = (33, 44);
    end_drag(None);

    begin_drag(Some(dk_a), 7, 3);
    begin_drag(Some(dk_b), 7, 90); // same container id — per-document slab indices collide

    assert_eq!(
        drag_anchor(Some(dk_a)),
        Some((7, 3)),
        "B's mousedown must not overwrite the anchor A is still dragging from"
    );
    assert_eq!(drag_anchor(Some(dk_b)), Some((7, 90)), "…nor B's own");

    end_drag(Some(dk_a));
    assert_eq!(drag_anchor(Some(dk_a)), None, "A's mouseup ends A's");
    assert_eq!(
        drag_anchor(Some(dk_b)),
        Some((7, 90)),
        "and leaves B's, whose mouseup has not happened yet"
    );

    end_drag(Some(dk_b));
    assert_eq!(drag_anchor(Some(dk_b)), None);
}

/// A runtime with one page-wide pointer stream (rinch-web) passes `None`
/// throughout and keeps the old unscoped behaviour: its single document-level
/// mouseup listener has no container in hand and must still end whatever is
/// in flight.
#[test]
fn an_unkeyed_drag_select_stays_drivable_by_anyone() {
    end_drag(None);

    begin_drag(None, 4, 9);
    assert_eq!(drag_anchor(None), Some((4, 9)));
    assert_eq!(
        drag_anchor(Some(11)),
        Some((4, 9)),
        "an unowned drag-select is readable by any document"
    );

    end_drag(None);
    assert_eq!(drag_anchor(None), None);
}
