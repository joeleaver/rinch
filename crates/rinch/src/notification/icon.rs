//! The icon file handed to the platform: written to a private directory,
//! once per distinct image.

/// Write `png` to a directory only this user can write, and answer its path.
/// One file per distinct image (named by a hash of its bytes), written once;
/// macOS gets a fresh copy per notification, since the system moves an
/// attachment into its own store.
pub(super) fn write_icon(png: &[u8]) -> Result<std::path::PathBuf, String> {
    write_icon_in(&icon_dir(), png)
}

/// Where icons go. Not a shared `/tmp` directory: another local user could
/// predict the names there and plant a file or a symlink. On Unix it is
/// `$XDG_RUNTIME_DIR` (per user, 0700 by specification), else the user's
/// cache directory; macOS's and Windows's temporary directories are per user
/// already. [`write_icon_in`] checks the directory either way.
fn icon_dir() -> std::path::PathBuf {
    const NAME: &str = "rinch-notifications";
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let nonempty = |v: Option<std::ffi::OsString>| v.filter(|v| !v.is_empty());
        if let Some(run) = nonempty(std::env::var_os("XDG_RUNTIME_DIR")) {
            return std::path::PathBuf::from(run).join(NAME);
        }
        if let Some(cache) = nonempty(std::env::var_os("XDG_CACHE_HOME")) {
            return std::path::PathBuf::from(cache).join(NAME);
        }
        if let Some(home) = nonempty(std::env::var_os("HOME")) {
            return std::path::PathBuf::from(home).join(".cache").join(NAME);
        }
    }
    std::env::temp_dir().join(NAME)
}

/// [`write_icon`] into `dir`, which is made private (0700 on Unix) and
/// refused unless it is a real directory with no group or other access —
/// one this process could then not write into unless it owns it. The file is
/// written under a fresh name opened with `create_new` (which neither follows
/// a symlink nor reuses a file) and renamed into place.
pub(crate) fn write_icon_in(
    dir: &std::path::Path,
    png: &[u8],
) -> Result<std::path::PathBuf, String> {
    use std::hash::{Hash, Hasher};
    use std::io::Write;
    let err = |p: &std::path::Path, e: std::io::Error| format!("{}: {e}", p.display());

    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| err(parent, e))?;
    }
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    match builder.create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(err(dir, e)),
    }
    let meta = std::fs::symlink_metadata(dir).map_err(|e| err(dir, e))?;
    if !meta.file_type().is_dir() {
        return Err(format!("{} is not a directory", dir.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(format!(
                "{} is open to other users (mode {:o}); refusing to write the icon there",
                dir.display(),
                meta.permissions().mode() & 0o777
            ));
        }
    }

    let mut h = std::collections::hash_map::DefaultHasher::new();
    png.hash(&mut h);
    let hash = h.finish();
    let path = dir.join(format!("{hash:016x}.png"));
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
        return Ok(path);
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = dir.join(format!(
        "{hash:016x}.{}.{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp).map_err(|e| err(&tmp, e))?;
    let written = file.write_all(png).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = written.and_then(|()| std::fs::rename(&tmp, &path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err(&path, e));
    }
    Ok(path)
}
