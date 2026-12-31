//! Tests for the dismiss stack and key handlers (`dismiss.rs`).

use super::super::key_entries::*;
use super::*;
use crate::context::push_dispatching_doc;
use crate::reactive::{Scope, Signal};
use std::cell::{Cell as StdCell, RefCell};

/// Every test shares one thread-local stack, and `cargo test` reuses
/// threads. Start from empty so an earlier test's leaked handle cannot
/// answer this one's Escape.
fn clear_stack() {
    let reaped = STACK.with_mut(|s| std::mem::take(&mut **s));
    drop(reaped);
}

/// A handler that records that it ran and consumes when `open`.
fn recorder(open: bool) -> (Rc<StdCell<u32>>, impl Fn() -> bool) {
    let hits = Rc::new(StdCell::new(0u32));
    let h = hits.clone();
    (hits, move || {
        h.set(h.get() + 1);
        open
    })
}

#[test]
fn the_topmost_open_handler_consumes_and_the_ones_below_are_not_asked() {
    clear_stack();
    let (outer_hits, outer) = recorder(true);
    let (inner_hits, inner) = recorder(true);
    let _outer = push_dismiss_handler(0, outer);
    let _inner = push_dismiss_handler(0, inner);

    assert!(dispatch_dismiss(), "an open handler consumes Escape");
    assert_eq!(inner_hits.get(), 1, "the topmost handler is asked");
    assert_eq!(
        outer_hits.get(),
        0,
        "a consumed key must not reach the handler below — LIFO, not broadcast"
    );
}

/// The fixed point this whole module exists to avoid: ask the stack from the
/// *front* and the two-modal case still looks right whenever both are open,
/// because either answer closes *a* modal. It only diverges when the outer
/// one is closed, which is the case a front-to-back scan gets wrong — and
/// the case `Modal`'s "stays mounted while closed" makes ordinary.
#[test]
fn a_closed_handler_is_passed_over_rather_than_consuming() {
    clear_stack();
    let (closed_hits, closed) = recorder(false);
    let (open_hits, open) = recorder(true);
    let _closed_below = push_dismiss_handler(0, closed);
    let _open_above = push_dismiss_handler(0, open);

    assert!(dispatch_dismiss());
    assert_eq!(open_hits.get(), 1);
    assert_eq!(closed_hits.get(), 0, "the open one above it consumed first");

    clear_stack();
    let (closed_hits, closed) = recorder(false);
    let (open_hits, open) = recorder(true);
    let _open_below = push_dismiss_handler(0, open);
    let _closed_above = push_dismiss_handler(0, closed);

    assert!(dispatch_dismiss());
    assert_eq!(closed_hits.get(), 1, "the closed one is asked first");
    assert_eq!(
        open_hits.get(),
        1,
        "and declining passes the key down to the open one below"
    );
}

#[test]
fn a_stack_of_closed_handlers_leaves_the_key_to_the_app() {
    clear_stack();
    let (hits, closed) = recorder(false);
    let _a = push_dismiss_handler(0, closed);
    let (_hits_b, closed_b) = recorder(false);
    let _b = push_dismiss_handler(0, closed_b);

    assert!(
        !dispatch_dismiss(),
        "nothing consumed it, so the app still sees Escape"
    );
    assert_eq!(hits.get(), 1, "both were asked");
}

#[test]
fn dropping_the_handle_releases_the_handler() {
    clear_stack();
    let (hits, open) = recorder(true);
    let handle = push_dismiss_handler(0, open);
    assert!(dispatch_dismiss());
    assert_eq!(hits.get(), 1);

    drop(handle);
    assert!(!dispatch_dismiss(), "a released handler is not asked");
    assert_eq!(hits.get(), 1);
    assert_eq!(dismiss_handler_count(), 0, "and its entry is gone");
}

