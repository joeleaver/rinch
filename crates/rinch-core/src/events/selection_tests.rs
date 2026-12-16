use super::*;
use crate::events::*;

use crate::reactive::{Scope, Signal};
use std::cell::{Cell, RefCell};

fn one_range() -> Vec<(u64, usize, usize)> {
    vec![(1, 2, 3)]
}

/// #183: a selection callback that captured its component's state must not
/// survive the component.
#[test]
fn a_selection_callback_registered_in_a_scope_is_released_when_the_scope_disposes() {
    clear_selection_callback();
    let scope = Scope::new();
    scope.run(|| set_selection_callback(|_| one_range()));
    assert_eq!(
        dispatch_selection(SelectionAction::QueryRanges),
        one_range(),
        "the callback is live while its scope is"
    );

    scope.dispose();
    assert!(
        dispatch_selection(SelectionAction::QueryRanges).is_empty(),
        "disposing the owning scope must release the selection callback"
    );
}

#[test]
fn a_selection_sync_callback_registered_in_a_scope_is_released_when_the_scope_disposes() {
    clear_selection_callback();
    clear_selection_sync_callback();
    let ran = Rc::new(Cell::new(false));
    let flag = ran.clone();
    let scope = Scope::new();
    scope.run(move || {
        set_selection_sync_callback(move |_| flag.set(true));
    });
    fire_selection_sync();
    assert!(ran.get(), "the sync callback is live while its scope is");
    ran.set(false);

    scope.dispose();
    fire_selection_sync();
    assert!(
        !ran.get(),
        "disposing the owning scope must release the sync callback"
    );
}

/// An earlier component unmounting must not clear a *later* component's
/// callback — the cleanup only reclaims the slot it still owns.
#[test]
fn an_earlier_scopes_cleanup_does_not_clobber_a_later_selection_callback() {
    clear_selection_callback();
    clear_selection_sync_callback();

    let first = Scope::new();
    first.run(|| {
        set_selection_callback(|_| Vec::new());
        set_selection_sync_callback(|_| {});
    });

    let synced = Rc::new(Cell::new(false));
    let flag = synced.clone();
    let second = Scope::new();
    second.run(move || {
        set_selection_callback(|_| one_range());
        set_selection_sync_callback(move |_| flag.set(true));
    });

    first.dispose();
    assert_eq!(
        dispatch_selection(SelectionAction::QueryRanges),
        one_range(),
        "the second callback must survive the first scope's disposal"
    );
    fire_selection_sync();
    assert!(synced.get(), "and so must the second sync callback");

    second.dispose();
    assert!(dispatch_selection(SelectionAction::QueryRanges).is_empty());
}

/// Registering outside any render has no owner, so nothing releases it.
#[test]
fn a_selection_callback_registered_with_no_ambient_owner_lives_on() {
    clear_selection_callback();
    set_selection_callback(|_| one_range());
    Scope::new().dispose();
    assert_eq!(
        dispatch_selection(SelectionAction::QueryRanges),
        one_range(),
        "an ownerless callback keeps app lifetime"
    );
    clear_selection_callback();
}

/// The #183 shape for this registry: the callback reads a signal its
/// component owned, and disposal freed it.
#[test]
fn a_released_selection_callback_does_not_read_its_components_freed_signal() {
    clear_selection_callback();
    let scope = Scope::new();
    let node = scope.run(|| {
        let node = Signal::new(1u64);
        set_selection_callback(move |_| vec![(node.get(), 2, 3)]);
        node
    });
    assert_eq!(
        dispatch_selection(SelectionAction::QueryRanges),
        one_range()
    );

    scope.dispose();
    assert!(!node.is_alive(), "disposal freed the component's signal");
    assert!(
        dispatch_selection(SelectionAction::QueryRanges).is_empty(),
        "a released callback must not read its component's freed state"
    );
}

// ── per-document routing (issue #478) ────────────────────────────────────

/// Two documents on one thread each keep their own selection callback:
/// each document's queries answer from its own document, not from
/// whichever registered last.
#[test]
fn two_documents_selection_callbacks_coexist_and_route_by_dispatching_document() {
    use crate::context::push_dispatching_doc;

    clear_selection_callback();
    {
        let _a = push_dispatching_doc(1);
        set_selection_callback(|_| vec![(1, 0, 0)]);
    }
    {
        let _b = push_dispatching_doc(2);
        set_selection_callback(|_| vec![(2, 0, 0)]);
    }

    {
        let _a = push_dispatching_doc(1);
        assert_eq!(
            dispatch_selection(SelectionAction::QueryRanges),
            vec![(1, 0, 0)],
            "doc 1's query answers from doc 1's callback — doc 2's \
             registration must not displace it"
        );
    }
    {
        let _b = push_dispatching_doc(2);
        assert_eq!(
            dispatch_selection(SelectionAction::QueryRanges),
            vec![(2, 0, 0)]
        );
    }

    {
        let _a = push_dispatching_doc(1);
        clear_selection_callback();
    }
    {
        let _b = push_dispatching_doc(2);
        clear_selection_callback();
    }
    assert!(dispatch_selection(SelectionAction::QueryRanges).is_empty());
}

