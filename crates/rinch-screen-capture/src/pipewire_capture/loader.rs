//! Opening libpipewire when a share first needs it (#3325).
//!
//! Nothing links libpipewire: a program built with screen capture starts on
//! a machine without PipeWire, and a share there is refused with
//! [`CaptureError::Unavailable`]. The library is opened by its soname, so
//! the dynamic loader's own search finds it, as it would have found a
//! linked one.
//!
//! As rinch-video's libmpv loader (#3116): a library that opens and has
//! every function is kept for the life of the process, never unloaded,
//! since PipeWire's own threads may run its code after a share ends. A
//! library that fails is closed again and nothing is remembered, so the
//! next attempt starts over (a library installed meanwhile is found).

use std::ffi::{CStr, OsString};
use std::sync::{Mutex, OnceLock, PoisonError};

use super::ffi::Symbols;
use crate::CaptureError;

/// The soname: libpipewire's ABI, 0.3.x and 1.x alike.
pub(crate) const SONAME: &str = "libpipewire-0.3.so.0";

/// A loaded libpipewire, initialized (`pw_init`).
pub(crate) struct Libpipewire {
    pub symbols: Symbols,
    /// What the library says it is, for the log.
    pub version: String,
    _library: libloading::Library,
}

/// Holds at most one [`Libpipewire`], for good. The process has one
/// ([`loader`]); tests make their own.
pub(crate) struct Loader {
    loaded: OnceLock<&'static Libpipewire>,
    /// Held across a load, so that two threads loading at once open the
    /// library once.
    loading: Mutex<()>,
    candidates: fn() -> Vec<OsString>,
}

fn system_candidates() -> Vec<OsString> {
    vec![SONAME.into()]
}

/// The process's loader.
pub(crate) fn loader() -> &'static Loader {
    static LOADER: Loader = Loader::new(system_candidates);
    &LOADER
}

impl Loader {
    pub(crate) const fn new(candidates: fn() -> Vec<OsString>) -> Self {
        Self {
            loaded: OnceLock::new(),
            loading: Mutex::new(()),
            candidates,
        }
    }

    /// The library already loaded, or else the system's, loaded now.
    pub(crate) fn get(&self) -> Result<&'static Libpipewire, CaptureError> {
        if let Some(lib) = self.loaded.get() {
            return Ok(lib);
        }
        let _loading = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(lib) = self.loaded.get() {
            return Ok(lib);
        }
        let mut reasons = Vec::new();
        for name in (self.candidates)() {
            match open(&name) {
                Ok(lib) => {
                    tracing::info!(
                        "rinch-screen-capture: loaded libpipewire {} ({})",
                        lib.version,
                        name.to_string_lossy()
                    );
                    return Ok(self.loaded.get_or_init(|| Box::leak(Box::new(lib))));
                }
                Err(reason) => reasons.push(format!("{}: {reason}", name.to_string_lossy())),
            }
        }
        Err(CaptureError::Unavailable(format!(
            "screen capture needs PipeWire, and libpipewire could not be loaded ({})",
            reasons.join("; ")
        )))
    }
}

fn open(name: &OsString) -> Result<Libpipewire, String> {
    // SAFETY: opening runs the library's initialisers; the name is
    // libpipewire's soname (or a test's), looked up the dynamic loader's
    // usual way.
    let library = unsafe { libloading::Library::new(name) }.map_err(|e| e.to_string())?;
    // SAFETY: a libpipewire-0.3 has these functions with these types, and
    // `library` is stored beside the result.
    let symbols = unsafe { Symbols::resolve(&library) }
        .map_err(|missing| format!("the library has no `{missing}`"))?;
    // SAFETY: `pw_init` may be called any number of times, from any thread,
    // with no arguments; the version is a static string.
    let version = unsafe {
        (symbols.pw_init)(std::ptr::null_mut(), std::ptr::null_mut());
        let v = (symbols.pw_get_library_version)();
        if v.is_null() {
            String::from("of an unknown version")
        } else {
            CStr::from_ptr(v).to_string_lossy().into_owned()
        }
    };
    Ok(Libpipewire {
        symbols,
        version,
        _library: library,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_library_is_unavailable_not_a_failure_to_start() {
        static MISSING: Loader = Loader::new(|| vec!["libpipewire-rinch-test-missing.so.0".into()]);
        match MISSING.get() {
            Err(CaptureError::Unavailable(why)) => {
                assert!(why.contains("libpipewire-rinch-test-missing"), "{why}")
            }
            Err(other) => panic!("expected Unavailable, got {other}"),
            Ok(_) => panic!("a library that does not exist was loaded"),
        }
        // Nothing was remembered: it is asked again.
        assert!(MISSING.loaded.get().is_none());
    }

    /// A library that is there but is not libpipewire (libc has none of its
    /// functions) is refused by name, and not kept.
    #[test]
    fn a_library_without_the_functions_is_refused() {
        static WRONG: Loader = Loader::new(|| vec!["libc.so.6".into()]);
        match WRONG.get() {
            Err(CaptureError::Unavailable(why)) => {
                assert!(why.contains("has no `pw_init`"), "{why}")
            }
            Err(other) => panic!("expected Unavailable, got {other}"),
            Ok(_) => panic!("libc was taken for libpipewire"),
        }
        assert!(WRONG.loaded.get().is_none());
    }

    /// Where libpipewire is installed, it loads, every function resolves,
    /// and a second ask gets the same one. Opening the library and
    /// `pw_init` open no capture and talk to no daemon. Skipped where the
    /// library is not installed; CI sets `RINCH_REQUIRE_LIBPIPEWIRE=1`
    /// where it is, so that a skip there fails.
    #[test]
    fn the_system_library_loads_where_it_is_installed() {
        static SYSTEM: Loader = Loader::new(system_candidates);
        let expected = std::env::var_os("RINCH_REQUIRE_LIBPIPEWIRE").is_some();
        match SYSTEM.get() {
            Ok(lib) => {
                assert!(!lib.version.is_empty());
                let again = SYSTEM.get().expect("loaded once, kept");
                assert!(std::ptr::eq(lib, again));
            }
            Err(e) => assert!(!expected, "libpipewire should be installed here: {e}"),
        }
    }
}
