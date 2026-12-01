//! What single options do. An untrusted player's overlap, so that removing one
//! of them breaks no test that has them all. Here each is the only one set on
//! a player that otherwise takes the bait.
//!
//! The values are written out rather than taken from `OPTIONS`: `pinned` ties
//! the two together.

use std::ffi::{CStr, CString};

use super::hostile::Watch;
use super::*;

type Set<'a> = &'a [(&'a CStr, &'a CStr)];

/// A trusted player with `base`, and then `options`, set.
fn player(lib: &'static Libmpv, base: Set, options: Set) -> Player {
    Player::with(lib, &PlayerOptions::new(), |core| {
        for (name, value) in base.iter().chain(options) {
            assert!(core.set_option(name, value) >= 0, "{name:?}={value:?}");
        }
    })
}

/// Play `file`, beside which is `bait`, with `base` and each of `options`
/// alone: the bait must not be opened. With `base` alone it must.
fn holds_alone(
    (file, data): (&str, &[u8]),
    (bait, bait_data): (&str, &[u8]),
    base: Set,
    options: Set,
) {
    let lib = libmpv_or_skip!();
    let dir = folder(&[(file, data), (bait, bait_data)]);
    let watch = Watch::new(&dir.path().join(bait));
    for option in options {
        let player = player(lib, base, std::slice::from_ref(option));
        player.play(&dir.path().join(file));
        // Until mpv is idle again, or at the file's end.
        let start = Instant::now();
        let over = player.until(|p| {
            start.elapsed() > Duration::from_millis(500)
                && (p.get("path").is_none() || p.get("eof-reached").as_deref() == Some("yes"))
        });
        assert!(over, "{option:?}: {:?}", player.states);
        assert!(!watch.opened(), "{option:?} alone does not hold");
    }
    let control = player(lib, base, &[]);
    control.play(&dir.path().join(file));
    assert!(
        control.until(|_| watch.opened()),
        "the control did not take the bait: {:?}",
        control.states
    );
}

#[test]
fn an_edl() {
    holds_alone(
        ("a.edl", b"# mpv EDL v0\nbait.avi\n"),
        ("bait.avi", &media::small_avi()),
        &[],
        &[(c"demuxer", c"lavf"), (c"access-references", c"no")],
    );
}

#[test]
fn a_playlist() {
    holds_alone(
        ("a.m3u", b"#EXTM3U\n#EXTINF:1,x\nbait.avi\n"),
        ("bait.avi", &media::small_avi()),
        &[],
        &[(c"demuxer", c"lavf")],
    );
}

#[test]
fn a_cue_sheet() {
    holds_alone(
        (
            "a.cue",
            b"FILE \"bait.avi\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n",
        ),
        ("bait.avi", &media::small_avi()),
        &[],
        &[(c"demuxer", c"lavf"), (c"access-references", c"no")],
    );
}

#[test]
fn ordered_chapters() {
    holds_alone(
        ("a.mkv", &media::mkv(1, 10, Some(2))),
        ("bait.mkv", &media::mkv(2, 10, None)),
        &[],
        &[
            (c"demuxer", c"lavf"),
            (c"access-references", c"no"),
            (c"ordered-chapters", c"no"),
        ],
    );
}

#[test]
fn subtitles_beside_the_file() {
    holds_alone(
        ("a.avi", &media::small_avi()),
        ("a.srt", b"1\n00:00:00,000 --> 00:00:09,000\nbait\n"),
        &[],
        &[(c"sub-auto", c"no"), (c"autoload-files", c"no")],
    );
}

#[test]
fn a_cover_beside_the_file() {
    holds_alone(
        ("a.wav", &media::silent_wav()),
        ("cover.png", b"bait"),
        &[],
        &[(c"cover-art-auto", c"no"), (c"autoload-files", c"no")],
    );
}

