//! What an untrusted player's core is really set to.

use super::*;
use crate::native::untrusted::{Need, OPTIONS, ffmpeg_options};

/// An option's value as mpv reads it back, without `%n%` quoting (which some
/// versions keep and some do not).
pub(super) fn unquoted(value: &str) -> String {
    let mut out = String::new();
    for (i, part) in value.split('%').enumerate() {
        // Between two `%` is a length.
        if i % 2 == 0 {
            out.push_str(part);
        }
    }
    out
}

/// Assert that every option has its value, answering the ones this mpv lacks.
fn assert_locked_down(player: &Player) -> Vec<&'static str> {
    let ffmpeg = ffmpeg_options(&UntrustedOptions::new());
    let ffmpeg = ffmpeg
        .iter()
        .map(|(name, value)| (Need::Required, *name, value.as_str()));
    let mut missing = Vec::new();
    let mut wrong = Vec::new();
    for (need, name, wanted) in OPTIONS.iter().copied().chain(ffmpeg) {
        match player.get(&format!("options/{name}")) {
            Some(value) if unquoted(&value) == unquoted(wanted) => {}
            None if need != Need::Required => missing.push(name),
            value => wrong.push((name, wanted, value)),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    missing
}

#[test]
fn every_option_is_set_after_the_core_is_initialized() {
    let lib = libmpv_or_skip!();
    let player = Player::new(lib, &untrusted());
    let missing = assert_locked_down(&player);
    eprintln!("client API {}: options missing: {missing:?}", lib.version);
    assert!(missing.len() < OPTIONS.len() / 4, "{missing:?}");
}

/// The readback can tell: a trusted player is not locked down.
#[test]
fn a_trusted_player_does_not_have_the_options() {
    let lib = libmpv_or_skip!();
    let player = Player::new(lib, &PlayerOptions::new());
    let differs = OPTIONS
        .iter()
        .filter(|(_, name, wanted)| {
            player
                .get(&format!("options/{name}"))
                .is_some_and(|value| value != *wanted)
        })
        .count();
    assert!(differs > 10, "{differs}");
    assert_eq!(player.get("options/hwdec").as_deref(), Some("auto"));
    assert_eq!(player.get("options/demuxer").as_deref(), Some(""));
}

/// Everything an app can call leaves the options as they are, playing or
/// not, whatever the source.
#[test]
fn no_method_loosens_an_untrusted_player() {
    let lib = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &media::small_avi())]);
    let player = Player::new(lib, &untrusted());
    player.play(&dir.path().join("a.avi"));
    assert_eq!(player.run(), PlaybackState::Ended);
    for source in ["", "http://127.0.0.1:1/a.avi", "edl://a", "av://lavfi:red"] {
        player.mpv.set_source(source);
        player.poll();
    }
    player.mpv.set_volume(0.5);
    player.mpv.set_muted(true);
    player.mpv.seek(f64::NAN);
    player.mpv.seek(0.1);
    player.mpv.pause();
    player.mpv.play();
    player.play(&dir.path().join("a.avi"));
    player.poll();
    assert_locked_down(&player);
    player.mpv.cleanup();
    assert_locked_down(&player);
}

/// If one option cannot be set, there is no player. (Which options, and which
/// failures, is tested without mpv in `untrusted`.)
#[test]
fn an_option_mpv_refuses_is_an_error() {
    let lib = libmpv_or_skip!();
    let core = Uninitialized::new(lib).unwrap();
    assert!(core.set_option(c"no-such-option", c"") == -5, "not found");
    assert!(core.set_option(c"demuxer-max-bytes", c"much") < 0);
    assert!(core.set_option(c"sub-auto", c"never") < 0);
}

/// Scripts and configuration come from a folder the person's mpv uses.
#[test]
fn no_script_or_configuration_is_read() {
    let lib = libmpv_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let ran = dir.path().join("ran");
    std::fs::create_dir(dir.path().join("scripts")).unwrap();
    let script = format!("io.open([[{}]], 'w'):close()", ran.display());
    std::fs::write(dir.path().join("scripts/x.lua"), script).unwrap();
    std::fs::write(dir.path().join("mpv.conf"), "volume-max=321\n").unwrap();
    let config_dir = std::ffi::CString::new(dir.path().to_str().unwrap()).unwrap();

    let player = Player::with(lib, &untrusted(), |core| {
        assert!(core.set_option(c"config-dir", &config_dir) >= 0);
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(!ran.exists(), "a script ran");
    assert_ne!(player.get("volume-max").as_deref(), Some("321.000000"));

    // Control: the same folder, with configuration allowed. An mpv without Lua
    // runs no script.
    let lua = has_lua(lib);
    let player = Player::with(lib, &PlayerOptions::new(), |core| {
        assert!(core.set_option(c"config-dir", &config_dir) >= 0);
        assert!(core.set_option(c"config", c"yes") >= 0);
        assert!(!lua || core.set_option(c"load-scripts", c"yes") >= 0);
    });
    assert_eq!(player.get("volume-max").as_deref(), Some("321.000000"));
    assert!(
        !lua || player.until(|_| ran.exists()),
        "the control's script ran"
    );
}
