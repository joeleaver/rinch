//! What `play()` and `pause()` do once a video has ended: as in a browser, the
//! one starts it over and the other leaves it `Ended`, and a seek back leaves it
//! paused, to be played from there. Through the public API,
//! as the event loop drives it, for both kinds of player in this process; an
//! isolated one is in `isolated/tests`.

use std::cell::Cell;
use std::rc::Rc;

use super::*;
use crate::VideoPlayer;
use crate::native::mpv_player::create_with;

/// Run until `done`, as the event loop does: only registered players are
/// polled.
fn until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        crate::poll_active_players();
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    false
}

fn unpolled() -> bool {
    until(|| !crate::is_video_active())
}

/// An untrusted and a trusted player of `file`, one after the other, each
/// played to its end.
fn at_the_end(file: &[u8], test: impl Fn(&VideoPlayer)) {
    let dir = folder(&[("a.avi", file)]);
    let path = dir.path().join("a.avi");
    for options in [untrusted(), PlayerOptions::new()] {
        let lib = || Ok(libmpv().expect("checked by the caller"));
        let player = create_with(lib, path.to_str().unwrap(), &options, |core| {
            assert!(core.set_option(c"ao", c"null") >= 0);
        })
        .unwrap();
        assert_ends(&player, "first");
        test(&player);
        player.cleanup();
    }
}

/// The end is reached, said, and not polled for any longer.
fn assert_ends(player: &VideoPlayer, what: &str) {
    let ended = until(|| player.state.get() == PlaybackState::Ended);
    assert!(ended, "{what}: {:?}", player.state.get());
    assert!(!player.playing.get(), "{what}");
    assert!(unpolled(), "{what}: polled for nothing");
}

#[test]
fn a_video_played_after_its_end_starts_over() {
    let _ = libmpv_or_skip!();
    at_the_end(&media::small_avi(), |player| {
        for pauses in 0..3 {
            for _ in 0..pauses {
                player.pause();
                assert_eq!(player.state.get(), PlaybackState::Ended);
                assert!(!crate::is_video_active());
            }
            player.play();
            assert_eq!(player.position.get(), 0.0);
            assert!(until(|| (0.01..0.3).contains(&player.position.get())));
            assert_eq!(player.state.get(), PlaybackState::Playing);
            assert_ends(player, "again");
        }
    });
}

/// Sought back, it is paused where it was put, at once, and plays from there. A
/// seek that leaves it at the end, or beyond, plays to the end again.
#[test]
fn a_video_sought_back_after_its_end_plays_from_there() {
    let _ = libmpv_or_skip!();
    let two_seconds = media::colored_avi(64, 48, &[[255, 0, 0]], 50);
    at_the_end(&two_seconds, |player| {
        player.seek(1.0);
        assert_eq!(player.state.get(), PlaybackState::Paused);
        player.play();
        let mut first = f64::INFINITY;
        assert!(until(|| {
            first = first.min(player.position.get());
            player.state.get() == PlaybackState::Ended
        }));
        assert!(first > 0.9, "played from {first}");
        assert_ends(player, "sought back");

        for past in [0.0, 5.0] {
            player.seek(player.duration.get() + past);
            assert!(unpolled(), "polled for good: {:?}", player.state.get());
            player.play();
            assert_ends(player, "sought to the end");
        }
    });
}

/// #3949's review: this left the player `Paused` at the end and polled, so
/// the app redrew itself, for good.
#[test]
fn pausing_playing_and_pausing_after_the_end_rests() {
    let _ = libmpv_or_skip!();
    at_the_end(&media::small_avi(), |player| {
        player.pause();
        player.play();
        player.pause();
        assert!(unpolled(), "polled for good: {:?}", player.state.get());
        assert_eq!(player.state.get(), PlaybackState::Paused);
        assert!(player.position.get() < 0.3, "{}", player.position.get());
        player.play();
        assert_ends(player, "played on");
    });
}

/// How an app loops a video: an effect plays it when it has ended. Each end is
/// seen once.
#[test]
fn an_effect_can_play_it_again_at_its_end() {
    let _ = libmpv_or_skip!();
    at_the_end(&media::small_avi(), |player| {
        let ends = Rc::new(Cell::new(0));
        let (seen, again, state) = (Rc::clone(&ends), player.clone(), player.state);
        let effect = rinch_core::Effect::new(move || {
            if state.get() == PlaybackState::Ended {
                seen.set(seen.get() + 1);
                if seen.get() < 3 {
                    again.play();
                }
            }
        });
        assert!(until(|| ends.get() == 3), "{} ends", ends.get());
        assert!(unpolled(), "polled for nothing");
        assert_eq!(player.state.get(), PlaybackState::Ended);
        assert_eq!(ends.get(), 3);
        drop(effect);
    });
}

/// A player that could not be created (here, for want of its file) stays in
/// `Error` too, and is not polled.
#[test]
fn a_player_that_could_not_be_created_stays_failed() {
    let player = crate::use_video_player_with("/no/such/file.avi", &untrusted());
    let error = player.state.get();
    assert!(matches!(error, PlaybackState::Error(_)), "{error:?}");
    let asks: [fn(&VideoPlayer); 4] = [
        VideoPlayer::play,
        VideoPlayer::pause,
        |p| p.seek(1.0),
        |p| p.set_source("/no/such/file/either.avi"),
    ];
    for (i, ask) in asks.iter().enumerate() {
        ask(&player);
        assert!(unpolled(), "{i}: polled for good: {:?}", player.state.get());
        assert_eq!(player.state.get(), error, "{i}");
        assert!(!player.playing.get(), "{i}");
    }
    player.cleanup();
}

/// A trusted player of a file that fails says so for good too, whatever is
/// asked of it, and is not polled.
#[test]
fn playing_a_failed_source_leaves_it_failed() {
    let lib = libmpv_or_skip!();
    let dir = folder(&[
        ("a.avi", b"not a video at all"),
        ("b.avi", &media::small_avi()),
    ]);
    let path = |name| dir.path().join(name).to_str().unwrap().to_owned();
    let player = create_with(
        || Ok(lib),
        &path("a.avi"),
        &PlayerOptions::new(),
        |core| {
            assert!(core.set_option(c"ao", c"null") >= 0);
        },
    )
    .unwrap();
    let failed = || matches!(player.state.get(), PlaybackState::Error(_));
    assert!(until(failed), "{:?}", player.state.get());
    assert!(unpolled(), "polled for nothing");
    player.play();
    assert!(until(failed), "{:?}", player.state.get());
    assert!(unpolled(), "polled for nothing");
    player.set_source(&path("b.avi"));
    player.play();
    assert_ends(&player, "the next source");
    player.cleanup();
}
