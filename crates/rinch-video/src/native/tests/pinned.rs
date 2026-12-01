//! What an untrusted player must be set to, written out a second time.
//!
//! A test that walks `OPTIONS` cannot tell that a row is gone from it. This
//! list is compared with it and with what mpv reads back. A change of either
//! is a change of what protects the person: it is made in both, by hand.

use super::*;
use crate::native::untrusted::{AUDIO_DECODERS, Need, OPTIONS, VIDEO_DECODERS, ffmpeg_options};
use Need::{IfPresent, Lua, Required, Scripting};

/// Every option with a fixed value.
#[rustfmt::skip]
const PINNED: &[(Need, &str, &str)] = &[
    (Required, "config", "no"),
    (Required, "use-filedir-conf", "no"),
    (Scripting, "load-scripts", "no"),
    (Scripting, "scripts", ""),
    (Lua, "ytdl", "no"),
    (Lua, "osc", "no"),
    (Lua, "load-stats-overlay", "no"),
    (Lua, "load-auto-profiles", "no"),
    (IfPresent, "load-osd-console", "no"),
    (IfPresent, "load-console", "no"),
    (IfPresent, "load-select", "no"),
    (IfPresent, "load-positioning", "no"),
    (IfPresent, "load-commands", "no"),
    (IfPresent, "load-context-menu", "no"),
    (Required, "terminal", "no"),
    (Required, "input-terminal", "no"),
    (Required, "input-conf", ""),
    (Required, "input-default-bindings", "no"),
    (Required, "input-builtin-bindings", "no"),
    (Required, "input-vo-keyboard", "no"),
    (Required, "input-media-keys", "no"),
    (Required, "input-ipc-server", ""),
    (IfPresent, "input-ipc-client", ""),
    (IfPresent, "input-gamepad", "no"),
    (IfPresent, "media-controls", "no"),
    (IfPresent, "clipboard-backends", ""),
    (Required, "autoload-files", "no"),
    (Required, "sub-auto", "no"),
    (Required, "audio-file-auto", "no"),
    (Required, "cover-art-auto", "no"),
    (Required, "sub-files", ""),
    (Required, "audio-files", ""),
    (Required, "external-files", ""),
    (Required, "cover-art-files", ""),
    (Required, "chapters-file", ""),
    (IfPresent, "autocreate-playlist", "no"),
    (IfPresent, "directory-mode", "ignore"),
    (Required, "access-references", "no"),
    (Required, "load-unsafe-playlists", "no"),
    (Required, "ordered-chapters", "no"),
    (Required, "ordered-chapters-files", ""),
    (Required, "merge-files", "no"),
    (Required, "prefetch-playlist", "no"),
    (Required, "demuxer", "lavf"),
    (Required, "audio-demuxer", "lavf"),
    (Required, "sub-demuxer", "lavf"),
    (Required, "demuxer-lavf-propagate-opts", "yes"),
    (Required, "cookies", "no"),
    (Required, "hwdec", "no"),
    (Required, "audio-spdif", ""),
    (Required, "vd-lavc-threads", "8"),
    (Required, "cache", "no"),
    (Required, "cache-on-disk", "no"),
    (Required, "demuxer-max-bytes", "33554432"),
    (Required, "demuxer-max-back-bytes", "0"),
    (Required, "demuxer-donate-buffer", "no"),
    (Required, "resume-playback", "no"),
    (Required, "save-position-on-quit", "no"),
    (Required, "write-filename-in-watch-later-config", "no"),
    (IfPresent, "save-watch-history", "no"),
    (IfPresent, "gpu-shader-cache", "no"),
    (IfPresent, "icc-cache", "no"),
    (Required, "log-file", ""),
    (Required, "dump-stats", ""),
    (Required, "stream-record", ""),
    (Required, "stream-dump", ""),
    (Required, "sid", "no"),
    (Required, "secondary-sid", "no"),
    (Required, "embeddedfonts", "no"),
    (Required, "sub-create-cc-track", "no"),
    (Required, "audio-display", "no"),
    (Required, "osd-level", "0"),
    (Required, "video-osd", "no"),
    (Required, "lavfi-complex", ""),
    (Required, "vf", ""),
    (Required, "af", ""),
];

/// FFmpeg's names of the containers.
const FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,ogg,avi,flv,mpegts,mpeg,asf,\
                       mp3,aac,flac,wav,w64,aiff,amr";

