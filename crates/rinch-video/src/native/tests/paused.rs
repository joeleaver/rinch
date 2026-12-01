//! A paused untrusted player says that its file is refused without being
//! played, and is not polled once there is nothing more to learn. Through the
//! public API, as the event loop drives it.

use super::*;
use crate::VideoPlayer;
use media::{Picture, avi, pictures};

fn small_limits() -> PlayerOptions {
    PlayerOptions::new()
        .untrusted(UntrustedOptions::new().max_side(300).max_pixels(20_000))
        .paused(true)
}

fn create(path: &std::path::Path, options: &PlayerOptions) -> VideoPlayer {
    crate::try_use_video_player_with(path.to_str().unwrap(), options).unwrap()
}

/// Run until `done`, as the event loop does: only registered players are
/// polled.
fn until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        crate::poll_active_players();
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    false
}

fn assert_refused(player: &VideoPlayer, what: &str) {
    let refused = || matches!(player.state.get(), PlaybackState::Error(_));
    assert!(until(refused), "{what}: {:?}", player.state.get());
    assert!(!player.playing.get(), "{what}");
    assert!(!player.has_frame.get(), "{what}");
    assert!(!crate::is_video_active(), "{what}: polled for nothing");
}

/// A paused player that has opened its file and waits.
fn assert_waits(player: &VideoPlayer) {
    let quiet = || !crate::is_video_active();
    assert!(until(quiet), "{:?}", player.state.get());
    assert_eq!(player.state.get(), PlaybackState::Paused);
    assert!(!player.playing.get());
    assert_eq!(player.position.get(), 0.0);
}

/// Files no untrusted player with [`small_limits`] shows.
fn refused_files() -> Vec<(&'static str, Vec<u8>)> {
    let wide = Picture {
        density: Some((1, 20)),
        ..pictures(1, 64, 48)[0]
    };
    vec![
        ("not media", b"not a video at all".repeat(100)),
        ("empty", Vec::new()),
        ("a playlist", b"#EXTM3U\n#EXTINF:1,x\na.avi\n".to_vec()),
        ("declared size", avi(400, 100, &pictures(10, 400, 100))),
        ("picture size", avi(64, 48, &pictures(10, 600, 600))),
        ("padded size", avi(64, 48, &pictures(10, 301, 48))),
        ("pixel aspect", avi(64, 48, &vec![wide; 10])),
    ]
}

#[test]
fn a_paused_player_reports_a_refused_file() {
    let _ = libmpv_or_skip!();
    for (what, data) in refused_files() {
        let dir = folder(&[("a.avi", &data)]);
        let player = create(&dir.path().join("a.avi"), &small_limits());
        assert_refused(&player, what);
        player.cleanup();
    }
}

#[test]
fn a_paused_player_reports_a_refused_new_source() {
    let _ = libmpv_or_skip!();
    let dir = folder(&[("good.avi", &media::small_avi())]);
    let good = dir.path().join("good.avi");
    let player = create("".as_ref(), &small_limits());
    for (what, data) in refused_files() {
        player.set_source(good.to_str().unwrap());
        assert_waits(&player);
        let bad = dir.path().join("bad.avi");
        std::fs::write(&bad, data).unwrap();
        player.set_source(bad.to_str().unwrap());
        assert_refused(&player, what);
    }
    player.set_source("http://127.0.0.1:1/a.avi");
    assert_refused(&player, "a URL");
    player.cleanup();
}

/// The last source's end, still queued, is not the new one's.
#[test]
fn a_new_source_at_the_end_of_the_last_is_still_refused() {
    let _ = libmpv_or_skip!();
    let dir = folder(&[
        ("good.avi", &media::small_avi()),
        ("bad.avi", b"not a video at all"),
    ]);
    let player = create(&dir.path().join("good.avi"), &untrusted());
    // Plays and ends without being polled.
    std::thread::sleep(Duration::from_secs(3));
    player.set_source(dir.path().join("bad.avi").to_str().unwrap());
    assert_refused(&player, "bad.avi");
    player.cleanup();
}

/// Paused before it is known whether the file is refused.
#[test]
fn pausing_does_not_hide_a_refusal() {
    let _ = libmpv_or_skip!();
    let dir = folder(&[("a.avi", b"not a video at all")]);
    let player = create(&dir.path().join("a.avi"), &untrusted());
    player.pause();
    assert_refused(&player, "paused at once");
    player.pause();
    assert_refused(&player, "paused again");
    player.play();
    assert_refused(&player, "played");
    player.toggle();
    player.toggle();
    assert_refused(&player, "toggled");
    player.cleanup();
}

/// The control: a file within the limits is not refused, and plays when asked.
#[test]
fn a_paused_player_waits_for_play_and_is_not_polled() {
    let _ = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &media::small_avi())]);
    let path = dir.path().join("a.avi");
    let player = create(&path, &small_limits());
    assert_eq!(player.state.get(), PlaybackState::Paused);
    assert_waits(&player);
    player.play();
    assert!(until(|| player.state.get() == PlaybackState::Ended));
    // mpv paused itself at the end, so the next source waits too.
    player.set_source(path.to_str().unwrap());
    assert_waits(&player);
    player.play();
    assert!(until(|| player.state.get() == PlaybackState::Ended));
    player.cleanup();
}

/// Whatever is still queued from before `play()`, the player is polled on.
#[test]
fn playing_soon_after_a_paused_start_plays_to_the_end() {
    let _ = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &media::small_avi())]);
    for delay in 0..8 {
        let player = create(&dir.path().join("a.avi"), &small_limits());
        std::thread::sleep(Duration::from_millis(delay * 5));
        crate::poll_active_players();
        player.play();
        let ended = until(|| player.state.get() == PlaybackState::Ended);
        assert!(ended, "{delay}: {:?}", player.state.get());
        player.cleanup();
    }
}
