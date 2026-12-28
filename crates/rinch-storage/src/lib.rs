//! Cross-platform durable key/blob persistence for rinch.
//!
//! `rinch-storage` is the local-storage seam of the offline-first architecture:
//! one small [`Store`] trait — keyed byte-blob get/put/delete/list — with a
//! backend per target, selected at compile time exactly like [`rinch-http`]:
//!
//! - **Native** (`cfg(not(target_arch = "wasm32"))`): [`FsStore`], a directory
//!   of blob files. Writes are atomic (temp file + rename) so a crash mid-write
//!   never corrupts a value. The file work runs on a worker thread, never on the
//!   one that polls.
//! - **Web** (`cfg(target_arch = "wasm32")`): `IdbStore`, one IndexedDB object
//!   store keyed by string, values as `Uint8Array`. IndexedDB is **stable** in
//!   `web-sys` (no `web_sys_unstable_apis` cfg), so this ships today without
//!   touching rinch's render path — see the module docs on `wasm` for why OPFS
//!   is deferred.
//!
//! In a web worker the web store is the same one: a page and its workers that open
//! the same names share its values.
//!
//! The store trades in **opaque bytes**. It has no knowledge of any encoding,
//! schema, or serialization format — the consumer owns that and hands the store
//! the bytes to persist. Related values are kept apart by **key convention**
//! rather than by separate stores, made ergonomic by [`Namespace`] (a
//! prefix-scoped view that is itself a `Store`).
//!
//! # Atomicity: one key at a time
//!
//! A single [`put`](Store::put) is atomic and durable — a reader sees either the
//! old value or the new one, never a partial write, and the new value survives a
//! crash. **There is no multi-key atomicity**, deliberately: two `put`s can be
//! interrupted between them, leaving the second unwritten.
//!
//! No `batch` operation is offered because it could not mean the same thing on
//! both backends. IndexedDB gets it free (one transaction spans many ops), but a
//! directory of files cannot without a write-ahead log — so a `batch` would be
//! genuinely atomic on web and merely sequential on native. A guarantee that
//! silently weakens per target is worse than no guarantee, because callers write
//! against the strong reading and only find out on the other platform.
//!
//! Consumers that need a multi-key invariant should get it from the single-key
//! guarantee, by making one atomic write the commit point:
//!
//! 1. Write the new blobs under **fresh** keys (`state/7`, `log/7/0001`, …).
//!    Nothing reads them yet, so a crash here leaves only garbage.
//! 2. `put` one small **manifest** key naming the live set. This single atomic
//!    write is what publishes the whole set.
//! 3. Readers load the manifest first and only touch the keys it names.
//! 4. Sweep unreferenced keys whenever convenient.
//!
//! A crash before step 2 leaves the previous state intact; after it, the new
//! state complete. This is the same manifest/pointer-flip trick git and LSM
//! engines use, and it needs nothing this trait doesn't already provide. The
//! `manifest_pointer_flip_gives_multi_key_atomicity` test in the native backend
//! is a worked example, including the interrupted-before-commit recovery.
//!
//! # Listing cost
//!
//! [`list`](Store::list) is a scan, not an index lookup. `IdbStore` pushes the
//! prefix down into an `IDBKeyRange` so the database does the filtering, but
//! `FsStore` must read the whole directory and decode each name — the cost is in
//! the number of keys in the store, not the number matching. There is no
//! pagination or cursor. That is fine for occasional listing over hundreds or
//! thousands of keys and a poor fit for a hot path over very many; a consumer
//! that needs cheap enumeration should keep its own index under a key (which the
//! manifest above already is).
//!
//! # Async model
//!
//! Every operation returns a [`StorageFuture`] — a boxed, **non-`Send`** future
//! resolved by the consumer's executor (`spawn_local`; on native also any
//! blocking one, such as `pollster::block_on`, with no event loop). Futures
//! (rather than [`rinch-http`]'s callbacks) are the right shape here because
//! storage work is naturally *sequential and composable* (`get` then `put`), and
//! the web backend (IndexedDB) is inherently an async, event-driven API. The futures are `!Send` on purpose: the web backend holds
//! JS handles (`IdbDatabase`, …) that are `!Send`, and the trait must not force a
//! bound the web target cannot honor. The native futures could be `Send` but are
//! not required to be, keeping one trait for both targets.
//!
//! Each returned future is `'static`: an operation clones the bytes/key and its
//! backend handle (a cheap `Arc`/`Rc`) into the future, so it borrows nothing
//! and can be spawned freely without lifetime plumbing.
//!
//! On native an operation **starts when its future is first polled**: from then
//! on it finishes even if the future is dropped, and operations take effect in
//! the order they were started. No file work runs on the polling thread, so a
//! future is pending until the worker thread has done it. A normal exit waits a
//! bounded time for the writes already started; [`finish_writes`] waits for them
//! on demand, and says which exits do not. An `async` block that does several
//! operations starts each one when it gets to it: spawned and then left behind
//! by an app that ends, it may have done only the first. When closing, block on
//! the whole task, not only on [`finish_writes`].
//!
//! [`rinch-http`]: https://docs.rs/rinch-http
//!
//! # Example
//!
//! ```ignore
//! use rinch_storage::{Store, Namespace};
//! # async fn go(store: impl Store) {
//! // One physical store, carved into per-entity namespaces so unrelated values
//! // never collide.
//! let entity = Namespace::new(store, "entity:abc123/");
//! entity.put("state", &state_bytes).await.unwrap();
//! entity.put("log/00000001", &entry_bytes).await.unwrap();
//! let restored = entity.get("state").await.unwrap();      // Some(bytes)
//! let entries = entity.list("log/").await.unwrap();       // ["log/00000001"]
//! # }
//! ```