/// Liveness is not redundant with the handle: a handler whose handle was
/// leaked (or outlived by its component's state) must still stop being
/// asked, because it closes over signals the component already freed.
/// This is the #183 rule, and it is what the handle alone cannot give.
#[test]
fn a_handler_whose_scope_was_disposed_is_never_run_and_does_not_block_the_one_below() {
    clear_stack();
    let (below_hits, below) = recorder(true);
    let _below = push_dismiss_handler(0, below);

    let (doomed_hits, doomed) = recorder(true);
    let scope = Scope::new();
    // Leak the handle deliberately: the point is that liveness alone is
    // enough, with nothing eagerly removing the entry.
    let leaked = scope.run(|| push_dismiss_handler(0, doomed));
    std::mem::forget(leaked);
    assert_eq!(dismiss_handler_count(), 2);

    scope.dispose();
    assert!(
        dispatch_dismiss(),
        "the disposed handler must not swallow the key"
    );
    assert_eq!(
        doomed_hits.get(),
        0,
        "a disposed component's handler never runs"
    );
    assert_eq!(
        below_hits.get(),
        1,
        "the key falls through to the one below"
    );
    assert_eq!(
        dismiss_handler_count(),
        1,
        "and the dead entry is reaped as it is passed"
    );
}

/// The actual #183 shape: the handler reads a signal its component owns.
/// Reading a freed signal panics, so "never run again" is load-bearing.
#[test]
fn a_disposed_handlers_freed_signal_is_never_read() {
    clear_stack();
    let scope = Scope::new();
    let leaked = scope.run(|| {
        let open = Signal::new(true);
        push_dismiss_handler(0, move || open.get())
    });
    std::mem::forget(leaked);
    scope.dispose();
    assert!(!dispatch_dismiss(), "would panic on a freed signal");
}

/// The handler runs inside its own scope, so whatever it allocates belongs
/// to the component rather than to whatever the event loop was doing.
#[test]
fn a_handler_runs_with_its_own_scope_as_the_ambient_owner() {
    clear_stack();
    let scope = Scope::new();
    let seen = Rc::new(StdCell::new(false));
    let s = seen.clone();
    let owner = scope.run(current_owner).expect("a live scope");
    let handle = scope.run(|| {
        push_dismiss_handler(0, move || {
            s.set(current_owner().is_some_and(|o| o == owner));
            true
        })
    });
    assert!(dispatch_dismiss());
    assert!(seen.get(), "the handler's ambient owner is its own scope");
    drop(handle);
}

/// #134/#139: two documents on one thread share this stack. One document's
/// Escape must not close the other's modal.
#[test]
fn another_documents_escape_does_not_reach_this_documents_overlay() {
    clear_stack();
    let (doc_one_hits, one) = recorder(true);
    let _one = push_dismiss_handler(1, one);

    {
        let _dispatching = push_dispatching_doc(2);
        assert!(
            !dispatch_dismiss(),
            "document 2's Escape must not close document 1's overlay"
        );
    }
    assert_eq!(doc_one_hits.get(), 0);

    {
        let _dispatching = push_dispatching_doc(1);
        assert!(dispatch_dismiss(), "its own document's Escape does");
    }
    assert_eq!(doc_one_hits.get(), 1);
}

/// Both halves of the permissive rule: a handler registered with no document
/// serves every document (a headless host, a test), and a dispatch with no
/// document reaches every handler (rinch-web's key on no root, #2811).
#[test]
fn a_document_less_registration_or_dispatch_stays_permissive() {
    clear_stack();
    let (hits, open) = recorder(true);
    let _ownerless = push_dismiss_handler(0, open);
    {
        let _dispatching = push_dispatching_doc(7);
        assert!(dispatch_dismiss(), "doc 0 is the no-document sentinel");
    }
    assert_eq!(hits.get(), 1);

    clear_stack();
    let (hits, open) = recorder(true);
    let _in_doc_7 = push_dismiss_handler(7, open);
    assert!(
        dispatch_dismiss(),
        "a dispatch outside any document reaches every handler"
    );
    assert_eq!(hits.get(), 1);
}

/// Closing an overlay unmounts it, which drops its handle from *inside* the
/// handler. A borrow held across the call would make that a `BorrowMutError`.
#[test]
fn a_handler_may_release_itself_while_it_runs() {
    clear_stack();
    let slot: Rc<RefCell<Option<DismissHandle>>> = Rc::new(RefCell::new(None));
    let s = slot.clone();
    let handle = push_dismiss_handler(0, move || {
        s.borrow_mut().take();
        true
    });
    *slot.borrow_mut() = Some(handle);

    assert!(dispatch_dismiss());
    assert_eq!(
        dismiss_handler_count(),
        0,
        "the handler released itself from inside its own call"
    );
    assert!(!dispatch_dismiss());
}

