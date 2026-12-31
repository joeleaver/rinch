//! Context system for sharing state across components.
//!
//! Context provides a way to share values across your component tree without
//! explicitly passing them through props.
//!
//! # Root scoping (issue #136)
//!
//! The store is keyed by `(root, TypeId)`. Root `0` is the **thread-global
//! fallback root**: everything created with no root pushed — shell startups,
//! menu/tray callbacks, timers, cross-thread-marshalled closures — lives
//! there, so single-root apps behave exactly as before. A mounted embed root
//! (`RinchContext`) pushes its own root key (its document's `doc_key`) around
//! mount, and effects/event handlers capture the current root at creation
//! time, so each context resolves its own namespace first and falls back to
//! root `0` for anything it didn't create itself.
//!
//! # Entry lifetime (issue #141)
//!
//! An entry lives as long as the **scope that created it**. What that means in
//! practice depends on where `create_store`/`create_context` was called:
//!
//! | called from | entry lives until |
//! |---|---|
//! | outside any render — startup, `main()`, a menu/tray callback, a timer | the thread ends (no ambient owner) |
//! | a root component body | that mount is torn down |
//! | a `match` arm, `for` body or `show` branch | that branch is swapped away |
//! | a component re-rendered by `reactive_component_dom` | its next re-render |
//! | an event handler or effect body | the scope that *registered* it dies |
//!
//! Only the **entry** is owned, never the signals inside it — the caller builds
//! those before `create_store` is entered, so there is nothing to reparent. A
//! store whose entry is gone reports the usual "Store not found" from
//! [`use_store`], rather than handing back dangling handles.
//!
//! To opt out and keep an entry for the life of the thread, create it under
//! [`unowned`](crate::reactive::unowned).

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

mod ambient;
#[cfg(test)]
mod disposing_tests;
#[cfg(test)]
mod tests;

pub use ambient::{
    CallbackFrame, CallbackFrameGuard, ContextRootGuard, DispatchDocGuard, DisposingDocGuard,
    current_context_root, current_dispatching_doc, doc_identity, doc_matches, push_context_root,
    push_dispatching_doc, push_disposing_doc,
};
pub(crate) use ambient::{current_doc_raw, current_reactive_frame, enter_reactive_frame};

/// The thread-global fallback root (see module docs).
const GLOBAL_ROOT: u64 = 0;

/// One insertion into the store.
///
/// The `epoch` exists for exactly one reason: a scope's cleanup runs *later*,
/// and by then the slot may hold somebody else's entry (issue #141). Removing
/// by key alone would let a dying scope delete a live scope's store.
struct ContextEntry {
    epoch: u64,
    value: Rc<dyn Any>,
}

// Thread-local context store for sharing state across components, keyed by
// (root, TypeId) — each mounted root gets its own namespace (issue #136).
thread_local! {
    // Not const-evaluable: `HashMap::new()` needs the default `RandomState`,
    // which has no `const fn` constructor.
    static CONTEXT_STORE: RefCell<HashMap<(u64, TypeId), ContextEntry>> =
        RefCell::new(HashMap::new());
    /// The ambient root and document — see [`Ambient`].
    static AMBIENT: Ambient = const {
        Ambient {
            root: Cell::new(GLOBAL_ROOT),
            doc: Cell::new(0),
            disposing: Cell::new(0),
        }
    };
    /// Monotonic insertion counter. Never reused, and deliberately **not** reset
    /// by `clear_context`/`clear_context_for_root` — resetting it would recreate
    /// the exact ABA the epoch exists to prevent.
    static NEXT_EPOCH: Cell<u64> = const { Cell::new(1) };
}

/// The two ambient identities every effect and memo run re-enters.
///
/// One thread-local rather than two so that re-entering both costs one TLS
/// access each way, not two: [`enter_reactive_frame`] runs around every effect
/// run and every memo recompute (issue #295), and reaching a thread-local of
/// this crate from another crate is a call, not a load. Measured on the
/// `rinch-bench` `memo_flush` bench, a second, separate guard for the
/// document cost +1.4% instructions; this shape costs nothing measurable.
struct Ambient {
    /// The root whose namespace create/use_context resolve right now.
    root: Cell<u64>,
    /// The document whose code is running right now, if any (issues #139,
    /// #295), as a raw `doc_key` — `0` for none, read through
    /// [`doc_identity`]. Raw rather than `Option<u64>` so the reactive frame
    /// saves and restores one word, not two. Deliberately separate from
    /// `root`: that is a store *namespace*, and desktop shells leave it at the
    /// thread-global `0`.
    doc: Cell<u64>,
    /// The document being disposed right now, if any, raw (`0` for none):
    /// see [`push_disposing_doc`]. While `doc` is this one, its code reads
    /// it as the dispatching document but records no document for later.
    disposing: Cell<u64>,
}

