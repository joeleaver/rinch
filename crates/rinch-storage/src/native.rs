//! Native (non-wasm) [`Store`] backed by a directory of blob files.
//!
//! One [`FsStore`] owns a base directory; each key maps to a single file
//! directly under it. The key is reversibly encoded to a filesystem-safe name
//! (see [`encode_key`]): every byte outside `[A-Za-z0-9_-]` — crucially `/`, `:`
//! and `.` — becomes `%XX`. So a key never creates a subdirectory, never escapes
//! the base via `..`, and never collides with the internal temp files; and
//! [`list`](Store::list) recovers the original keys by decoding the file names.
//!
//! Writes are **atomic and durable**, which are two separate properties and need
//! two separate mechanisms:
//!
//! - *Atomic*: bytes go to a hidden temp file, then `rename` into place (atomic on
//!   the same filesystem), so an interrupted write leaves the old value intact
//!   rather than a truncated one.
//! - *Durable*: the temp file is `fsync`ed before the rename, and the base
//!   directory is `fsync`ed after it. Without the first, a crash can leave the
//!   renamed file present but empty or partially written — the rename metadata
//!   reaching disk before the data it points at. Without the second, the rename
//!   itself can be lost and the key reverts to its previous value.
//!
//! `rename` alone buys atomicity only. A store whose whole purpose is surviving
//! restarts has to pay for the `fsync`s too.
//!
//! Files are **owner-only** on Unix (#1819): a store holds the user's data —
//! often a session token — so every file is created `0600` and every directory
//! the store creates `0700`, whatever the process umask. The mode is given when
//! the file is created (`OpenOptionsExt::mode` with `create_new`), never set
//! afterwards, so the bytes are never readable by anyone else, not even for an
//! instant; that includes the temp file of the write-then-rename. A file that
//! was written with another mode (before this rule, or by hand) is replaced by
//! a `0600` one on its next `put`, since a `put` always renames a new file into
//! place. A base directory that already exists is the caller's and keeps its
//! mode ([`open_app_store`](crate::open_app_store) tightens its own to `0700`).
//! On Windows the files and directories take the ACL their parent directory
//! hands down; the user's data directory (`%APPDATA%`) is the user's own.
//!
//! # The worker thread
//!
//! The filesystem is blocking, and an `fsync` on a busy disk can take most of a
//! second, so no file work runs on the thread that polls (#3936): one worker
//! thread does it for every `FsStore` of the process ([`worker`]).
//!
//! - **An operation starts at the first poll of its future**, which queues it;
//!   making the future does nothing. Operations take effect one at a time in
//!   the order they were started, whichever store, clone or thread started
//!   them, so a `get` started after a `put` sees its value though the `put` has
//!   not resolved yet. (One order for the process also covers two stores opened
//!   on one directory by different paths. The price: a store on a slow disk
//!   holds up the others.)
//! - **A started operation finishes even if its future is dropped.** One whose
//!   future was never polled never happens.
//! - The future's waker is called from the worker, so any executor drives it,
//!   on any thread, with or without an event loop.
//! - The thread starts with the first operation and then sleeps between
//!   operations until the process ends. If it cannot be started the operation
//!   answers [`StorageError::Io`], and the next one tries again.
//!
//! # Process exit
//!
//! A normal exit waits for the `put`s and `delete`s already started, for at most
//! [`EXIT_LIMIT`](worker::EXIT_LIMIT) in all, from an `atexit` handler: `main`
//! returning (after `App::run`, or by a panic that unwinds out of it), and on
//! Unix `std::process::exit` too. On Windows `std::process::exit` ends every
//! other thread at once, so call [`finish_writes`](crate::finish_writes) before
//! it. Nothing waits when the process is killed, aborts (`panic = "abort"`
//! included) or calls `_exit`, as rinch does when the user closes an app whose
//! interface thread is stuck. A write cut short leaves the key's old value whole.
//! An exit called on the worker thread itself (by a waker, or a panic hook) does
//! not wait either, and a forked child leaves the writes to its parent.

mod files;
mod worker;

use std::path::PathBuf;
use std::sync::Arc;

use self::worker::{Kind, WORKER};
use crate::{StorageError, StorageFuture, StorageResult, Store};

#[cfg(all(unix, not(target_os = "android")))]
pub(crate) use self::files::restrict_dir;
pub(crate) use self::worker::finish_writes;

/// The longest encoded key this backend accepts, in bytes.
///
/// Each key maps to one file name, and every mainstream filesystem caps a single
/// name at 255 bytes. Note this bounds the *encoded* length: a byte outside
/// `[A-Za-z0-9_-]` costs 3 bytes, so a worst-case key is ~85 characters.
///
/// This is a native-only limit — IndexedDB imposes none — so a key near the bound
/// is a portability hazard. Keys that must work on both targets should stay well
/// under it.
pub const MAX_ENCODED_KEY_LEN: usize = 255;

