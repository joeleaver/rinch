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
        /// What the dynamic loader answered for the last of them.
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
    /// Another libmpv is already loaded in this process, and stays: a library
    /// is never swapped or unloaded, whether or not a player is using it.
    #[non_exhaustive]
    AlreadyLoaded {
        /// The library in use.
        loaded: PathBuf,
        /// The library asked for.
        requested: PathBuf,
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
            Self::AlreadyLoaded { loaded, requested } => write!(
                f,
                "cannot load {}: libmpv is already loaded from {}",
                requested.display(),
                loaded.display()
            ),
            Self::Unsupported => write!(f, "libmpv is not used on this platform"),
        }
    }
}

impl std::error::Error for LibmpvError {}