/// And the other re-entrant direction: a handler that opens a new overlay.
#[test]
fn a_handler_may_push_a_new_handler_while_it_runs() {
    clear_stack();
    let slot: Rc<RefCell<Vec<DismissHandle>>> = Rc::new(RefCell::new(Vec::new()));
    let s = slot.clone();
    let first = push_dismiss_handler(0, move || {
        s.borrow_mut().push(push_dismiss_handler(0, || true));
        true
    });
    assert!(dispatch_dismiss());
    assert_eq!(dismiss_handler_count(), 2);
    drop(first);
    drop(slot);
    assert_eq!(dismiss_handler_count(), 0);
}

// ------------------------------------------------ key handlers (#434)

use crate::dom::mock::MockDomDocument;
use crate::dom::{DomDocument, DomTree, NodeHandle};
use crate::events::{KeyEventData, KeyEventKind, dispatch_keyboard_event};

fn press(key: &str) -> KeyEventData {
    KeyEventData::new(key, key)
}

/// A mock document holding `body > owner > inner` and `body > other`, with
/// `inner` focused — the shape of a combobox (owner = the component root,
/// inner = its trigger) beside another field.
struct Doc {
    _doc: Rc<RefCell<MockDomDocument>>,
    owner: NodeHandle,
    inner: NodeHandle,
    other: NodeHandle,
}

fn doc() -> Doc {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let dyn_doc: Rc<RefCell<dyn DomDocument>> = doc.clone();
    let weak = Rc::downgrade(&dyn_doc);
    let (owner, inner, other) = {
        let mut d = doc.borrow_mut();
        let body = d.body();
        let owner = d.create_element("div");
        let inner = d.create_element("div");
        let other = d.create_element("input");
        d.append_child(body, owner);
        d.append_child(owner, inner);
        d.append_child(body, other);
        (owner, inner, other)
    };
    let h = |id| NodeHandle::new(id, weak.clone());
    let doc_out = Doc {
        owner: h(owner),
        inner: h(inner),
        other: h(other),
        _doc: doc,
    };
    doc_out.inner.focus();
    doc_out
}

/// **#803.** An entry anchored *inside* another entry's anchor is asked
/// first, even though it was pushed first — `Modal { Popover { … } }`
/// renders, and registers, the popover before the modal. Both are open, so
/// the fixture counts which one answered: "something closed" passes
/// against LIFO too. A third, unrelated entry pushed later (`other`, a
/// sibling) still goes first: the DOM order replaces LIFO only between
/// entries it relates.
#[test]
fn an_entry_anchored_inside_another_is_asked_before_it_whatever_the_push_order() {
    clear_stack();
    let d = doc();
    let (inner_hits, inner_f) = recorder(true);
    let (outer_hits, outer_f) = recorder(true);
    let _inner = push_dismiss_handler_within(&d.inner, inner_f);
    let _outer = push_dismiss_handler_within(&d.owner, outer_f);

    assert!(dispatch_dismiss());
    assert_eq!(inner_hits.get(), 1, "the overlay inside answers Escape");
    assert_eq!(outer_hits.get(), 0, "and the one around it does not");

    // An unrelated entry pushed later keeps LIFO's place on top.
    let (other_hits, other_f) = recorder(true);
    let _other = push_dismiss_handler_within(&d.other, other_f);
    assert!(dispatch_dismiss());
    assert_eq!(other_hits.get(), 1, "the later, unrelated entry goes first");
    assert_eq!(inner_hits.get(), 1);
    assert_eq!(outer_hits.get(), 0);
}

/// The reorder is transitive and leaves equal anchors in LIFO order.
#[test]
fn dom_order_puts_descendants_first_and_keeps_lifo_otherwise() {
    let d = doc();
    // Topmost first: owner, other, inner, owner(again).
    let anchors = vec![
        Some(d.owner.clone()),
        Some(d.other.clone()),
        Some(d.inner.clone()),
        None,
        Some(d.owner.clone()),
    ];
    assert_eq!(dom_order(&anchors), vec![2, 0, 1, 3, 4]);
}

