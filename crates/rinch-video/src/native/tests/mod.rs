//! Tests against a real libmpv.
//!
//! They use the system's, or the one `RINCH_TEST_LIBMPV` names by absolute
//! path. With neither they print that they are skipped, unless
//! `RINCH_REQUIRE_LIBMPV` is set, as CI does, in which case they fail.
//!
//! Every player here has `ao=null`: no test makes a sound.

mod decoders;
#[cfg(target_os = "linux")]
mod each_alone;
#[cfg(target_os = "linux")]
mod hostile;
mod limits;
pub(in crate::native) mod media;
mod options;
mod paused;
mod pinned;
mod replay;
mod seek;
mod untrusted_player;

use std::cell::RefCell;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::libmpv::handle::Uninitialized;
use super::libmpv::loader::{Libmpv, loader};
use super::mpv_player::MpvPlayer;
use crate::options::{PlayerOptions, UntrustedOptions};
use crate::player::{PlaybackState, VideoPlayerBackend};

/// The libmpv to test against, or `None` to skip.
pub(in crate::native) fn libmpv() -> Option<&'static Libmpv> {
    let result = match std::env::var_os("RINCH_TEST_LIBMPV") {
        Some(path) => loader().load_from(path.as_ref()),
        None => loader().get(),
    };
    match result {
        Ok(lib) => Some(lib),
        Err(e) => {
            let required = std::env::var_os("RINCH_REQUIRE_LIBMPV").is_some();
            assert!(!required, "RINCH_REQUIRE_LIBMPV is set, but: {e}");
            eprintln!("SKIPPED: {e}");
            None
        }
    }
}

/// Return from the test when there is no libmpv to run it with.
macro_rules! libmpv_or_skip {
    () => {
        match crate::native::tests::libmpv() {
            Some(lib) => lib,
            None => return,
        }
    };
}
use libmpv_or_skip;

fn untrusted() -> PlayerOptions {
    PlayerOptions::new().untrusted(UntrustedOptions::new())
}

/// A player under test and every frame it rendered.
struct Player {
    mpv: MpvPlayer,
    frames: Arc<Mutex<Vec<Frame>>>,
    /// Every state seen, without repeats.
    states: RefCell<Vec<PlaybackState>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    width: u32,
    height: u32,
    middle: [u8; 4],
}

/// Whether this mpv is built with Lua, as far as its options tell.
fn has_lua(lib: &'static Libmpv) -> bool {
    let has = Player::new(lib, &PlayerOptions::new())
        .get("options/ytdl")
        .is_some();
    if !has {
        eprintln!("SKIPPED: what needs an mpv with Lua");
    }
    has
}

impl Player {
    fn new(lib: &'static Libmpv, options: &PlayerOptions) -> Self {
        Self::with(lib, options, |_| {})
    }

    fn with(
        lib: &'static Libmpv,
        options: &PlayerOptions,
        before_init: impl FnOnce(&Uninitialized),
    ) -> Self {
        let mpv = MpvPlayer::new(lib, options, |core| {
            assert!(core.set_option(c"ao", c"null") >= 0);
            before_init(core);
        })
        .unwrap();
        let frames = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&frames);
        mpv.set_frame_sink(Arc::new(move |pixels, width, height| {
            assert_eq!(pixels.len(), width as usize * height as usize * 4);
            let at = (height as usize / 2 * width as usize + width as usize / 2) * 4;
            sink.lock().unwrap().push(Frame {
                width,
                height,
                middle: pixels[at..at + 4].try_into().unwrap(),
            });
        }));
        Self {
            mpv,
            frames,
            states: RefCell::default(),
        }
    }

    /// Play a file the way an app does. A file an untrusted player refuses is
    /// a state, not a panic.
    fn play(&self, path: &std::path::Path) {
        self.mpv.signals.state.set(PlaybackState::Loading);
        self.mpv.set_source(path.to_str().unwrap());
    }

    fn state(&self) -> PlaybackState {
        self.mpv.signals.state.get()
    }

    fn poll(&self) {
        self.mpv.poll_updates();
        let state = self.state();
        let mut states = self.states.borrow_mut();
        if states.last() != Some(&state) {
            states.push(state);
        }
    }

    /// Run until `done`, as the event loop does. False if it took too long.
    fn until(&self, mut done: impl FnMut(&Self) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            self.poll();
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        false
    }

    /// Run until the file has ended or failed, which it must.
    fn run(&self) -> PlaybackState {
        let over = |p: &Self| matches!(p.state(), PlaybackState::Ended | PlaybackState::Error(_));
        assert!(
            self.until(over),
            "the file neither ended nor failed: {:?}",
            self.states
        );
        self.state()
    }

    fn frames(&self) -> Vec<Frame> {
        self.frames.lock().unwrap().clone()
    }

    /// The size of the last frame rendered. The first ones may be smaller or
    /// larger: until mpv reports a picture's size, half at a time, they are
    /// rendered at the size the container declares.
    fn last_size(&self) -> Option<(u32, u32)> {
        self.sizes().last().copied()
    }

    /// The sizes of the frames rendered, without repeats.
    fn sizes(&self) -> Vec<(u32, u32)> {
        let mut sizes: Vec<_> = self.frames().iter().map(|f| (f.width, f.height)).collect();
        sizes.dedup();
        sizes
    }

    /// Every decoder this libmpv has, as `(codec, decoder)`.
    fn decoders(&self) -> Vec<(String, String)> {
        let count = self.get("decoder-list/count").unwrap().parse().unwrap();
        (0..count)
            .map(|i: usize| {
                let field = |name| self.get(&format!("decoder-list/{i}/{name}")).unwrap();
                (field("codec"), field("driver"))
            })
            .collect()
    }

    fn get(&self, property: &str) -> Option<String> {
        self.mpv
            .core
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_str(property)
    }
}

/// A folder with files in it.
fn folder(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, data) in files {
        std::fs::write(dir.path().join(name), data).unwrap();
    }
    dir
}
