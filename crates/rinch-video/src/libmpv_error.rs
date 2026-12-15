//! Why libmpv could not be loaded, and its version.

use std::fmt;
use std::path::PathBuf;

/// A libmpv client API version (`mpv_client_api_version`), not mpv's own
/// release number: mpv 0.37 has client API 2.2, for example.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub struct LibmpvVersion {
    /// The major version. A library of another major has another ABI.
    pub major: u32,
    /// The minor version.
    pub minor: u32,
}

impl LibmpvVersion {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) const fn new(major: u32, minor: u32) -> Self {
        Self { major, minor }
    }
}

impl fmt::Display for LibmpvVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Why libmpv is not available.
///
/// None of these is remembered: a later load can succeed, from the same place
/// or another.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LibmpvError {
    /// The path given to [`load_from`](crate::load_from) is not absolute. A
    /// relative one would be looked up in whatever the current directory is.
    RelativePath(PathBuf),
    /// The system has no libmpv where this crate looks.
    #[non_exhaustive]
    NotFound {
        /// The names and paths tried, in order.
        tried: Vec<PathBuf>,
        /// What the dynamic loader answered for each of them: one can be
        /// there, and lack a library it needs.
        reason: String,
    },
    /// The library could not be opened: no such file, not a library, built for
    /// another machine, or one of *its* dependencies is missing.
    #[non_exhaustive]
    CannotOpen {
        /// The library.
        path: PathBuf,
        /// The dynamic loader's message.
        reason: String,
    },
    /// The library opened, but a function this crate needs is not in it.
    #[non_exhaustive]
    MissingSymbol {
        /// The library.
        path: PathBuf,
        /// The function.
        symbol: &'static str,
    },
    /// The library's client API is too old, or of a major version this crate
    /// does not know.
    #[non_exhaustive]
    UnsupportedVersion {
        /// The library.
        path: PathBuf,
        /// Its client API version.
        found: LibmpvVersion,
        /// The oldest client API version supported.
        minimum: LibmpvVersion,
    },
    /// The client API is one that several releases of mpv have, and this is
    /// not one of those supported, or does not say which it is.
    #[non_exhaustive]
    UnsupportedRelease {
        /// The library.
        path: PathBuf,
        /// What it says of its version (mpv's `mpv-version`).
        found: String,
        /// The oldest release supported, `(0, 34)` for mpv 0.34.
        minimum: (u32, u32),
    },
    /// The library could not start mpv to say which release it is: it has a
    /// client API that several releases of mpv share, and is asked through a
    /// core that it failed to create or initialize, or that did not answer.
    /// Such a library could not make a player either.
    #[non_exhaustive]
    CannotStart {
        /// The library.
        path: PathBuf,
        /// The step that failed and mpv's reason, such as "mpv_initialize
        /// failed: ...".
        reason: String,
    },
    /// Another libmpv is already loaded in this process, and stays: a library
    /// is never swapped or unloaded, whether or not a player is using it.
    #[non_exhaustive]
    AlreadyLoaded {
        /// The library in use.
        loaded: PathBuf,
        /// The library asked for.
        requested: PathBuf,
    },
    /// The process's `LC_NUMERIC` is not "C", and mpv works in no other: it
    /// reads and writes numbers with a decimal point. From creating a player,
    /// and from loading an mpv 0.34. Only Unix tells; on Windows it is a
    /// [`VideoError::Mpv`](crate::VideoError::Mpv).
    ///
    /// A Rust program starts in the "C" locale and keeps it, until something
    /// calls `setlocale` (GTK and Qt do when they start). The application then
    /// sets it back with `setlocale(LC_NUMERIC, "C")`, at its start and before
    /// it has other threads: `setlocale` is not safe beside them, which is why
    /// this crate does not call it.
    #[non_exhaustive]
    NumericLocale {
        /// What `LC_NUMERIC` is.
        found: String,
    },
    /// This platform does not use libmpv (the web).
    Unsupported,
}

impl fmt::Display for LibmpvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RelativePath(path) => {
                write!(f, "libmpv path is not absolute: {}", path.display())
            }
            Self::NotFound { tried, reason } => {
                write!(f, "libmpv was not found (tried")?;
                for path in tried {
                    write!(f, " {}", path.display())?;
                }
                write!(f, "): {reason}")
            }
            Self::CannotOpen { path, reason } => {
                write!(f, "cannot open {}: {reason}", path.display())
            }
            Self::MissingSymbol { path, symbol } => {
                write!(f, "{} has no function {symbol}", path.display())
            }
            Self::UnsupportedVersion {
                path,
                found,
                minimum,
            } => write!(
                f,
                "{} has libmpv client API {found}, which is not supported (the oldest that is: \
                 {minimum})",
                path.display()
            ),
            Self::UnsupportedRelease {
                path,
                found,
                minimum: (major, minor),
            } => write!(
                f,
                "{} is {found}, which is not supported (the oldest that is: mpv {major}.{minor})",
                path.display()
            ),
            Self::CannotStart { path, reason } => {
                write!(f, "{} could not start mpv: {reason}", path.display())
            }
            Self::AlreadyLoaded { loaded, requested } => write!(
                f,
                "cannot load {}: libmpv is already loaded from {}",
                requested.display(),
                loaded.display()
            ),
            Self::NumericLocale { found } => write!(
                f,
                "mpv needs LC_NUMERIC to be \"C\", and it is \"{found}\": set it at the \
                 program's start, before it has threads"
            ),
            Self::Unsupported => write!(f, "libmpv is not used on this platform"),
        }
    }
}

impl std::error::Error for LibmpvError {}
