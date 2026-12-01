//! Where the system's copy of libmpv is looked for.
//!
//! The rule on every platform: never the current directory, and on Windows
//! never `PATH`. Either can be a folder a stranger's file was saved in.

use std::path::{Path, PathBuf};

/// The names and paths to try for the system's libmpv, in order.
///
/// - **Linux and other Unixes**: the sonames, resolved by the dynamic loader
///   (`ld.so.cache` and the system directories, plus `LD_LIBRARY_PATH` and the
///   program's rpath, which the person or the program sets). Given a bare
///   name it does not look in the current directory.
/// - **macOS**: absolute paths only. `dlopen` of a bare name there can fall
///   back to the current directory. An application bundle's `Frameworks`
///   folder first, then Homebrew's and MacPorts' prefixes.
/// - **Windows**: the folder of the running executable, then `System32`
///   (see [`open`]). Windows has no system-wide place mpv installs a library
///   into, so in practice "the system's copy" is one shipped beside the
///   program.
/// - **Android**: `libmpv.so` from the app's own native libraries.
pub(super) fn candidates() -> Vec<PathBuf> {
    if cfg!(target_os = "windows") {
        vec!["libmpv-2.dll".into(), "mpv-2.dll".into()]
    } else if cfg!(target_os = "android") {
        vec!["libmpv.so".into()]
    } else if cfg!(target_vendor = "apple") {
        macos_candidates(std::env::current_exe().ok().as_deref())
    } else {
        vec!["libmpv.so.2".into(), "libmpv.so.1".into()]
    }
}

/// The macOS list for a program at `exe`. Built on every platform so that the
/// tests can check it.
pub(super) fn macos_candidates(exe: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // Foo.app/Contents/MacOS/foo -> Foo.app/Contents/Frameworks
    if let Some(contents) = exe
        .and_then(Path::parent)
        .and_then(Path::parent)
        .filter(|dir| dir.is_absolute())
    {
        dirs.push(contents.join("Frameworks"));
    }
    dirs.extend(["/opt/homebrew/lib", "/usr/local/lib", "/opt/local/lib"].map(PathBuf::from));
    dirs.into_iter()
        .flat_map(|dir| ["libmpv.2.dylib", "libmpv.1.dylib"].map(|name| dir.join(name)))
        .collect()
}

/// Open the library at `path`: one of [`candidates`], or an absolute path.
///
/// # Safety
///
/// Runs the library's initialisers, and its own dependencies'.
#[cfg(unix)]
pub(super) unsafe fn open(path: &Path) -> Result<libloading::Library, libloading::Error> {
    use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
    // RTLD_NOW: a library with an unresolvable import fails here, not at the
    // first call that needs it.
    // SAFETY: the caller's.
    unsafe { Library::open(Some(path), RTLD_NOW | RTLD_LOCAL) }.map(Into::into)
}

/// Open the library at `path`: one of [`candidates`], or an absolute path.
///
/// # Safety
///
/// Runs the library's initialisers, and its own dependencies'.
#[cfg(windows)]
pub(super) unsafe fn open(path: &Path) -> Result<libloading::Library, libloading::Error> {
    use libloading::os::windows::{
        LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        LOAD_LIBRARY_SEARCH_SYSTEM32, Library,
    };
    // Any LOAD_LIBRARY_SEARCH_* flag replaces the default search, for the
    // library and for its dependencies: neither the current directory nor PATH
    // is looked at. The DLLs a libmpv needs are the system's, or are shipped
    // beside it (DLL_LOAD_DIR, which needs an absolute path, written with
    // backslashes: `std::path::absolute` normalizes the separators).
    let (path, flags) = if path.is_absolute() {
        (
            std::path::absolute(path).unwrap_or_else(|_| path.to_owned()),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    } else {
        (
            path.to_owned(),
            LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    // SAFETY: the caller's.
    unsafe { Library::load_with_flags(path, flags) }.map(Into::into)
}
