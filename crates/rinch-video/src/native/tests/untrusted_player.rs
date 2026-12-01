//! Both kinds of player, playing ordinary files and being given bad ones.

use super::*;
use crate::error::VideoError;

const RED: [u8; 4] = [255, 0, 0, 255];

fn plays(lib: &'static Libmpv, options: &PlayerOptions, name: &str, data: &[u8]) {
    let dir = folder(&[(name, data)]);
    let player = Player::new(lib, options);
    player.play(&dir.path().join(name));
    assert_eq!(player.run(), PlaybackState::Ended, "{name}");
    assert_eq!(player.sizes(), [(64, 48)], "{name}");
    assert!(
        player
            .frames()
            .iter()
            .any(|f| f.middle[0] > 240 && f.middle[1] < 16 && f.middle[3] == RED[3]),
        "{name}: {:?}",
        player.frames().last()
    );
}

#[test]
fn both_kinds_of_player_play_a_file() {
    let lib = libmpv_or_skip!();
    for options in [PlayerOptions::new(), untrusted()] {
        plays(lib, &options, "a.avi", &media::small_avi());
        plays(lib, &options, "a.mkv", &media::mkv(1, 10, None));
        // The extension does not matter.
        plays(lib, &options, "a.m3u8", &media::small_avi());
    }
}

#[test]
fn a_paused_player_waits() {
    let lib = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &media::small_avi())]);
    let player = Player::new(lib, &untrusted().paused(true));
    player.play(&dir.path().join("a.avi"));
    assert!(player.until(|p| p.get("video-params/w").is_some()));
    assert_eq!(player.get("pause").as_deref(), Some("yes"));
    player.mpv.play();
    assert_eq!(player.run(), PlaybackState::Ended);
}

/// Replacing the source while one plays used to end the new one: mpv reports
/// the first file's end, which was taken for the second's.
#[test]
fn a_source_can_be_replaced_while_it_plays() {
    let lib = libmpv_or_skip!();
    let long = media::avi(64, 48, &media::pictures(500, 64, 48));
    let next = media::avi(32, 16, &media::pictures(10, 32, 16));
    let dir = folder(&[("long.avi", &long), ("next.avi", &next)]);
    for options in [PlayerOptions::new(), untrusted()] {
        let player = Player::new(lib, &options);
        player.play(&dir.path().join("long.avi"));
        assert!(player.until(|p| p.frames().len() > 3));
        player.play(&dir.path().join("next.avi"));
        assert!(
            player.until(|p| p.sizes().last() == Some(&(32, 16))),
            "{:?} {:?}",
            player.sizes(),
            player.states
        );
        assert_eq!(player.run(), PlaybackState::Ended);
    }
}

#[test]
fn a_refused_source_is_an_error_until_the_next_one() {
    let lib = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &media::small_avi())]);
    let good = dir.path().join("a.avi");
    let player = Player::new(lib, &untrusted());
    for bad in [
        "http://127.0.0.1:1/a.avi".to_owned(),
        format!("file://{}", good.display()),
        format!("edl://{}", good.display()),
        "rinchuntrusted://1".to_owned(),
        dir.path().display().to_string(),
        dir.path().join("missing.avi").display().to_string(),
    ] {
        player.mpv.set_source(&bad);
        assert!(matches!(player.state(), PlaybackState::Error(_)), "{bad}");
        // As `VideoPlayer::play` does.
        player.mpv.play();
        player.mpv.signals.state.set(PlaybackState::Playing);
        player.mpv.signals.playing.set(true);
        player.poll();
        assert!(matches!(player.state(), PlaybackState::Error(_)), "{bad}");
        assert!(!player.mpv.signals.playing.get());
        // `stop` is carried out a moment later.
        assert!(player.until(|p| p.get("path").is_none()), "{bad}");
        assert_eq!(player.frames(), []);

        player.play(&good);
        // The end of the last file paused it.
        player.mpv.play();
        assert_eq!(player.run(), PlaybackState::Ended, "after {bad}");
        assert!(!player.frames().is_empty());
        player.frames.lock().unwrap().clear();
    }
}

/// The file's URL cannot be used again, by this player or another.
#[test]
fn mpv_is_not_given_the_path() {
    let lib = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &media::small_avi())]);
    let player = Player::new(lib, &untrusted().paused(true));
    player.play(&dir.path().join("a.avi"));
    assert!(player.until(|p| p.get("video-params/w").is_some()));
    let path = player.get("path").unwrap();
    assert_eq!(path, "rinchuntrusted://1");
    player
        .mpv
        .core
        .lock()
        .unwrap()
        .command(&["loadfile", &path])
        .unwrap();
    // It was not opened: a player that opened it would be paused at its start.
    assert!(player.until(|p| p.get("path").is_none()));
}

#[test]
fn creating_an_untrusted_player_checks_its_source() {
    let dir = folder(&[]);
    for source in [
        "http://127.0.0.1:1/a.avi".to_owned(),
        dir.path().display().to_string(),
    ] {
        let error = crate::try_use_video_player_with(&source, &untrusted()).unwrap_err();
        assert!(matches!(error, VideoError::Source(_)), "{error:?}");
        let player = crate::use_video_player_with(&source, &untrusted());
        assert!(matches!(player.state.get(), PlaybackState::Error(_)));
    }
}

/// The public way in, with `ao` as it is: the file has no sound.
#[test]
fn the_hook_creates_both_kinds() {
    let _ = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &media::small_avi())]);
    let path = dir.path().join("a.avi");
    for options in [PlayerOptions::new(), untrusted()] {
        let options = options.paused(true);
        let player = crate::try_use_video_player_with(path.to_str().unwrap(), &options).unwrap();
        assert_eq!(player.state.get(), PlaybackState::Paused);
        player.cleanup();
    }
}

/// Dropping a player without cleaning it up stops its thread, which used to
/// keep the core alive for the life of the process.
#[test]
fn dropping_a_player_frees_its_core() {
    let lib = libmpv_or_skip!();
    let player = Player::new(lib, &untrusted());
    let core = Arc::downgrade(&player.mpv.core);
    drop(player);
    let deadline = Instant::now() + Duration::from_secs(30);
    while core.strong_count() > 0 {
        assert!(Instant::now() < deadline, "the core is still held");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Dropped in the middle of a file, while mpv reads it.
#[test]
fn dropping_a_player_while_it_plays_is_clean() {
    let lib = libmpv_or_skip!();
    let long = media::avi(64, 48, &media::pictures(500, 64, 48));
    let dir = folder(&[("long.avi", &long)]);
    for _ in 0..10 {
        let player = Player::new(lib, &untrusted());
        player.play(&dir.path().join("long.avi"));
        assert!(player.until(|p| !p.frames().is_empty()));
        let core = Arc::downgrade(&player.mpv.core);
        drop(player);
        while core.strong_count() > 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