/// Same for the sync slot: mouseup in one document must not notify the
/// other document's editor.
#[test]
fn two_documents_selection_sync_callbacks_coexist_and_route_by_dispatching_document() {
    use crate::context::push_dispatching_doc;

    clear_selection_callback();
    clear_selection_sync_callback();
    let hits: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));

    {
        let _a = push_dispatching_doc(1);
        let h = hits.clone();
        set_selection_sync_callback(move |_| h.borrow_mut().push("doc1"));
    }
    {
        let _b = push_dispatching_doc(2);
        let h = hits.clone();
        set_selection_sync_callback(move |_| h.borrow_mut().push("doc2"));
    }

    {
        let _a = push_dispatching_doc(1);
        fire_selection_sync();
    }
    assert_eq!(
        *hits.borrow(),
        vec!["doc1"],
        "doc 1's mouseup notifies doc 1's editor, not doc 2's"
    );
    {
        let _b = push_dispatching_doc(2);
        fire_selection_sync();
    }
    assert_eq!(*hits.borrow(), vec!["doc1", "doc2"]);

    {
        let _a = push_dispatching_doc(1);
        clear_selection_sync_callback();
    }
    {
        let _b = push_dispatching_doc(2);
        clear_selection_sync_callback();
    }
}

/// The saved snapshot is per document too: doc 2's PointerDown saving its
/// own selection must not clobber the snapshot doc 1's toolbar command is
/// about to fall back to.
#[test]
fn each_documents_selection_snapshot_survives_the_other_documents_save() {
    use crate::context::push_dispatching_doc;

    clear_selection_callback();
    {
        let _a = push_dispatching_doc(1);
        set_selection_callback(|_| vec![(1, 10, 20)]);
        save_selection_snapshot();
    }
    {
        let _b = push_dispatching_doc(2);
        set_selection_callback(|_| vec![(2, 30, 40)]);
        save_selection_snapshot();
    }

    {
        let _a = push_dispatching_doc(1);
        assert_eq!(
            get_saved_selection(),
            vec![(1, 10, 20)],
            "doc 1's snapshot is doc 1's selection — doc 2's save must not \
             overwrite it"
        );
    }
    {
        let _b = push_dispatching_doc(2);
        assert_eq!(get_saved_selection(), vec![(2, 30, 40)]);
    }

    {
        let _a = push_dispatching_doc(1);
        clear_selection_snapshot();
        clear_selection_callback();
    }
    {
        let _b = push_dispatching_doc(2);
        assert_eq!(
            get_saved_selection(),
            vec![(2, 30, 40)],
            "clearing doc 1's snapshot leaves doc 2's in place"
        );
        clear_selection_snapshot();
        clear_selection_callback();
    }
    assert!(get_saved_selection().is_empty());
}

/// A snapshot saved outside any dispatch (from `main`, or page script
/// outside any rinch-web root) is the fallback every
/// document reads: the pre-#478 behaviour of this family rests on it.
///
/// Kills: dropping `get_saved_selection`'s fallback to the ownerless
/// entry (found open by review mutation on #498).
#[test]
fn a_snapshot_saved_outside_any_dispatch_is_the_fallback_every_document_reads() {
    use crate::context::push_dispatching_doc;

    clear_selection_callback();
    set_selection_callback(|_| vec![(9, 5, 8)]);
    save_selection_snapshot(); // no marker: fills the ownerless entry

    assert_eq!(
        get_saved_selection(),
        vec![(9, 5, 8)],
        "a read outside any dispatch reaches the ownerless snapshot"
    );
    {
        let _a = push_dispatching_doc(1);
        assert_eq!(
            get_saved_selection(),
            vec![(9, 5, 8)],
            "a document with no snapshot of its own falls back to the \
             ownerless one"
        );
    }

    clear_selection_snapshot();
    clear_selection_callback();
    assert!(get_saved_selection().is_empty());
}

/// The snapshot's clear resolves exactly like its read — the hand-rolled
/// copy of the rule (see [`SnapshotMap`]) must stay in step with
/// `clear_doc_scoped_slot`: from a document's dispatch with no snapshot of
/// its own it removes the ownerless one a read would reach, and when the
/// document HAS its own it removes exactly that one, leaving the ownerless
/// snapshot for everyone else.
///
/// Kills: a raw-ambient-key clear (the fallback arm dropped), and a clear
/// that takes the ownerless entry besides the document's own (both found
/// open by review mutation on #498).
#[test]
fn clearing_a_snapshot_from_a_documents_dispatch_resolves_like_the_read() {
    use crate::context::push_dispatching_doc;

    // Arm 1: no snapshot of its own — the clear reaches the ownerless one.
    clear_selection_callback();
    set_selection_callback(|_| vec![(9, 5, 8)]);
    save_selection_snapshot();
    {
        let _a = push_dispatching_doc(1);
        clear_selection_snapshot();
    }
    assert!(
        get_saved_selection().is_empty(),
        "the ownerless snapshot a doc-1 read would have reached is the one \
         cleared"
    );
    clear_selection_callback();

    // Arm 2: with a snapshot of its own, the clear takes only that one.
    set_selection_callback(|_| vec![(9, 5, 8)]);
    save_selection_snapshot(); // the ownerless entry again
    {
        let _a = push_dispatching_doc(1);
        set_selection_callback(|_| vec![(1, 0, 3)]);
        save_selection_snapshot(); // doc 1's own
        clear_selection_snapshot(); // removes doc 1's, not the ownerless one
        clear_selection_callback();
    }
    assert_eq!(
        get_saved_selection(),
        vec![(9, 5, 8)],
        "the ownerless snapshot survives a document clearing its own"
    );

    clear_selection_snapshot();
    clear_selection_callback();
    assert!(get_saved_selection().is_empty());
}