/// A [`Store`] persisting each key as a file under a base directory.
///
/// Cheap to [`clone`](Clone) (the base path is behind an `Arc`); a clone points
/// at the same directory.
///
/// No operation does file work on the thread that polls it: one worker thread
/// does it, in the order the operations were started, that is first polled. A
/// started one finishes even if its future is dropped, and a normal exit waits a
/// bounded time for started writes; see [`finish_writes`](crate::finish_writes)
/// for the exits that do not.
///
/// After a `fork` without an `exec` the child has no worker thread: if the parent
/// had used a store, an operation started in the child never finishes. Fork
/// before the first one.
#[derive(Clone)]
pub struct FsStore {
    base: Arc<PathBuf>,
}

impl FsStore {
    /// Open (creating if needed) a store rooted at `base`.
    ///
    /// The directory is created here, on the calling thread, so later writes don't
    /// race on it: the one piece of file work that is not on the worker, and one
    /// that a busy disk can hold up. Two `FsStore`s pointing at the same `base`
    /// see the same data — that is the durability path the tests exercise
    /// (write, drop, reopen, read back).
    ///
    /// On Unix every directory this creates (`base` and any missing parent) is
    /// `0700`, and every file the store writes `0600` (#1819; see the module
    /// docs). A `base` that already exists keeps its mode.
    pub fn open(base: impl Into<PathBuf>) -> StorageResult<Self> {
        let base = base.into();
        files::create_dir_owner_only(&base)
            .map_err(|e| StorageError::Io(format!("create_dir_all {}: {e}", base.display())))?;
        Ok(Self {
            base: Arc::new(base),
        })
    }

    fn path_for(&self, key: &str) -> StorageResult<PathBuf> {
        // Rules shared with every other backend first, then the filename-length
        // bound that is specific to storing a key as a file.
        crate::validate_key(key)?;
        let name = encode_key(key);
        // A key becomes one file name, and file names are capped (255 bytes on
        // ext4/APFS/NTFS). Check it here so an over-long key is a clear, testable
        // `InvalidKey` instead of an `Io` error naming an internal temp path — the
        // caller otherwise cannot tell "key too long" from "disk full".
        if name.len() > MAX_ENCODED_KEY_LEN {
            return Err(StorageError::InvalidKey(format!(
                "key encodes to {} bytes, over the {MAX_ENCODED_KEY_LEN}-byte file-name limit \
                 (bytes outside [A-Za-z0-9_-] encode to 3 bytes each)",
                name.len()
            )));
        }
        Ok(self.base.join(name))
    }
}

impl Store for FsStore {
    fn get(&self, key: &str) -> StorageFuture<Option<Vec<u8>>> {
        let path = self.path_for(key);
        Box::pin(async move {
            let path = path?;
            WORKER.run(Kind::Read, move || files::read(&path)).await
        })
    }

    fn put(&self, key: &str, value: &[u8]) -> StorageFuture<()> {
        let path = self.path_for(key);
        let base = self.base.clone();
        let value = value.to_vec();
        Box::pin(async move {
            let path = path?;
            WORKER
                .run(Kind::Write, move || files::replace(&base, &path, &value))
                .await
        })
    }

    fn delete(&self, key: &str) -> StorageFuture<()> {
        let path = self.path_for(key);
        Box::pin(async move {
            let path = path?;
            WORKER.run(Kind::Write, move || files::remove(&path)).await
        })
    }

    fn list(&self, prefix: &str) -> StorageFuture<Vec<String>> {
        let base = self.base.clone();
        let prefix = prefix.to_string();
        Box::pin(WORKER.run(Kind::Read, move || files::list(&base, &prefix)))
    }
}

/// Reversibly encode a key to a single filesystem-safe file name.
///
/// Keeps `[A-Za-z0-9_-]` verbatim; percent-encodes every other byte as `%XX`.
/// That neutralizes `/`, `:`, `.`, whitespace and non-ASCII, so the key maps to
/// exactly one flat file with no traversal and no `.`/`..` names.
fn encode_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for &b in key.as_bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(hex_digit(b >> 4));
            out.push(hex_digit(b & 0x0f));
        }
    }
    out
}

/// Inverse of [`encode_key`]. Returns `None` for a malformed name (not one we
/// wrote), so a stray file in the directory is skipped rather than crashing.
fn decode_key(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = from_hex(bytes[i + 1])?;
            let lo = from_hex(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_digit(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        _ => (b'A' + (n - 10)) as char,
    }
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