mod app_store;
mod error;

pub use app_store::{PlatformStore, open_app_store};
pub use error::StorageError;

use std::future::Future;
use std::pin::Pin;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::FsStore;

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub use wasm::IdbStore;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../tests/support/mod.rs"]
mod support;

/// Block until every write already started in this process, on any native
/// store, has finished, or until `limit` has passed. Answers whether they have
/// all finished.
///
/// For ending an app whose saves run on their own, with nobody left to await
/// them: in a window's close handler, or before an exit that waits for nothing.
/// A normal exit waits by itself, for ten seconds at most: `main` returning, and
/// on Unix `std::process::exit`. **`std::process::exit` on Windows**, `_exit`,
/// an abort and a kill do not.
///
/// ```ignore
/// on_close_requested: Some(Arc::new(|| {
///     rinch_storage::finish_writes(Duration::from_secs(5));
///     true
/// })),
/// ```
///
/// It needs no event loop and may be called on any thread, the interface thread
/// included. `Duration::MAX` waits for as long as the disk takes, for ever if it
/// hangs. A write (a [`put`](Store::put) or [`delete`](Store::delete)) started
/// before the call is waited for even if its future was dropped, and of two to
/// one key the one started later wins; one started during the call is not
/// waited for.
///
/// - **Started means polled once.** `rinch_core::spawn_local` never polls at
///   once: it does so on a later turn of the event loop. A save spawned in the
///   same handler, just before this call, has not started, is not waited for,
///   and is lost if the app then ends. So is what a task would write after an
///   `await` it has not come back from. Run such a save to its end with a
///   blocking executor (`pollster::block_on(store.put(..))`) instead of spawning
///   it: that needs no event loop either. A task of several writes starts each
///   one after the last: block on the whole task when closing.
/// - **`true` says finished, not succeeded.** A write's error goes to its own
///   future. Block on the future of a save whose failure must be known here.
///
/// On the web nothing can wait like this: it answers `false` at once, so that
/// shared code compiles. Await the `put` there.
pub fn finish_writes(limit: std::time::Duration) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        native::finish_writes(limit)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = limit;
        false
    }
}

/// The result of a [`Store`] operation.
pub type StorageResult<T> = Result<T, StorageError>;

/// Check the rules every backend enforces, regardless of target.
///
/// Backends may reject *more* than this for their own reasons — the filesystem
/// backend also caps the encoded key at a file-name's length — but they must all
/// reject at least this much, or the same call succeeds on one target and fails on
/// another. (An empty key used to be rejected by `FsStore` and accepted by
/// `IdbStore`, which a browser test caught.)
pub(crate) fn validate_key(key: &str) -> StorageResult<()> {
    if key.is_empty() {
        return Err(StorageError::InvalidKey("empty key".to_string()));
    }
    Ok(())
}

