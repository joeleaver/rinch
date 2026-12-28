//! The blocking file work of an [`FsStore`](super::FsStore): what its worker
//! thread runs. How a value is made atomic, durable and owner-only is in the
//! [parent module's docs](super).

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use super::decode_key;
use crate::{StorageError, StorageResult};

/// The bytes at `path`, or `None` when there is no such file.
pub(super) fn read(path: &Path) -> StorageResult<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(StorageError::Io(format!("read {}: {e}", path.display()))),
    }
}

/// Make `value` the contents of `path`, a file directly under `base`.
pub(super) fn replace(base: &Path, path: &Path, value: &[u8]) -> StorageResult<()> {
    let tmp = base.join(temp_name());
    // Write + flush the contents to disk *before* the rename publishes the
    // name. Otherwise a crash can order the rename ahead of the data and
    // leave a present-but-empty file — losing the old value and the new one.
    if let Err(e) = write_and_sync(&tmp, value) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    // Atomic replace. On failure, don't leak the temp file.
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(StorageError::Io(format!(
            "rename {} -> {}: {e}",
            tmp.display(),
            path.display()
        )));
    }
    // Flush the directory entry so the rename itself survives a crash.
    sync_dir(base)
}

/// Remove `path`; no such file is not an error.
pub(super) fn remove(path: &Path) -> StorageResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(StorageError::Io(format!("remove {}: {e}", path.display()))),
    }
}

/// The keys under `base` that start with `prefix`.
pub(super) fn list(base: &Path, prefix: &str) -> StorageResult<Vec<String>> {
    let mut keys = Vec::new();
    let entries = match fs::read_dir(base) {
        Ok(rd) => rd,
        // A never-written store lists as empty rather than erroring.
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(keys),
        Err(e) => {
            return Err(StorageError::Io(format!(
                "read_dir {}: {e}",
                base.display()
            )));
        }
    };
    for entry in entries {
        let entry = entry.map_err(|e| StorageError::Io(format!("dir entry: {e}")))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // Skip internal temp files. An encoded key never starts with '.'
        // (a literal '.' encodes to "%2E"), so this only drops our own.
        if name.starts_with('.') {
            continue;
        }
        if let Some(key) = decode_key(name)
            && key.starts_with(prefix)
        {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// Write `value` to `path` and flush it all the way to the storage device.
///
/// `fs::write` only hands the bytes to the page cache; `sync_all` is what
/// makes them survive a crash.
///
/// `path` is a fresh temp name, so the file is created new (`create_new`): on
/// Unix with mode `0600`, given at creation so it is never readable by another
/// user (#1819). A file that existed would keep its own mode.
fn write_and_sync(path: &Path, value: &[u8]) -> StorageResult<()> {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options
        .open(path)
        .map_err(|e| StorageError::Io(format!("create {}: {e}", path.display())))?;
    f.write_all(value)
        .map_err(|e| StorageError::Io(format!("write {}: {e}", path.display())))?;
    f.sync_all()
        .map_err(|e| StorageError::Io(format!("sync {}: {e}", path.display())))?;
    Ok(())
}

/// `create_dir_all`, with every directory it creates `0700` on Unix (#1819).
pub(super) fn create_dir_owner_only(dir: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Make an existing directory owner-only (`0700`) on Unix; nothing elsewhere.
/// For a directory rinch names and owns ([`open_app_store`](crate::open_app_store)'s).
#[cfg(all(unix, not(target_os = "android")))]
pub(crate) fn restrict_dir(dir: &Path) -> StorageResult<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
        .map_err(|e| StorageError::Io(format!("chmod 0700 {}: {e}", dir.display())))
}

/// Flush a directory's entries so a `rename` into it is durable.
///
/// POSIX-only: a rename is a directory metadata change, and on Unix the way to
/// commit it is to `fsync` the directory itself.
#[cfg(unix)]
fn sync_dir(dir: &Path) -> StorageResult<()> {
    fs::File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| StorageError::Io(format!("sync dir {}: {e}", dir.display())))
}

/// Non-Unix fallback.
///
/// Windows has no directory-`fsync` equivalent — a directory can't be opened as a
/// file, and `MoveFileEx`-style replacement is journaled by the filesystem rather
/// than flushed by the caller. The `sync_all` on the file itself (above) is the
/// part that carries over, and is done.
#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> StorageResult<()> {
    Ok(())
}

/// A unique, hidden temp file name for the write-then-rename dance.
///
/// The `.` prefix keeps it out of [`list`] results, and the pid +
/// process-lifetime counter make concurrent writers (and concurrent keys) pick
/// distinct temp files.
fn temp_name() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(".tmp-{pid}-{n}-{nanos}")
}
