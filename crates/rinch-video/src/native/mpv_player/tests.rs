//! What can be seen only from inside a player: the event thread's end, the
//! core's lock, and the playlist entry. Against a real libmpv, as
//! `native/tests` are; every core here has `ao=null`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Barrier, PoisonError, mpsc};
use std::time::{Duration, Instant};

use super::MpvPlayer;
use crate::options::{PlayerOptions, UntrustedOptions};
use crate::player::{PlaybackState, Polling, VideoPlayerBackend};

fn player(options: &PlayerOptions) -> Option<MpvPlayer> {
    let lib = crate::native::tests::libmpv()?;
    let player = MpvPlayer::new(lib, options, |core| {
        assert!(core.set_option(c"ao", c"null") >= 0);
    });
    Some(player.unwrap())
}

/// Once the event thread has gone (the core shut down, or its lock was
/// poisoned), nothing will end a seek: the player stops waiting for it rather
/// than ask to be polled for good (#3136).
#[test]
fn a_seek_ends_with_the_event_thread() {
    let Some(player) = player(&PlayerOptions::new()) else {
        return;
    };
    player.running.store(false, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match player.update_rx.try_recv() {
            Err(mpsc::TryRecvError::Disconnected) => break,
            _ => assert!(Instant::now() < deadline, "the event thread runs on"),
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    player.start_seek(1.0);
    assert!(player.seeking(), "the control");
    assert_eq!(player.polling(), Polling::Needed, "the control");

    player.poll_updates();
    assert!(!player.seeking());
    assert!(!player.signals.seeking.get());
    assert_ne!(player.polling(), Polling::Needed);
}

/// A player that is loading is polled as one that plays, without asking mpv
/// whether it is paused: that locked the core on every frame of a load
/// (#3136). Here the core is locked elsewhere for a second, which a question
/// would wait out.
#[test]
fn a_loading_player_is_polled_without_asking_mpv() {
    let Some(player) = player(&PlayerOptions::new()) else {
        return;
    };
    let untrusted = player_untrusted();
    for player in [Some(&player), untrusted.as_ref()].into_iter().flatten() {
        assert_eq!(player.signals.state.get(), PlaybackState::Loading);
        let locked = Arc::new(Barrier::new(2));
        let holder = {
            let (core, locked) = (Arc::clone(&player.core), Arc::clone(&locked));
            std::thread::spawn(move || {
                let _core = core.lock().unwrap_or_else(PoisonError::into_inner);
                locked.wait();
                std::thread::sleep(Duration::from_secs(1));
            })
        };
        locked.wait();
        let asked = Instant::now();
        let polling = player.polling();
        let waited = asked.elapsed();
        holder.join().unwrap();
        assert_eq!(polling, Polling::WhilePlaying);
        assert!(waited < Duration::from_millis(500), "waited {waited:?}");
    }
}

/// An untrusted player with no source, so with nothing left to settle.
fn player_untrusted() -> Option<MpvPlayer> {
    player(&PlayerOptions::new().untrusted(UntrustedOptions::new()))
}

/// Without its playlist entry no event could be told to be about the source:
/// it would neither play nor be refused, and be polled for good. So mpv not
/// saying it is an error, which `set_source` turns into a refusal (#3123).
#[test]
fn a_source_without_a_playlist_entry_is_an_error() {
    let Some(player) = player_untrusted() else {
        return;
    };
    let error = player.take_entry(None).unwrap_err().to_string();
    assert!(error.contains("playlist entry"), "{error}");
    let untrusted = player.untrusted.as_ref().unwrap();
    assert_eq!(untrusted.entry.get(), None);
    player.take_entry(Some(3)).unwrap();
    assert_eq!(untrusted.entry.get(), Some(3));
    // Not of a trusted player, which has no entry to keep.
    let trusted = player_trusted();
    assert!(trusted.take_entry(Some(3)).is_err());
}

fn player_trusted() -> MpvPlayer {
    player(&PlayerOptions::new()).expect("checked by the caller")
}
