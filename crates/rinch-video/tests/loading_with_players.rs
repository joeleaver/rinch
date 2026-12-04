//! **A program of its own**: it loads the real libmpv into the process, and a
//! loaded library stays for the process's life; it needs a process that has
//! loaded none.
//!
//! Loading around live players, with a real libmpv (see `src/native/tests`
//! for `RINCH_TEST_LIBMPV` and `RINCH_REQUIRE_LIBMPV`). A single test, because
//! what is loaded stays.

mod support {
    pub mod stub;
}

use rinch_video::{
    LibmpvError, PlaybackState, PlayerOptions, UntrustedOptions, load, load_from,
    try_use_video_player_with,
};
use support::stub;

#[test]
fn a_library_is_not_swapped_with_or_without_live_players() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();

    // Failures first: the real one must still load after them.
    let old = stub::build(dir, "old", (1, 50), &[]);
    assert!(load_from(&old).is_err());
    assert!(load_from(&dir.join("missing")).is_err());

    let loaded = match std::env::var_os("RINCH_TEST_LIBMPV") {
        Some(path) => load_from(path.as_ref()).and_then(|()| load()),
        None => load(),
    };
    let version = match loaded {
        Ok(version) => version,
        Err(e) => {
            let required = std::env::var_os("RINCH_REQUIRE_LIBMPV").is_some();
            assert!(!required, "RINCH_REQUIRE_LIBMPV is set, but: {e}");
            eprintln!("SKIPPED: {e}");
            return;
        }
    };

    let other = stub::build(dir, "other", (2, 2), &stub::symbols());
    let refuses_another = || {
        let error = load_from(&other).unwrap_err();
        assert!(
            matches!(error, LibmpvError::AlreadyLoaded { .. }),
            "{error}"
        );
        assert_eq!(load().unwrap(), version);
    };
    refuses_another();
    let options = PlayerOptions::new()
        .paused(true)
        .untrusted(UntrustedOptions::new());
    // No source: nothing is played, and no sound device is opened.
    let player = try_use_video_player_with("", &options).unwrap();
    assert_eq!(player.state.get(), PlaybackState::Paused);
    refuses_another();
    player.set_volume(0.5);
    player.cleanup();
    drop(player);
    refuses_another();
    try_use_video_player_with("", &options).unwrap().cleanup();
}
