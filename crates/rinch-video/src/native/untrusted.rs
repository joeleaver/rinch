//! The options of an untrusted player, all set before `mpv_initialize`.
//!
//! They are layers: the file reaches mpv through [`local_stream`], which
//! already leaves mpv without a path, and most of the options below close a
//! way to something else on their own. The two that carry the most:
//!
//! - `demuxer=lavf` makes FFmpeg read every file. mpv's own playlist, EDL,
//!   cue, directory, archive, image-sequence and Matroska (with its
//!   ordered-chapter references) readers are never tried.
//! - `format_whitelist` then leaves FFmpeg only containers that hold media,
//!   not the ones that list other files or URLs (HLS, DASH, concat, SDP, image
//!   sequences), and `protocol_whitelist` leaves it no protocol to open
//!   anything with.
//!
//! The limits on size are applied in three places: to what the container
//! declares, by FFmpeg before it decodes a picture, and before a frame's
//! buffer is allocated (`frame_size`).
//!
//! [`local_stream`]: super::local_stream

use std::ffi::CString;

use super::libmpv::ffi::MPV_ERROR_OPTION_NOT_FOUND;
use super::libmpv::handle::Uninitialized;
use crate::error::VideoError;
use crate::options::UntrustedOptions;

/// When an mpv may do without an option. An option that exists and refuses its
/// value always fails the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Need {
    /// Every supported mpv has it.
    Required,
    /// Compiled in together with Lua: an mpv has all of these or, with no Lua
    /// to run what they switch off, none.
    Lua,
    /// Compiled in with any scripting language, and so with Lua.
    Scripting,
    /// Depends on the platform, or is newer than the oldest supported mpv and
    /// switches off something that came with it.
    IfPresent,
}

use Need::{IfPresent, Lua, Required, Scripting};

/// The options whose values do not depend on [`UntrustedOptions`].
pub(super) const OPTIONS: &[(Need, &str, &str)] = &[
    // No configuration, from the person's folder or the file's.
    (Required, "config", "no"),
    (Required, "use-filedir-conf", "no"),
    // No scripts, theirs or mpv's own.
    (Scripting, "load-scripts", "no"),
    (Scripting, "scripts", ""),
    (Lua, "ytdl", "no"),
    (Lua, "osc", "no"),
    (Lua, "load-stats-overlay", "no"),
    (Lua, "load-auto-profiles", "no"),
    (IfPresent, "load-osd-console", "no"), // renamed in 0.40
    (IfPresent, "load-console", "no"),
    (IfPresent, "load-select", "no"),
    (IfPresent, "load-positioning", "no"),
    (IfPresent, "load-commands", "no"),
    (IfPresent, "load-context-menu", "no"),
    // Nothing from outside controls the player.
    (Required, "terminal", "no"),
    (Required, "input-terminal", "no"),
    (Required, "input-conf", ""),
    (Required, "input-default-bindings", "no"),
    (Required, "input-builtin-bindings", "no"),
    (Required, "input-vo-keyboard", "no"),
    (Required, "input-media-keys", "no"),
    (Required, "input-ipc-server", ""),
    (IfPresent, "input-ipc-client", ""), // not on Windows
    (IfPresent, "input-gamepad", "no"),
    (IfPresent, "media-controls", "no"),
    (IfPresent, "clipboard-backends", ""),
    // No file beside this one.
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
    // No file or URL named inside this one.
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
    // No hardware decoder: they parse the file in drivers, outside the limits.
    (Required, "hwdec", "no"),
    (Required, "vd-lavc-threads", "8"),
    // A bounded amount of the file in memory, and none of it on disk.
    (Required, "cache", "no"),
    (Required, "cache-on-disk", "no"),
    (Required, "demuxer-max-bytes", "33554432"),
    (Required, "demuxer-max-back-bytes", "0"),
    (Required, "demuxer-donate-buffer", "no"),
    // Nothing written down.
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
    // No subtitles (as `<video>` shows none from inside a file), no fonts from
    // the file, no pictures shown for audio.
    (Required, "sid", "no"),
    (Required, "secondary-sid", "no"),
    (Required, "embeddedfonts", "no"),
    (Required, "sub-create-cc-track", "no"),
    (Required, "audio-display", "no"),
    (Required, "osd-level", "0"),
    (Required, "video-osd", "no"),
    // No filters but the ones mpv needs.
    (Required, "lavfi-complex", ""),
    (Required, "vf", ""),
    (Required, "af", ""),
];