/// A key handler hears presses — any key, not just Escape — and never a
/// release; a dismiss entry never hears a non-Escape key.
#[test]
fn a_key_handler_is_offered_every_press_and_no_release() {
    clear_stack();
    let d = doc();
    let seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let s = seen.clone();
    let (dismiss_hits, dismiss) = recorder(true);
    let _d = push_dismiss_handler(0, dismiss);
    let _k = push_key_handler(
        &d.owner,
        move |k| {
            s.borrow_mut().push(k.key.clone());
            k.key == "ArrowDown"
        },
        || {},
    );

    assert!(dispatch_keyboard_event(&press("ArrowDown")));
    assert!(
        !dispatch_keyboard_event(&press("x")),
        "declined: not consumed"
    );
    assert!(!dispatch_keyboard_event(
        &press("ArrowDown").with_kind(KeyEventKind::Up)
    ));
    assert_eq!(*seen.borrow(), ["ArrowDown", "x"], "no release reached it");
    assert_eq!(dismiss_hits.get(), 0, "a dismiss entry hears only Escape");

    // Escape: offered to the key handler, declined, then dismissed.
    assert!(dispatch_keyboard_event(&press("Escape")));
    assert_eq!(seen.borrow().last().map(String::as_str), Some("Escape"));
    assert_eq!(dismiss_hits.get(), 1);
}

/// LIFO among key handlers, and a released one is asked nothing.
#[test]
fn key_handlers_are_topmost_first_and_released_on_drop() {
    clear_stack();
    let d = doc();
    let below = Rc::new(StdCell::new(0u32));
    let b = below.clone();
    let _below = push_key_handler(
        &d.owner,
        move |_| {
            b.set(b.get() + 1);
            true
        },
        || {},
    );
    let above = push_key_handler(&d.owner, |_| true, || {});
    assert!(dispatch_keyboard_event(&press("ArrowUp")));
    assert_eq!(below.get(), 0, "the topmost consumed first");
    drop(above);
    assert!(dispatch_keyboard_event(&press("ArrowUp")));
    assert_eq!(below.get(), 1);
}

/// A key handler whose component was disposed is never run.
#[test]
fn a_dead_owners_key_handler_is_not_run() {
    clear_stack();
    let d = doc();
    let ran = Rc::new(StdCell::new(false));
    let r = ran.clone();
    let scope = Scope::new();
    let handle = scope.run(|| {
        push_key_handler(
            &d.owner,
            move |_| {
                r.set(true);
                true
            },
            || {},
        )
    });
    scope.dispose();
    assert!(!dispatch_keyboard_event(&press("ArrowDown")));
    assert!(!ran.get());
    drop(handle);
}

/// The review of PR #1165: an open popup took every key in the document.
/// A key entry is offered keys only while the focus is inside its owner —
/// the owner itself or a descendant — and never while focus is elsewhere
/// or unknown.
#[test]
fn a_key_handler_is_offered_keys_only_while_focus_is_inside_its_owner() {
    clear_stack();
    let d = doc();
    let hits = Rc::new(StdCell::new(0u32));
    let h = hits.clone();
    let _k = push_key_handler(
        &d.owner,
        move |_| {
            h.set(h.get() + 1);
            true
        },
        || {},
    );

    assert!(
        dispatch_keyboard_event(&press("a")),
        "focus on a descendant"
    );
    d.owner.focus();
    assert!(dispatch_keyboard_event(&press("a")), "focus on the owner");
    assert_eq!(hits.get(), 2);

    d.other.focus();
    assert!(
        !dispatch_keyboard_event(&press("a")),
        "focus on another field: its key is not the popup's"
    );
    assert_eq!(hits.get(), 2, "and the handler is not even asked");
}