#[test]
fn sound_beside_the_file() {
    holds_alone(
        ("a.avi", &media::small_avi()),
        ("a.wav", &media::silent_wav()),
        &[(c"audio-file-auto", c"exact")],
        &[(c"audio-file-auto", c"no"), (c"autoload-files", c"no")],
    );
}

#[test]
fn settings_beside_the_file() {
    holds_alone(
        ("a.avi", &media::small_avi()),
        ("a.avi.conf", b"volume-max=321\n"),
        &[
            (c"config", c"yes"),
            (c"config-dir", c"/nonexistent"),
            (c"use-filedir-conf", c"yes"),
        ],
        &[(c"use-filedir-conf", c"no")],
    );
}

/// `config=no` and `load-scripts=no`, each with the other's thing allowed. A
/// script runs when the core starts, a setting is there by then.
#[test]
fn scripts_and_settings_of_the_person() {
    let lib = libmpv_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let ran = dir.path().join("ran");
    std::fs::create_dir(dir.path().join("scripts")).unwrap();
    let script = format!("io.open([[{}]], 'w'):close()", ran.display());
    std::fs::write(dir.path().join("scripts/x.lua"), script).unwrap();
    std::fs::write(dir.path().join("mpv.conf"), "volume-max=321\n").unwrap();
    let config_dir = CString::new(dir.path().to_str().unwrap()).unwrap();
    let base = [(c"config", c"yes"), (c"config-dir", &*config_dir)];
    let base: Set = &base.map(|(name, value): (&CStr, &CStr)| (name, value));
    let volume_max = |p: &Player| p.get("volume-max").unwrap().parse::<f64>().unwrap();

    // An mpv without Lua runs no script, so only the settings are tried.
    let lua = has_lua(lib);
    if lua {
        let no_scripts = player(lib, base, &[(c"load-scripts", c"no")]);
        std::thread::sleep(Duration::from_millis(500));
        assert!(!ran.exists(), "a script ran");
        assert_eq!(volume_max(&no_scripts), 321.0);
    }

    let no_config = player(lib, base, &[(c"config", c"no")]);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!ran.exists(), "a script ran");
    assert_ne!(volume_max(&no_config), 321.0);

    let control = player(lib, base, &[]);
    assert!(
        !lua || control.until(|_| ran.exists()),
        "the control's script ran"
    );
    assert_eq!(volume_max(&control), 321.0);
}

/// A file played before is not gone on with from where it was left.
#[test]
fn a_resume_position() {
    let lib = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &media::avi(64, 48, &media::pictures(500, 64, 48)))]);
    let later = dir.path().join("later");
    // mpv before 0.36 does not make it.
    std::fs::create_dir(&later).unwrap();
    let later = CString::new(later.to_str().unwrap()).unwrap();
    // Renamed after 0.35, which has client API 2.0.
    let folder_option = if (lib.version.major, lib.version.minor) <= (2, 0) {
        c"watch-later-directory"
    } else {
        c"watch-later-dir"
    };
    let base: [(&CStr, &CStr); 2] = [(folder_option, &later), (c"pause", c"yes")];
    let position = |options: Set| {
        let player = player(lib, &base, options);
        player.play(&dir.path().join("a.avi"));
        assert!(player.until(|p| p.get("video-params/w").is_some()));
        let at = player.get("time-pos").unwrap().parse::<f64>().unwrap();
        (player, at)
    };
    let (first, _) = position(&[]);
    {
        let core = first.mpv.core.lock().unwrap();
        core.command(&["seek", "10", "absolute+exact"]).unwrap();
    }
    let sought = |p: &Player| {
        p.get("time-pos")
            .is_some_and(|t| t.parse::<f64>().unwrap() > 9.0)
    };
    assert!(first.until(sought));
    {
        let core = first.mpv.core.lock().unwrap();
        core.command(&["write-watch-later-config"]).unwrap();
    }
    assert!(position(&[(c"resume-playback", c"no")]).1 < 1.0);
    // The position first told can be from before mpv has gone there.
    let (control, _) = position(&[]);
    assert!(control.until(sought), "the control goes on");
}
