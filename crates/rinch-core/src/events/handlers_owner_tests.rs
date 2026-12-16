//! A signal created inside an event handler belongs to the scope that
//! *registered* the handler (issue #141, maintainer decision 1).
//!
//! Dispatch happens from the event loop with an empty owner stack, so
//! without the re-entry in the registration wrapper these signals would have
//! app lifetime and never be reclaimed.
//!
//! # Harness note
//!
//! `NEXT_HANDLER_ID` is a **process-global** `AtomicUsize` while the
//! registries are thread-local, and `clear_handlers()` — which other tests
//! call from other threads — rewinds it. A test that registers two handlers
//! into the *same* registry could therefore see the second overwrite the
//! first. Hence: one handler per registry per test.

use super::*;
use crate::events::*;
use crate::reactive::{Scope, Signal, current_owner};

/// Register one handler under `scope`, dispatch it from an empty owner
/// stack, and report what the callback saw.
fn check_handler_owner(
    scope: &Scope,
    register: impl FnOnce() -> EventHandlerId,
    dispatch: impl FnOnce(EventHandlerId) -> bool,
) {
    let id = {
        let _owner = scope.push_owner();
        register()
    };
    assert_eq!(
        scope.owned_counts().handlers,
        1,
        "the handler is attributed at registration time"
    );

    assert!(
        current_owner().is_none(),
        "dispatch must run from an empty owner stack for this to prove anything"
    );
    assert!(dispatch(id), "the handler must have been found");

    assert!(
        current_owner().is_none(),
        "the wrapper's owner push must be RAII"
    );
    assert_eq!(
        scope.owned_counts().signals,
        1,
        "a signal created inside the handler belongs to the registering scope"
    );
}

#[test]
fn a_signal_created_in_a_click_handler_belongs_to_the_registering_scope() {
    let scope = Scope::new();
    check_handler_owner(
        &scope,
        || {
            register_handler(Rc::new(|| {
                Signal::new(0);
            }))
        },
        dispatch_event,
    );
}

#[test]
fn a_signal_created_in_an_input_handler_belongs_to_the_registering_scope() {
    let scope = Scope::new();
    check_handler_owner(
        &scope,
        || {
            register_input_handler(InputCallback::new(|_value: String| {
                Signal::new(0);
            }))
        },
        |id| dispatch_input_event(id, "hello".into()),
    );
}

#[test]
fn a_signal_created_in_a_file_drop_handler_belongs_to_the_registering_scope() {
    let scope = Scope::new();
    check_handler_owner(
        &scope,
        || {
            register_file_drop_handler(FileDropCallback::new(|_paths: Vec<PathBuf>| {
                Signal::new(0);
            }))
        },
        |id| dispatch_file_drop_event(id, Vec::new()),
    );
}

#[test]
fn a_signal_created_in_a_scroll_handler_belongs_to_the_registering_scope() {
    let scope = Scope::new();
    check_handler_owner(
        &scope,
        || {
            register_scroll_handler(ScrollCallback::new(|_ev: ScrollEvent| {
                Signal::new(0);
            }))
        },
        |id| dispatch_scroll_event(id, ScrollEvent::new(12.0, 0.0)),
    );
}

/// A handler that dispatches another handler nests the owner pushes, so each
/// callback's allocations land in its own registering scope.
///
/// The two handlers deliberately live in **different registries**: that makes
/// the test immune to the process-global id counter being rewound between
/// the two registrations (see the module note).
#[test]
fn a_re_entrant_dispatch_nests_owner_pushes() {
    let outer = Scope::new();
    let inner = Scope::new();

    let inner_id = {
        let _owner = inner.push_owner();
        register_input_handler(InputCallback::new(|_value: String| {
            Signal::new(0);
        }))
    };

    let outer_id = {
        let _owner = outer.push_owner();
        register_handler(Rc::new(move || {
            Signal::new(0); // before the nested dispatch
            assert!(dispatch_input_event(inner_id, "x".into()));
            Signal::new(0); // after it — the outer owner must be restored
        }))
    };

    assert!(dispatch_event(outer_id));

    assert_eq!(
        outer.owned_counts().signals,
        2,
        "both of the outer handler's signals belong to the outer scope"
    );
    assert_eq!(
        inner.owned_counts().signals,
        1,
        "the nested handler's signal belongs to the inner scope"
    );
    assert!(current_owner().is_none(), "the stack drains completely");
}