fn quoted(value: &str) -> String {
    format!("%{}%{value}", value.len())
}

/// The options that limit FFmpeg, for the default limits.
fn pinned_ffmpeg() -> Vec<(&'static str, String)> {
    let none = quoted("none");
    let (video, audio) = (VIDEO_DECODERS.join(","), AUDIO_DECODERS.join(","));
    vec![
        (
            "demuxer-lavf-o",
            format!(
                "protocol_whitelist={none},format_whitelist={},codec_whitelist={none}",
                quoted(FORMATS)
            ),
        ),
        (
            "vd-lavc-o",
            format!(
                "max_pixels={},codec_whitelist={}",
                quoted("37502976"),
                quoted(&video)
            ),
        ),
        ("ad-lavc-o", format!("codec_whitelist={}", quoted(&audio))),
        ("vd", format!("{video},-")),
        ("ad", format!("{audio},-")),
    ]
}

#[test]
fn the_table_is_the_pinned_one() {
    for row in PINNED {
        assert!(OPTIONS.contains(row), "gone from OPTIONS: {row:?}");
    }
    for row in OPTIONS {
        assert!(PINNED.contains(row), "not pinned: {row:?}");
    }
    assert_eq!(OPTIONS.len(), PINNED.len());
    let limited = ffmpeg_options(&UntrustedOptions::new());
    assert_eq!(limited.to_vec(), pinned_ffmpeg());
}

/// What mpv answers, compared with this file and not with the table the
/// player is set from.
#[test]
fn mpv_reads_the_pinned_values_back() {
    let lib = libmpv_or_skip!();
    let player = Player::new(lib, &untrusted());
    let wrong = differences(|name| player.get(&format!("options/{name}")));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

type Difference = (&'static str, String, Option<String>);

/// What is not as pinned in a core that answers `get` for its options.
fn differences(get: impl Fn(&str) -> Option<String>) -> Vec<Difference> {
    // Compiled in or out together: one that is missing alone is wrong.
    let has = |group: Need| {
        PINNED
            .iter()
            .any(|&(need, name, _)| need == group && get(name).is_some())
    };
    let (has_lua, has_scripting) = (has(Lua), has(Lua) || has(Scripting));
    let ffmpeg = pinned_ffmpeg();
    let ffmpeg = ffmpeg.iter().map(|(n, v)| (Required, *n, v.as_str()));
    let mut wrong = Vec::new();
    for (need, name, wanted) in PINNED.iter().copied().chain(ffmpeg) {
        let may_lack = match need {
            Required => false,
            Lua => !has_lua,
            Scripting => !has_scripting,
            IfPresent => true,
        };
        match get(name) {
            Some(value) if options::unquoted(&value) == options::unquoted(wanted) => {}
            None if may_lack => {}
            value => wrong.push((name, wanted.to_owned(), value)),
        }
    }
    wrong
}

/// An mpv built without scripting has none of two groups and all of the rest,
/// and any other lack is seen.
#[test]
fn only_the_whole_scripting_groups_may_be_missing() {
    let ffmpeg = pinned_ffmpeg();
    let value = |name: &str| {
        let fixed = PINNED.iter().find(|row| row.1 == name);
        let limit = || ffmpeg.iter().find(|row| row.0 == name);
        fixed
            .map(|row| row.2.to_owned())
            .or_else(|| limit().map(|row| row.1.clone()))
    };
    let without = |missing: &[&str]| {
        let wrong = differences(|name| value(name).filter(|_| !missing.contains(&name)));
        wrong.into_iter().map(|w| w.0).collect::<Vec<_>>()
    };
    let lua = ["ytdl", "osc", "load-stats-overlay", "load-auto-profiles"];
    let scripting = ["load-scripts", "scripts"];
    let both = [&lua[..], &scripting].concat();
    assert!(without(&[]).is_empty());
    assert!(without(&lua).is_empty());
    assert!(without(&both).is_empty());
    assert_eq!(without(&scripting), scripting);
    for name in &both {
        assert_eq!(without(&[name]), [*name]);
        let mut rest = both.clone();
        rest.retain(|n| n != name);
        assert!(!without(&rest).is_empty(), "only {name} is there");
    }
    for &(need, name, _) in PINNED {
        assert_eq!(without(&[name]).is_empty(), need == IfPresent, "{name}");
    }
    for (name, _) in &ffmpeg {
        assert_eq!(without(&[name]), [*name]);
    }
}
