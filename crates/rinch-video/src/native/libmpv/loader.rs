//! Opening libmpv and keeping it.
//!
//! A library that passes every check is kept for the life of the process: it
//! is never unloaded and never swapped for another, because players and mpv's
//! own threads run its code. A library that fails one is closed again, unless
//! mpv's code has run (an mpv 0.33 is refused only after a core is made to ask
//! its release), and nothing is remembered, so the next attempt starts over.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use super::ffi::{ClientApiVersionFn, Symbols};
use super::{release, search};
use crate::libmpv_error::{LibmpvError, LibmpvVersion};

/// The oldest client API with everything used here: the software renderer
/// came with 1.109 (mpv 0.33). mpv 0.34 has the same, so `release` tells them
/// apart.
pub(crate) const MINIMUM: LibmpvVersion = LibmpvVersion::new(1, 109);

/// The newest major version whose ABI `ffi` describes.
const NEWEST_MAJOR: u32 = 2;

/// A loaded, checked libmpv.
pub(crate) struct Libmpv {
    pub symbols: Symbols,
    pub version: LibmpvVersion,
    /// The path or name it was opened by.
    pub path: PathBuf,
    /// Its file's real path, whatever it was opened by.
    canonical: Option<PathBuf>,
    /// Keeps `symbols` pointing at code. A `Libmpv` in use is `'static`, so
    /// this is never dropped.
    _library: libloading::Library,
}

impl std::fmt::Debug for Libmpv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Libmpv")
            .field("path", &self.path)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl Libmpv {
    /// The file it was loaded from, by an absolute path, if the system says.
    pub fn file(&self) -> Option<&Path> {
        self.canonical.as_deref().filter(|path| path.is_absolute())
    }

    /// mpv's text for an error code.
    pub fn error_string(&self, code: std::ffi::c_int) -> String {
        // SAFETY: mpv_error_string takes any code and returns a static,
        // NUL-terminated string (its "unknown error" for one it does not know).
        unsafe { std::ffi::CStr::from_ptr((self.symbols.mpv_error_string)(code)) }
            .to_string_lossy()
            .into_owned()
    }
}

/// Holds at most one [`Libmpv`], for good. The process has one ([`loader`]);
/// tests make their own.
pub(crate) struct Loader {
    loaded: OnceLock<&'static Libmpv>,
    /// Held across a load, so that two threads loading at once open the
    /// library once and both get the same answer.
    loading: Mutex<()>,
    candidates: fn() -> Vec<PathBuf>,
}

/// The process's loader.
pub(crate) fn loader() -> &'static Loader {
    static LOADER: Loader = Loader::new(search::candidates);
    &LOADER
}

impl Loader {
    pub const fn new(candidates: fn() -> Vec<PathBuf>) -> Self {
        Self {
            loaded: OnceLock::new(),
            loading: Mutex::new(()),
            candidates,
        }
    }

    /// The library already loaded, or else the system's, loaded now.
    pub fn get(&self) -> Result<&'static Libmpv, LibmpvError> {
        if let Some(lib) = self.loaded.get() {
            return Ok(lib);
        }
        // A panic under this lock leaves nothing half-done: `loaded` is set
        // last, in one step.
        let _loading = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(lib) = self.loaded.get() {
            return Ok(lib);
        }
        let tried = (self.candidates)();
        // A library that is there but unusable says more than one that is not.
        let mut unusable = None;
        let mut reasons = Vec::new();
        for path in &tried {
            match open(path) {
                Ok(lib) => return Ok(self.keep(lib)),
                Err(error @ LibmpvError::CannotOpen { .. }) => reasons.push(error.to_string()),
                Err(error) => {
                    tracing::warn!("rinch-video: {error}");
                    unusable = unusable.or(Some(error));
                }
            }
        }
        Err(unusable.unwrap_or_else(|| LibmpvError::NotFound {
            tried,
            reason: reasons.join("; "),
        }))
    }

    /// Load the library at an absolute path. See [`crate::load_from`].
    pub fn load_from(&self, path: &Path) -> Result<&'static Libmpv, LibmpvError> {
        if !path.is_absolute() {
            return Err(LibmpvError::RelativePath(path.to_owned()));
        }
        let _loading = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(&lib) = self.loaded.get() {
            let same = lib.path == path
                || (lib.canonical.is_some() && lib.canonical == path.canonicalize().ok());
            return if same {
                Ok(lib)
            } else {
                Err(LibmpvError::AlreadyLoaded {
                    loaded: lib.path.clone(),
                    requested: path.to_owned(),
                })
            };
        }
        Ok(self.keep(open(path)?))
    }

    /// Keep `lib` for good. Called with `loading` held and `loaded` empty.
    fn keep(&self, lib: Libmpv) -> &'static Libmpv {
        tracing::info!(
            "rinch-video: loaded libmpv client API {} from {}",
            lib.version,
            lib.path.display()
        );
        self.loaded.get_or_init(|| Box::leak(Box::new(lib)))
    }
}

/// Open one library, check its version and resolve everything used.
fn open(path: &Path) -> Result<Libmpv, LibmpvError> {
    // SAFETY: opening runs the library's initialisers. The path is either one
    // of the system's libmpv names, looked for only where `search` says, or an
    // absolute path the application chose to run code from.
    let library = unsafe { search::open(path) }.map_err(|e| LibmpvError::CannotOpen {
        path: path.to_owned(),
        reason: e.to_string(),
    })?;
    let (found, file) = {
        // SAFETY: the type is the function's declaration, the same in every
        // version of the API.
        let version = unsafe { library.get::<ClientApiVersionFn>(b"mpv_client_api_version\0") }
            .map_err(|_| LibmpvError::MissingSymbol {
                path: path.to_owned(),
                symbol: "mpv_client_api_version",
            })?;
        // SAFETY: takes nothing, touches no state, returns a constant.
        let raw = unsafe { version() };
        let (major, minor) = ((raw >> 16) as u16, raw as u16);
        let found = LibmpvVersion::new(major.into(), minor.into());
        (found, search::file_of(*version as *const c_void))
    };
    if found < MINIMUM || found.major > NEWEST_MAJOR {
        return Err(LibmpvError::UnsupportedVersion {
            path: path.to_owned(),
            found,
            minimum: MINIMUM,
        });
    }
    // SAFETY: the version just checked is one `ffi` describes, and the
    // `Library` is stored beside the result.
    let symbols = unsafe { Symbols::resolve(&library, path) }?;
    if found.major < 2 {
        let refusal = match release::ask(&symbols, path) {
            Ok(mpv) if release::is_supported(&mpv) => None,
            Ok(mpv) => Some(LibmpvError::UnsupportedRelease {
                path: path.to_owned(),
                found: mpv,
                minimum: release::OLDEST,
            }),
            Err(error) => Some(error),
        };
        if let Some(error) = refusal {
            // mpv has run: it made a core, and destroyed it. Whatever it or a
            // library it depends on left behind (a thread, a thread-local
            // destructor, a handler registered with the C runtime) may still
            // call into it, so it is not unloaded.
            std::mem::forget(library);
            return Err(error);
        }
    }
    let absolute = path.is_absolute().then(|| path.to_owned());
    Ok(Libmpv {
        symbols,
        version: found,
        path: path.to_owned(),
        // Now: a path the dynamic loader made of a relative folder is only
        // right until the current directory changes.
        canonical: file.or(absolute).and_then(|file| file.canonicalize().ok()),
        _library: library,
    })
}