/// After a cut on the web ([`crate::leftovers`]): no root's and no document's code
/// is running.
pub(crate) fn reset_leftovers() {
    AMBIENT.with(|a| {
        a.root.set(GLOBAL_ROOT);
        a.doc.set(0);
        a.disposing.set(0);
    });
}

fn next_epoch() -> u64 {
    NEXT_EPOCH.with(|c| {
        let epoch = c.get();
        c.set(epoch + 1);
        epoch
    })
}

/// Remove `(root, tid)` **iff** it still carries `epoch`, returning the entry so
/// the caller drops it outside the store borrow.
///
/// Total by construction: a missing or already-replaced entry is a no-op, never
/// an assert. Both a scope cleanup and [`clear_context_for_root`] can target the
/// same entry, in either order.
#[must_use = "the removed value must be dropped outside the CONTEXT_STORE borrow"]
fn take_context_entry(root: u64, tid: TypeId, epoch: u64) -> Option<ContextEntry> {
    CONTEXT_STORE.with(|store| {
        let mut store = store.borrow_mut();
        match store.get(&(root, tid)) {
            Some(entry) if entry.epoch == epoch => store.remove(&(root, tid)),
            _ => None,
        }
    })
}

/// Remove every entry whose root satisfies `doomed`, dropping the values only
/// after the store borrow is released.
///
/// `HashMap::retain` would drop them *inside* the borrow, and a removed value's
/// `Drop` can now dispose a scope, whose cleanup re-enters this store
/// (issue #141).
fn clear_roots(doomed: impl Fn(u64) -> bool) {
    let removed: Vec<ContextEntry> = CONTEXT_STORE.with(|store| {
        let mut store = store.borrow_mut();
        let keys: Vec<(u64, TypeId)> = store.keys().filter(|(r, _)| doomed(*r)).copied().collect();
        keys.into_iter().filter_map(|k| store.remove(&k)).collect()
    });
    drop(removed);
}

/// Create a context value accessible by any component.
///
/// Context provides a way to share values across your component tree without
/// explicitly passing them through props. This is useful for global state like
/// themes, user preferences, or authentication data.
///
/// The value is stored under the current context root — the mounted root being
/// built, or the thread-global root when called outside any root (see module
/// docs).
///
/// # Lifetime
///
/// The entry is owned by the scope that created it and is removed when that
/// scope is disposed; created outside any render it lives for the life of the
/// thread. See the "Entry lifetime" section of the [module docs](self) for the
/// full table, and [`unowned`](crate::reactive::unowned) to opt out.
///
/// # Example
///
/// ```ignore
/// use rinch::prelude::*;
///
/// #[derive(Clone)]
/// struct Theme {
///     primary_color: String,
///     font_size: u32,
/// }
///
/// #[component]
/// fn app() -> NodeHandle {
///     // Create the context at the top of your app
///     let theme = create_context(Theme {
///         primary_color: "#007bff".into(),
///         font_size: 16,
///     });
///
///     rsx! {
///         div {
///             // Child components can access the theme via use_context
///         }
///     }
/// }
///
/// #[component]
/// fn themed_button() -> NodeHandle {
///     // Access the theme from anywhere in the component tree
///     let theme = use_context::<Theme>();
///
///     rsx! {
///         button { style: {|| format!("color: {}", theme.primary_color)},
///             "Click me"
///         }
///     }
/// }
/// ```
pub fn create_context<T: Clone + 'static>(value: T) -> T {
    // Captured HERE rather than read back in the cleanup: the cleanup runs at
    // dispose time with no root guard pushed, so `current_context_root()` would
    // report the thread-global root 0 — a *different* namespace. Same reasoning
    // as the handler wrappers in `crate::events` (issue #136).
    let root = current_context_root();
    let tid = TypeId::of::<T>();
    let epoch = next_epoch();

    // Cloned BEFORE taking the borrow. `store.borrow_mut().insert(k,
    // Rc::new(value.clone()))` evaluates the receiver first, so `T::clone` —
    // arbitrary user code — would run while the store is mutably borrowed.
    let stored: Rc<dyn Any> = Rc::new(value.clone());
    let displaced = CONTEXT_STORE.with(|store| {
        store.borrow_mut().insert(
            (root, tid),
            ContextEntry {
                epoch,
                value: stored,
            },
        )
    });
    // Any value this replaced is dropped out here, after the borrow is released.
    drop(displaced);

    // Tie the ENTRY to the scope that created it (issue #141). Not the signals
    // inside it: the caller built those before this function was entered, so
    // there is nothing to reparent. With no ambient owner — startup code, a menu
    // callback, a timer — nothing is registered and the entry keeps the app
    // lifetime it has always had.
    let _registered = crate::reactive::on_cleanup_for_ambient_owner(move || {
        drop(take_context_entry(root, tid, epoch));
    });

    value
}

