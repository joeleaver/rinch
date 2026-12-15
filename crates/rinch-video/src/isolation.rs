//! Decoding untrusted files in a process of their own (#3121).
//!
//! The design is `docs/design/video-isolated-decoder.md`.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How an untrusted player's decoder process is run. See
/// [`UntrustedOptions::isolated`](crate::UntrustedOptions::isolated).
#[derive(Debug, Clone)]
pub struct Isolation {
    pub(crate) memory_limit: u64,
    pub(crate) timeout: Duration,
    pub(crate) executable: Option<PathBuf>,
    /// Arguments for the program, after its name. Tests start their own test
    /// binary, which needs the name of the test that serves as the decoder.
    pub(crate) args: Vec<OsString>,
    /// mpv's `ao` in the decoder, for tests: no test makes a sound.
    pub(crate) audio_output: Option<String>,
}

impl Default for Isolation {
    /// A memory limit of 1 GiB, and 10 seconds to answer.
    fn default() -> Self {
        Self {
            memory_limit: 1 << 30,
            timeout: Duration::from_secs(10),
            executable: None,
            args: Vec::new(),
            audio_output: None,
        }
    }
}

impl Isolation {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// The most memory the decoder process may have, in bytes: its heap,
    /// thread stacks and every other private writable mapping (Linux's
    /// `RLIMIT_DATA`). Libraries' code and the memory that carries pictures to
    /// the app do not count.
    ///
    /// A file that needs more fails in that process, which ends, and the
    /// player's state becomes [`PlaybackState::Error`](crate::PlaybackState::Error).
    /// 1 GiB by default; video that is both large and keeps many pictures,
    /// such as 8K with many reference frames, needs more.
    pub fn memory_limit(mut self, bytes: u64) -> Self {
        self.memory_limit = bytes;
        self
    }

    /// How long the decoder process may go without answering before it is
    /// taken to have hung and is killed. It answers at least once a second
    /// while it runs. 10 seconds by default.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Run `program` as the decoder process, rather than this program again.
    /// Its `main` must call [`run_isolated_decoder_if_asked`] first, as an
    /// app's own does.
    pub fn executable(mut self, program: impl Into<PathBuf>) -> Self {
        self.executable = Some(program.into());
        self
    }
}

/// Set once this process has called [`run_isolated_decoder_if_asked`], which
/// then says that its `main` does: a child started from the same program will
/// call it too, rather than run the app.
static ASKED: AtomicBool = AtomicBool::new(false);

/// Whether [`run_isolated_decoder_if_asked`] has been called in this process.
pub(crate) fn decoder_call_made() -> bool {
    ASKED.load(Ordering::Acquire)
}

/// If this process was started as an isolated player's decoder, be that
/// decoder: this never returns. Otherwise return at once.
///
/// **Call it first in `main`**, before anything else the program does, in
/// every program that creates players with
/// [`UntrustedOptions::isolated`](crate::UntrustedOptions::isolated): the
/// decoder process is the same program started again (unless
/// [`Isolation::executable`] names another), and it must not run the app.
///
/// ```ignore
/// fn main() {
///     rinch::video::run_isolated_decoder_if_asked();
///     App::new(app).run();
/// }
/// ```
///
/// An isolated player refuses to start this program as its decoder unless
/// this process called it.
///
/// A program is the decoder when the variable `RINCH_VIDEO_DECODER` names
/// a Unix socket it inherited. Elsewhere than on Linux, it always returns.
pub fn run_isolated_decoder_if_asked() {
    ASKED.store(true, Ordering::Release);
    #[cfg(target_os = "linux")]
    crate::native::isolated::serve_if_asked();
}