/// `notify_focus_moved` calls `on_focus_leave` for an entry whose owner no
/// longer holds the focus, and not for one whose owner still does.
#[test]
fn notify_focus_moved_calls_on_focus_leave_only_when_focus_left() {
    clear_stack();
    let d = doc();
    let left = Rc::new(StdCell::new(0u32));
    let l = left.clone();
    let _k = push_key_handler(&d.owner, |_| true, move || l.set(l.get() + 1));

    d.owner.focus();
    notify_focus_moved(d.owner.doc_key());
    assert_eq!(left.get(), 0, "focus moved within the owner");

    d.other.focus();
    notify_focus_moved(d.owner.doc_key());
    assert_eq!(left.get(), 1, "focus left the owner");
}

/// `notify_window_blurred` calls `on_focus_leave` for a key entry whose
/// owner still holds the focus (#1171), where `notify_focus_moved` does
/// not; a dismiss entry is not asked, and an entry of another document is
/// left alone.
#[test]
fn notify_window_blurred_calls_on_focus_leave_while_focus_stays_1171() {
    clear_stack();
    let d = doc();
    let left = Rc::new(StdCell::new(0u32));
    let l = left.clone();
    let _k = push_key_handler(&d.owner, |_| true, move || l.set(l.get() + 1));
    let dismissed = Rc::new(StdCell::new(0u32));
    let dm = dismissed.clone();
    let _e = push_dismiss_handler(d.owner.doc_key(), move || {
        dm.set(dm.get() + 1);
        true
    });

    d.owner.focus();
    notify_focus_moved(d.owner.doc_key());
    assert_eq!(left.get(), 0, "control: focus is still in the owner");

    let other = doc();
    notify_window_blurred(other.owner.doc_key());
    assert_eq!(left.get(), 0, "another document's window blur");

    notify_window_blurred(d.owner.doc_key());
    assert_eq!(left.get(), 1, "the window lost the keyboard");
    assert_eq!(dismissed.get(), 0, "a dismiss entry is not asked");
}

// ------------------------------------------- an open menu's keys (#3090)

/// A popup entry is offered presses wherever the focus is, topmost first. Its
/// three answers: `Consume`, `Pass` (the entries below are asked) and
/// `KeepForDefault` (nothing below is asked, and the key is not reported as
/// used). It is passed over while an input method composes, and is told an
/// auto-repeat of the key that was going down when it was pushed.
#[test]
fn a_popup_entry_answers_wherever_the_focus_is() {
    clear_stack();
    let d = doc();
    let below = Rc::new(StdCell::new(0u32));
    let b = below.clone();
    let _below = push_key_handler(
        &d.owner,
        move |_| {
            b.set(b.get() + 1);
            true
        },
        || {},
    );
    let held = Rc::new(RefCell::new(Vec::new()));
    let h = held.clone();
    crate::events::note_fresh_key_press("m");
    // `other` does not hold the focus: `inner` does.
    let popup = push_popup_key_handler(&d.other, move |p| {
        h.borrow_mut().push(p.held_since_open);
        match p.key.key.as_str() {
            "ArrowDown" => PopupKeyAnswer::Consume,
            "Enter" => PopupKeyAnswer::KeepForDefault,
            _ => PopupKeyAnswer::Pass,
        }
    });
    let offer =
        |key: &str, composing| crate::events::offer_popup_key(&press(key), composing, |_| None);

    assert_eq!(offer("ArrowDown", false), PopupKeyAnswer::Consume);
    assert_eq!(offer("Enter", false), PopupKeyAnswer::KeepForDefault);
    assert!(!crate::events::dispatch_popup_key(&press("Enter")));
    assert_eq!(below.get(), 0, "claimed above it");
    assert_eq!(offer("m", false), PopupKeyAnswer::Consume, "the one below");
    assert_eq!(below.get(), 1);
    assert_eq!(*held.borrow(), [false, false, false, true]);

    crate::events::note_fresh_key_press("m");
    offer("m", false);
    assert_eq!(held.borrow().last(), Some(&false), "a new press of it");

    let asked = held.borrow().len();
    offer("ArrowDown", true);
    assert_eq!(held.borrow().len(), asked, "composing: not offered");
    drop(popup);
    offer("ArrowDown", false);
    assert_eq!(held.borrow().len(), asked, "released");
}