/// The dispatch must not hold the slot's borrow across user code.
#[test]
fn a_selection_callback_may_reenter_from_inside_dispatch() {
    clear_selection_callback();
    set_selection_callback(|_| {
        set_selection_callback(|_| Vec::new());
        one_range()
    });

    assert_eq!(
        dispatch_selection(SelectionAction::QueryRanges),
        one_range()
    );
    assert!(
        dispatch_selection(SelectionAction::QueryRanges).is_empty(),
        "the replacement installed from inside dispatch is now live"
    );
    clear_selection_callback();
}

/// Same for the sync slot.
#[test]
fn a_selection_sync_callback_may_reenter_from_inside_dispatch() {
    clear_selection_callback();
    clear_selection_sync_callback();
    let replaced = Rc::new(Cell::new(false));
    let flag = replaced.clone();
    set_selection_sync_callback(move |_| {
        let flag = flag.clone();
        set_selection_sync_callback(move |_| flag.set(true));
    });

    fire_selection_sync();
    assert!(!replaced.get());
    fire_selection_sync();
    assert!(replaced.get(), "the replacement ran on the next fire");
    clear_selection_sync_callback();
}

// ── Releases and the focus request, in posting order ──────────────────

const DOC: u64 = 0xF0C5;
const ROOT: u64 = 90;

fn drain_all() {
    let _ = take_pending_focus_steps(DOC, true);
    let _ = take_pending_focus_steps(DOC + 1, true);
}

#[test]
fn a_focus_then_a_release_come_out_in_that_order() {
    drain_all();
    post_focus_request(DOC, FocusRequest::Node(7));
    post_release_request(DOC, 7);
    assert_eq!(
        take_pending_focus_steps(DOC, true),
        vec![
            FocusStep::Request(FocusRequest::Node(7)),
            FocusStep::Release(7)
        ]
    );
    assert!(take_pending_focus_steps(DOC, true).is_empty(), "consumed");
}

#[test]
fn a_release_then_a_focus_come_out_in_that_order() {
    drain_all();
    post_release_request(DOC, 7);
    post_focus_request(DOC, FocusRequest::Node(7));
    assert_eq!(
        take_pending_focus_steps(DOC, true),
        vec![
            FocusStep::Release(7),
            FocusStep::Request(FocusRequest::Node(7))
        ]
    );
}

#[test]
fn releases_accumulate_and_a_later_request_replaces_only_the_request() {
    drain_all();
    post_focus_request(DOC, FocusRequest::Node(1));
    post_release_request(DOC, 2);
    post_release_request(DOC, 3);
    post_focus_request(DOC, FocusRequest::Node(4));
    assert_eq!(
        take_pending_focus_steps(DOC, true),
        vec![
            FocusStep::Release(2),
            FocusStep::Release(3),
            FocusStep::Request(FocusRequest::Node(4))
        ],
        "the first request is replaced, as before; neither release is"
    );
}

#[test]
fn another_documents_work_is_left_for_it() {
    drain_all();
    post_release_request(DOC + 1, 5);
    post_focus_request(DOC + 1, FocusRequest::Node(6));
    assert!(take_pending_focus_steps(DOC, true).is_empty());
    assert_eq!(
        take_pending_focus_steps(DOC + 1, true),
        vec![
            FocusStep::Release(5),
            FocusStep::Request(FocusRequest::Node(6))
        ]
    );
}

#[test]
fn a_request_that_needs_layout_holds_back_the_releases_around_it() {
    drain_all();
    let into = FocusRequest::Into(ROOT, crate::dom::FocusIntoPolicy::FirstFocusable);
    post_release_request(DOC, 1);
    post_focus_request(DOC, into);
    post_release_request(DOC, 2);
    assert!(
        take_pending_focus_steps(DOC, false).is_empty(),
        "no layout yet: nothing is taken"
    );
    assert_eq!(
        take_pending_focus_steps(DOC, true),
        vec![
            FocusStep::Release(1),
            FocusStep::Request(into),
            FocusStep::Release(2)
        ]
    );
}

#[test]
fn take_pending_focus_request_leaves_the_releases() {
    drain_all();
    post_release_request(DOC, 1);
    post_focus_request(DOC, FocusRequest::Node(2));
    assert_eq!(take_pending_focus_request(DOC), Some(FocusRequest::Node(2)));
    assert_eq!(
        take_pending_focus_steps(DOC, true),
        vec![FocusStep::Release(1)]
    );
}