/// FFmpeg's names of the containers an untrusted player reads: every one a
/// browser plays, and the other common ones that hold only their own media.
const FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,ogg,avi,flv,mpegts,mpeg,asf,\
                       mp3,aac,flac,wav,w64,aiff,amr";

/// A `key=value` of an mpv key-value list option, quoted so that the value may
/// hold commas (`%length%value`).
fn pair(key: &str, value: &str) -> String {
    format!("{key}=%{}%{value}", value.len())
}

/// The options that limit FFmpeg: `(name, value)`.
pub(super) fn ffmpeg_options(limits: &UntrustedOptions) -> [(&'static str, String); 2] {
    let formats = [
        // Nothing is called "none". FFmpeg reads the file through mpv's own
        // I/O, which is not a protocol.
        pair("protocol_whitelist", "none"),
        pair("format_whitelist", FORMATS),
        // Looking into the file for what its header leaves out, FFmpeg decodes
        // pictures, and those decoders know no `max_pixels`: 2 MB of AVI made
        // them allocate 800 MB. This is for them alone. The ones that play
        // the file are mpv's, set by `vd-lavc-o`.
        pair("codec_whitelist", "none"),
    ];
    let max_pixels = pair("max_pixels", &decoder_pixels(limits).to_string());
    [
        ("demuxer-lavf-o", formats.join(",")),
        ("vd-lavc-o", max_pixels),
    ]
}

/// The decoder's limit. FFmpeg compares it to a picture's size rounded up to
/// whole blocks (64 pixels, or 128), so it is the largest a picture within the
/// limits can become. What lies between is refused when it is rendered.
fn decoder_pixels(limits: &UntrustedOptions) -> u32 {
    const BLOCK: u64 = 128;
    let pixels = u64::from(limits.max_pixels);
    let side = u64::from(limits.max_side).min(pixels);
    // (w + BLOCK) * (h + BLOCK), where w * h <= pixels and w, h <= side.
    let padded = pixels + 2 * side * BLOCK + BLOCK * BLOCK;
    // FFmpeg drops a value past `int`, which would be no limit at all.
    padded.min(i32::MAX as u64) as u32
}

/// Set every option an untrusted player has, or fail.
pub(super) fn lock_down(core: &Uninitialized, limits: &UntrustedOptions) -> Result<(), VideoError> {
    let fixed = OPTIONS
        .iter()
        .map(|&(need, name, value)| (need, name, value.to_owned()));
    let ffmpeg = ffmpeg_options(limits)
        .into_iter()
        .map(|(name, value)| (Required, name, value));
    apply(
        fixed.chain(ffmpeg),
        |name, value| {
            let (Ok(name), Ok(value)) = (CString::new(name), CString::new(value)) else {
                return MPV_ERROR_OPTION_NOT_FOUND;
            };
            core.set_option(&name, &value)
        },
        |code| core.lib().error_string(code),
    )
}

/// Set each option with `set`, deciding by its [`Need`] whether a missing one
/// is a failure.
fn apply(
    options: impl IntoIterator<Item = (Need, &'static str, String)>,
    mut set: impl FnMut(&str, &str) -> i32,
    describe: impl Fn(i32) -> String,
) -> Result<(), VideoError> {
    let failed = |name, code| {
        Err(VideoError::RequiredOption {
            name,
            message: describe(code),
        })
    };
    let mut lua = Group::default();
    let mut scripting = Group::default();
    for (need, name, value) in options {
        let code = set(name, &value);
        let missing = code == MPV_ERROR_OPTION_NOT_FOUND;
        if code < 0 && !missing {
            return failed(name, code);
        }
        match need {
            Required if missing => return failed(name, code),
            Lua => lua.saw(name, missing),
            Scripting => scripting.saw(name, missing),
            Required | IfPresent => {}
        }
    }
    // A group with some options and not others is not an mpv built without
    // the feature: it is one where the missing option has another name, and
    // what it switches off is still on.
    for (group, must_exist) in [
        (&lua, lua.present),
        (&scripting, scripting.present || lua.present),
    ] {
        if let Some(name) = group.missing.filter(|_| must_exist) {
            return failed(name, MPV_ERROR_OPTION_NOT_FOUND);
        }
    }
    Ok(())
}

#[derive(Default)]
struct Group {
    present: bool,
    missing: Option<&'static str>,
}

impl Group {
    fn saw(&mut self, name: &'static str, missing: bool) {
        if missing {
            self.missing = Some(name);
        } else {
            self.present = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What creating a player answers when setting `bad` fails with `code`.
    fn with_failing(bad: &[&str], code: i32) -> Result<(), VideoError> {
        apply(
            OPTIONS
                .iter()
                .map(|&(need, name, value)| (need, name, value.to_owned())),
            |name, _| if bad.contains(&name) { code } else { 0 },
            |code| code.to_string(),
        )
    }

    fn names(need: Need) -> Vec<&'static str> {
        OPTIONS
            .iter()
            .filter(|o| o.0 == need)
            .map(|o| o.1)
            .collect()
    }

    #[test]
    fn everything_set_is_a_player() {
        assert_eq!(with_failing(&[], 0), Ok(()));
    }

    #[test]
    fn an_option_that_refuses_its_value_fails_the_player() {
        for &(_, name, _) in OPTIONS {
            // MPV_ERROR_OPTION_FORMAT, MPV_ERROR_OPTION_ERROR
            for code in [-6, -7] {
                match with_failing(&[name], code) {
                    Err(VideoError::RequiredOption { name: failed, .. }) => {
                        assert_eq!(failed, name)
                    }
                    other => panic!("{name}: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn a_missing_option_fails_the_player_unless_it_may_be_missing() {
        for &(need, name, _) in OPTIONS {
            let result = with_failing(&[name], MPV_ERROR_OPTION_NOT_FOUND);
            assert_eq!(result.is_ok(), need == IfPresent, "{name}: {result:?}");
        }
    }

    #[test]
    fn an_mpv_without_scripting_lacks_whole_groups() {
        let (lua, scripting) = (names(Lua), names(Scripting));
        let missing = MPV_ERROR_OPTION_NOT_FOUND;
        // No Lua, but JavaScript.
        assert_eq!(with_failing(&lua, missing), Ok(()));
        // Neither.
        let both = [lua.clone(), scripting.clone()].concat();
        assert_eq!(with_failing(&both, missing), Ok(()));
        // Lua without what turns scripts off.
        assert!(with_failing(&scripting, missing).is_err());
        assert!(with_failing(&lua[1..], missing).is_err());
    }

    #[test]
    fn no_option_is_listed_twice() {
        let mut all: Vec<_> = OPTIONS.iter().map(|o| o.1).collect();
        all.extend(ffmpeg_options(&UntrustedOptions::new()).map(|o| o.0));
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }

    #[test]
    fn a_picture_within_the_limits_is_within_the_decoders() {
        for (side, pixels) in [(1, 1), (200, 20_000), (8192, 8192 * 4320)] {
            let limits = UntrustedOptions::new().max_side(side).max_pixels(pixels);
            let max = u64::from(decoder_pixels(&limits));
            for w in 1..=side {
                let h = side.min(pixels / w);
                let padded = |n: u32| u64::from(n.next_multiple_of(128));
                assert!(padded(w) * padded(h) <= max, "{w}x{h}");
            }
        }
    }

    /// FFmpeg drops a `max_pixels` it cannot take, which would be no limit.
    #[test]
    fn max_pixels_stays_in_ffmpegs_range() {
        let [_, (_, value)] = ffmpeg_options(&UntrustedOptions::new().max_pixels(u32::MAX));
        assert_eq!(value, "max_pixels=%10%2147483647");
    }
}
