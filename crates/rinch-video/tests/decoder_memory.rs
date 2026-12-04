//! **A program of its own**: it measures the process's peak resident memory
//! (`VmHWM`), which every other test in the process would add to.
//!
//! A small file with a huge picture must not make an untrusted player's
//! decoders allocate it. A process of its own, because it measures the
//! process; and so a single test. Needs a real libmpv (see `src/native/tests`).
#![cfg(target_os = "linux")]

#[allow(dead_code)]
#[path = "../src/native/tests/media.rs"]
mod media;

use std::time::{Duration, Instant};

use rinch_video::{
    PlaybackState, PlayerOptions, UntrustedOptions, load, load_from, poll_active_players,
    use_video_player_with,
};

/// The most memory this process has had resident, in MB.
fn peak() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
    let kb: u64 = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    kb >> 10
}

/// Play `file` (which has no sound) until it is over, or for five seconds.
fn play(file: &std::path::Path, options: &PlayerOptions) -> PlaybackState {
    let player = use_video_player_with(file.to_str().unwrap(), options);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5)
        && !matches!(
            player.state.get(),
            PlaybackState::Ended | PlaybackState::Error(_)
        )
    {
        poll_active_players();
        std::thread::sleep(Duration::from_millis(4));
    }
    let state = player.state.get();
    player.cleanup();
    state
}

#[test]
fn a_huge_picture_is_not_decoded() {
    let loaded = match std::env::var_os("RINCH_TEST_LIBMPV") {
        Some(path) => load_from(path.as_ref()).and_then(|()| load()),
        None => load(),
    };
    if let Err(e) = loaded {
        let required = std::env::var_os("RINCH_REQUIRE_LIBMPV").is_some();
        assert!(!required, "RINCH_REQUIRE_LIBMPV is set, but: {e}");
        eprintln!("SKIPPED: {e}");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (8192, 6000);
    let pictures = vec![media::blank_png(w, h); 3];
    let honest = dir.path().join("honest.avi");
    let lying = dir.path().join("lying.avi");
    std::fs::write(&honest, media::avi_of(w, h, &pictures)).unwrap();
    std::fs::write(&lying, media::avi_of(64, 48, &pictures)).unwrap();
    let small = dir.path().join("small.avi");
    std::fs::write(&small, media::small_avi()).unwrap();

    let untrusted = PlayerOptions::new().untrusted(UntrustedOptions::new());
    assert_eq!(play(&small, &untrusted), PlaybackState::Ended);
    let before = peak();
    for file in [&honest, &lying] {
        let state = play(file, &untrusted);
        // Every picture is refused. To some mpvs that is an error, to others
        // a file that ends.
        let over = matches!(state, PlaybackState::Error(_) | PlaybackState::Ended);
        assert!(over, "{state:?}");
    }
    let refused = peak() - before;
    assert!(refused < 70, "{refused} MB");

    // Control: one decoded picture is 140 MB.
    play(&lying, &PlayerOptions::new());
    let decoded = peak() - before;
    assert!(decoded > 130, "the control took only {decoded} MB");
    eprintln!("refused: {refused} MB, decoded: {decoded} MB");
}