/// The future returned by every [`Store`] operation.
///
/// Boxed and **not `Send`** (see the crate-level "Async model" docs), and
/// `'static` — it captures everything it needs by value, so it can be handed to
/// `spawn_local` / an executor without borrowing the store.
pub type StorageFuture<T> = Pin<Box<dyn Future<Output = StorageResult<T>>>>;

/// A durable key → byte-blob store.
///
/// The whole surface: four orthogonal operations over opaque `Vec<u8>` values,
/// keyed by opaque UTF-8 strings. Deliberately minimal — no transactions, no
/// value typing, no CRDT awareness. Namespacing is a **key convention**: build
/// hierarchical keys (`"entity:{id}/state"`), or wrap the store in a
/// [`Namespace`] for a prefix-scoped view. Enumeration is by [`list`](Store::list)
/// with a key prefix.
///
/// The trait is object-safe: `Box<dyn Store>` / `Rc<dyn Store>` work, so a
/// consumer can hold a backend behind a trait object without leaking a generic
/// through its state.
pub trait Store {
    /// Read the bytes stored at `key`, or `None` if the key is absent.
    fn get(&self, key: &str) -> StorageFuture<Option<Vec<u8>>>;

    /// Durably store `value` at `key`, replacing any existing value.
    fn put(&self, key: &str, value: &[u8]) -> StorageFuture<()>;

    /// Remove `key`. Absent key is not an error (idempotent).
    fn delete(&self, key: &str) -> StorageFuture<()>;

    /// List every key that starts with `prefix` (pass `""` for all keys).
    ///
    /// Order is unspecified. The returned keys are the **full** keys as stored
    /// (they include `prefix`), so a caller can act on them directly.
    fn list(&self, prefix: &str) -> StorageFuture<Vec<String>>;
}

/// A prefix-scoped view over another [`Store`].
///
/// Every key is transparently prefixed with `prefix` before hitting the inner
/// store, so a consumer can carve one physical store into per-entity (or
/// per-concern) partitions without those keys ever colliding. `Namespace` is
/// itself a [`Store`], so it composes: pass it anywhere a `Store` is wanted, or
/// nest it with [`namespace`](Namespace::namespace).
///
/// [`list`](Store::list) is prefix-*relative*: it strips the namespace prefix
/// back off the returned keys, so a scoped caller sees the keys it wrote, not the
/// physical ones.
///
/// The `prefix` is prepended verbatim — include your own separator, e.g.
/// `Namespace::new(store, "entity:abc/")`.
pub struct Namespace<S> {
    inner: S,
    prefix: String,
}

impl<S: Store> Namespace<S> {
    /// Scope `inner` under `prefix` (prepended verbatim to every key).
    pub fn new(inner: S, prefix: impl Into<String>) -> Self {
        Self {
            inner,
            prefix: prefix.into(),
        }
    }

    /// Nest a further scope inside this one: keys become `self.prefix + sub + key`.
    pub fn namespace(self, sub: impl Into<String>) -> Namespace<Namespace<S>> {
        let sub = sub.into();
        Namespace::new(self, sub)
    }

    fn join(&self, key: &str) -> String {
        let mut k = String::with_capacity(self.prefix.len() + key.len());
        k.push_str(&self.prefix);
        k.push_str(key);
        k
    }
}

impl<S: Store> Store for Namespace<S> {
    fn get(&self, key: &str) -> StorageFuture<Option<Vec<u8>>> {
        self.inner.get(&self.join(key))
    }

    fn put(&self, key: &str, value: &[u8]) -> StorageFuture<()> {
        self.inner.put(&self.join(key), value)
    }

    fn delete(&self, key: &str) -> StorageFuture<()> {
        self.inner.delete(&self.join(key))
    }

    fn list(&self, prefix: &str) -> StorageFuture<Vec<String>> {
        let our_prefix = self.prefix.clone();
        let fut = self.inner.list(&self.join(prefix));
        Box::pin(async move {
            let keys = fut.await?;
            Ok(keys
                .into_iter()
                .map(|k| match k.strip_prefix(&our_prefix) {
                    Some(rest) => rest.to_string(),
                    None => k,
                })
                .collect())
        })
    }
}
