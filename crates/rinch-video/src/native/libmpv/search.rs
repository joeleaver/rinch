//! Where the system's copy of libmpv is looked for.
//!
//! Nothing here asks for the current directory, or on Windows for `PATH`.
//! Either can be a folder a stranger's file was saved in. What the person's or
//! the program's own settings of the dynamic loader add is searched too, and
//! on Unix those can name the current directory (see [`candidates`]).

use std::ffi::c_void;
use std::path::{Path, PathBuf};

/// The names and paths to try for the system's libmpv, in order.
///
/// - **Linux and other Unixes**: the sonames, resolved by the dynamic loader
///   (`ld.so.cache` and the system directories, plus `LD_LIBRARY_PATH` and the
///   program's rpath, which the person or the program sets). With none of
///   these, a bare name is not looked up in the current directory. An **empty
///   or relative element** of `LD_LIBRARY_PATH` (as in `LD_LIBRARY_PATH=:/x`)
///   or of the rpath is the current directory, or a folder in it, and is
///   searched: that is the loader's rule, for every library of the program.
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
    // Foo.app/Contents/MacOS/foo -> Foo.app/Contents/Frameworks, and only from
    // an application bundle: a program elsewhere, or in a folder of that
    // layout named otherwise (`x.zip/Contents/MacOS`), may be in a folder
    // anyone saves files in.
    if let Some(contents) = exe
        .and_then(Path::parent)
        .filter(|dir| dir.ends_with("Contents/MacOS") && dir.has_root())
        .and_then(Path::parent)
        .filter(|contents| {
            let bundle = contents.parent().and_then(Path::extension);
            bundle.is_some_and(|extension| extension == "app")
        })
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

/// The path of the loaded library that `address`, a function's, is in.
#[cfg(unix)]
pub(super) fn file_of(address: *const c_void) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut info = std::mem::MaybeUninit::<libc::Dl_info>::zeroed();
    // SAFETY: dladdr takes any address and writes a Dl_info, whose name is
    // NUL-terminated and lives as long as the library, which is loaded.
    unsafe {
        if libc::dladdr(address, info.as_mut_ptr()) == 0 {
            return None;
        }
        let name = info.assume_init().dli_fname;
        if name.is_null() {
            return None;
        }
        let name = std::ffi::CStr::from_ptr(name).to_bytes();
        Some(std::ffi::OsStr::from_bytes(name).into())
    }
}

/// The path of the loaded library that `address`, a function's, is in.
#[cfg(windows)]
pub(super) fn file_of(address: *const c_void) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module: HMODULE = std::ptr::null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: FROM_ADDRESS makes the second argument any address, and the
    // handle is written to `module`.
    if unsafe { GetModuleHandleExW(flags, address.cast(), &mut module) } == 0 {
        return None;
    }
    // The longest path Windows has.
    let mut name = vec![0u16; 32_768];
    // SAFETY: the buffer is as long as said, and the library stays loaded.
    let len = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) };
    // 0 is a failure, and a full buffer one that was too short.
    let len = usize::try_from(len)
        .ok()
        .filter(|&n| n > 0 && n < name.len())?;
    Some(std::ffi::OsString::from_wide(&name[..len]).into())
}
