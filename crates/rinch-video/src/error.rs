//! Why a player could not be created, or could not load a file.

use std::fmt;

use crate::libmpv_error::LibmpvError;

/// Why a player could not be created.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum VideoError {
    /// libmpv is not available.
    Libmpv(LibmpvError),
    /// mpv refused something.
    #[non_exhaustive]
    Mpv {
        /// What was asked of it.
        action: &'static str,
        /// mpv's reason.
        message: String,
    },
    /// An option an untrusted player must have could not be set, so the player
    /// was not created.
    #[non_exhaustive]
    RequiredOption {
        /// mpv's name for the option.
        name: &'static str,
        /// mpv's reason.
        message: String,
    },
    /// The source cannot be played: for an untrusted player, anything but a
    /// local file.
    Source(String),
    /// The event thread could not be started.
    Thread(String),
    /// This platform has no untrusted player.
    UntrustedUnsupported,
    /// The decoder process of an isolated player could not be started, or
    /// failed before it was ready.
    DecoderProcess(String),
    /// This platform has no isolated player
    /// ([`UntrustedOptions::isolated`](crate::UntrustedOptions::isolated)).
    IsolationUnsupported,
}

impl fmt::Display for VideoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Libmpv(e) => e.fmt(f),
            Self::Mpv { action, message } => write!(f, "mpv could not {action}: {message}"),
            Self::RequiredOption { name, message } => write!(
                f,
                "an untrusted player needs mpv's option {name}, which could not be set: {message}"
            ),
            Self::Source(message) => write!(f, "cannot play this source: {message}"),
            Self::Thread(message) => write!(f, "cannot start the video thread: {message}"),
            Self::UntrustedUnsupported => {
                write!(f, "untrusted players are not supported on this platform")
            }
            Self::DecoderProcess(message) => write!(f, "the decoder process failed: {message}"),
            Self::IsolationUnsupported => write!(
                f,
                "decoding in a separate process is not supported on this platform"
            ),
        }
    }
}

impl std::error::Error for VideoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Libmpv(e) => Some(e),
            _ => None,
        }
    }
}

impl From<LibmpvError> for VideoError {
    fn from(e: LibmpvError) -> Self {
        Self::Libmpv(e)
    }
}
