//! The main-thread half of notifications: each notification's callbacks, kept
//! by its id until the platform reports what became of it, and run in their
//! owner (split out of `mod.rs`, #3372).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rinch_core::reactive::{Owner, current_owner, unowned};

use super::{DismissReason, Event, NotificationError};

/// An `on_error` callback.
pub(super) type OnError = Owned<dyn Fn(&NotificationError)>;

/// A callback with the owner that was rendering when it was set, and the
/// document and context root current there (issue #1032): the platform's
/// report arrives under no document (natively through the main-thread queue
/// from a worker; in the browser from the browser's event or a microtask).
pub(super) struct Owned<F: ?Sized> {
    cb: Rc<F>,
    owner: Option<Owner>,
    frame: rinch_core::CallbackFrame,
}

impl<F: ?Sized> Clone for Owned<F> {
    fn clone(&self) -> Self {
        Owned {
            cb: self.cb.clone(),
            owner: self.owner.clone(),
            frame: self.frame,
        }
    }
}

impl<F: ?Sized> Owned<F> {
    pub(super) fn new(cb: Rc<F>) -> Self {
        Owned {
            cb,
            owner: current_owner(),
            frame: rinch_core::CallbackFrame::current(),
        }
    }

    pub(super) fn is_dead(&self) -> bool {
        self.owner.as_ref().is_some_and(|o| !o.is_alive())
    }

    /// Run `call` with the callback inside its owner, in one batch, as a menu
    /// callback runs (`menu::invoke_menu_callback`). A dead owner runs
    /// nothing. A live one runs under the document and in the context root it
    /// was set in.
    pub(super) fn invoke(&self, call: impl FnOnce(&F)) -> bool {
        if self.is_dead() {
            return false;
        }
        let _frame = self.frame.enter();
        match &self.owner {
            Some(owner) if !owner.is_alive() => false,
            Some(owner) => {
                rinch_core::reactive::batch(|| owner.run(|| call(&self.cb)));
                true
            }
            None => {
                rinch_core::reactive::batch(|| unowned(|| call(&self.cb)));
                true
            }
        }
    }
}

/// The callbacks of one notification, kept on the main thread by its id.
pub(super) struct Entry {
    pub(super) on_click: Option<Owned<dyn Fn()>>,
    pub(super) actions: Vec<Owned<dyn Fn()>>,
    pub(super) on_dismiss: Option<Owned<dyn Fn(DismissReason)>>,
    pub(super) on_error: Option<OnError>,
}

impl Entry {
    fn is_dead(&self) -> bool {
        [
            self.on_click.as_ref().map(Owned::is_dead),
            self.on_dismiss.as_ref().map(Owned::is_dead),
            self.on_error.as_ref().map(Owned::is_dead),
        ]
        .into_iter()
        .flatten()
        .chain(self.actions.iter().map(Owned::is_dead))
        .all(|dead| dead)
    }
}

thread_local! {
    static CALLBACKS: RefCell<HashMap<u64, Entry>> = RefCell::new(HashMap::new());
}

/// Keep `entry` for notification `id`, first dropping the entries whose
/// components are gone (a server that never reports a close would otherwise
/// keep them for good).
pub(super) fn register(id: u64, entry: Option<Entry>) {
    CALLBACKS.with(|c| {
        let mut map = c.borrow_mut();
        map.retain(|_, e| !e.is_dead());
        if let Some(entry) = entry {
            map.insert(id, entry);
        }
    });
}

/// Drop notification `id`'s callbacks (its `show` failed).
pub(super) fn forget(id: u64) {
    CALLBACKS.with(|c| c.borrow_mut().remove(&id));
}

/// Run what `ev` calls for, on the main thread. Every event ends the entry:
/// a click or an action is not followed by a dismissal (the close a Linux server reports
/// after an action finds nothing), and nothing follows a failure.
pub(crate) fn deliver(id: u64, ev: Event) {
    // A click that came with an activation token runs as that input's
    // (#3115): `show_current_window` and `focus_current_window` inside it
    // raise the window with the token.
    let ev = match ev {
        Event::Activated { token, event } => {
            crate::input_token::with_input_token(Some(token), || deliver(id, *event));
            return;
        }
        ev => ev,
    };
    // Clone the callback out before calling it: it may show another
    // notification, which borrows the map.
    enum Call {
        Click(Owned<dyn Fn()>),
        Dismiss(Owned<dyn Fn(DismissReason)>, DismissReason),
        Error(OnError, NotificationError),
        Warn(NotificationError),
    }
    let call = CALLBACKS.with(|c| {
        let mut map = c.borrow_mut();
        match ev {
            Event::Clicked => map.remove(&id)?.on_click.map(Call::Click),
            // An index past the buttons (a platform bug) ends the entry too:
            // a press means the notification is gone either way.
            Event::Action(i) => map.remove(&id)?.actions.into_iter().nth(i).map(Call::Click),
            Event::Dismissed(reason) => map
                .remove(&id)?
                .on_dismiss
                .map(|cb| Call::Dismiss(cb, reason)),
            Event::Failed(err) => match map.remove(&id) {
                Some(Entry {
                    on_error: Some(cb), ..
                }) => Some(Call::Error(cb, err)),
                _ => Some(Call::Warn(err)),
            },
            // Unwrapped above.
            Event::Activated { .. } => None,
        }
    });
    match call {
        Some(Call::Click(cb)) => {
            cb.invoke(|f| f());
        }
        Some(Call::Dismiss(cb, reason)) => {
            cb.invoke(|f| f(reason));
        }
        Some(Call::Error(cb, err)) => {
            if !cb.invoke(|f| f(&err)) {
                warn_unhandled(id, &err);
            }
        }
        Some(Call::Warn(err)) => warn_unhandled(id, &err),
        None => {}
    }
}

/// An error nobody handles is logged, never dropped.
fn warn_unhandled(id: u64, err: &NotificationError) {
    tracing::warn!("notification {id}: {err}");
    #[cfg(test)]
    UNHANDLED.with(|u| u.set(u.get() + 1));
}

#[cfg(test)]
thread_local! {
    /// How many errors [`warn_unhandled`] logged on this thread.
    pub(crate) static UNHANDLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(all(test, not(all(target_arch = "wasm32", target_os = "unknown"))))]
pub(crate) fn registered_count() -> usize {
    CALLBACKS.with(|c| c.borrow().len())
}