/// Retrieve a context value by type.
///
/// Returns the value directly. Panics with a helpful message if no context
/// of the given type has been created.
///
/// # Example
///
/// ```ignore
/// #[derive(Clone)]
/// struct UserContext {
///     username: String,
///     is_admin: bool,
/// }
///
/// #[component]
/// fn user_info() -> NodeHandle {
///     let user = use_context::<UserContext>();
///     rsx! { p { "Welcome, " {user.username} } }
/// }
/// ```
///
/// # Panics
///
/// Panics if no context of type `T` has been created via `create_context`.
pub fn use_context<T: Clone + 'static>() -> T {
    try_use_context::<T>().unwrap_or_else(|| {
        panic!(
            "Context not found: {}\nDid you forget to call create_context() in a parent component?",
            std::any::type_name::<T>()
        )
    })
}

/// Try to retrieve a context value by type.
///
/// Returns `Some(value)` if a context of the given type has been created,
/// or `None` if no such context exists.
///
/// The current context root's namespace is checked first; when the value is
/// not found there, the lookup falls back to the thread-global root `0` (see
/// module docs).
///
/// Use this when the context may not be present and you want to handle
/// the `None` case explicitly. For most uses, prefer [`use_context`] which
/// panics with a helpful message if the context is missing.
///
/// # Example
///
/// ```ignore
/// #[component]
/// fn optional_theme() -> NodeHandle {
///     let theme = try_use_context::<Theme>();
///     match theme {
///         Some(t) => rsx! { p { style: {format!("color: {}", t.color)}, "Themed" } },
///         None => rsx! { p { "No theme" } },
///     }
/// }
/// ```
pub fn try_use_context<T: Clone + 'static>() -> Option<T> {
    let tid = TypeId::of::<T>();
    let root = current_context_root();
    // `T::clone` is the app's, so it runs with nothing of the store borrowed: a panic
    // in it on the web would leave the borrow, and the page without contexts.
    let value = CONTEXT_STORE.with(|store| {
        let store = store.borrow();
        let entry = store.get(&(root, tid)).or_else(|| {
            (root != GLOBAL_ROOT)
                .then(|| store.get(&(GLOBAL_ROOT, tid)))
                .flatten()
        })?;
        Some(Rc::clone(&entry.value))
    })?;
    value.downcast_ref::<T>().cloned()
}

/// Create a store — a shared state container accessible from any component.
///
/// Stores are the recommended way to manage application state in rinch.
/// A store is a struct with [`Signal`](crate::reactive::Signal) fields and
/// action methods that encapsulate state mutations and side effects.
///
/// This is an alias for [`create_context`] with store-oriented naming.
///
/// The store entry is owned by the scope that created it — see the "Entry
/// lifetime" section of the [module docs](self). Calling this from a root
/// component body (the usual place) gives it that mount's lifetime.
///
/// # Example
///
/// ```ignore
/// use rinch::prelude::*;
///
/// #[derive(Clone)]
/// struct CounterStore {
///     count: Signal<i32>,
/// }
///
/// impl CounterStore {
///     fn new() -> Self {
///         Self { count: Signal::new(0) }
///     }
///
///     fn increment(&self) {
///         self.count.update(|n| *n += 1);
///     }
/// }
///
/// #[component]
/// fn app() -> NodeHandle {
///     create_store(CounterStore::new());
///     rsx! { Counter {} }
/// }
///
/// #[component]
/// fn counter() -> NodeHandle {
///     let store = use_store::<CounterStore>();
///     rsx! {
///         p { {|| store.count.get().to_string()} }
///         button { onclick: move || store.increment(), "+" }
///     }
/// }
/// ```
pub fn create_store<T: Clone + 'static>(value: T) -> T {
    create_context(value)
}

/// Retrieve a store by type.
///
/// Returns the store value directly. Panics with a helpful message if no store
/// of the given type has been created via [`create_store`].
///
/// This is an alias for [`use_context`] with store-oriented naming.
pub fn use_store<T: Clone + 'static>() -> T {
    try_use_store::<T>().unwrap_or_else(|| {
        panic!(
            "Store not found: {}\nDid you forget to call create_store() in a parent component?",
            std::any::type_name::<T>()
        )
    })
}

/// Try to retrieve a store by type, returning `None` if not found.
///
/// This is an alias for [`try_use_context`] with store-oriented naming.
pub fn try_use_store<T: Clone + 'static>() -> Option<T> {
    try_use_context::<T>()
}

/// Clear the thread-global root's context (called during app reset).
///
/// Per-root namespaces are untouched — they are cleared by
/// [`clear_context_for_root`] when their root is dropped.
pub fn clear_context() {
    clear_roots(|r| r == GLOBAL_ROOT);
}

/// Clear one root's context namespace.
///
/// Called when a mounted root (e.g. an embed `RinchContext`) is dropped, so
/// its stores/contexts do not outlive it (issue #136).
pub fn clear_context_for_root(root: u64) {
    clear_roots(move |r| r == root);
}
