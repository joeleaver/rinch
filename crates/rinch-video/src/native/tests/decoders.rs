//! Which decoders an untrusted player may try.
//!
//! **Nothing here may open a device.** FFmpeg's wrapper decoders (`*_qsv`,
//! `*_cuvid`, `*_v4l2m2m`) do, the last kind by opening every `/dev/video*`.
//! So a core is given a file that leads to them only once it is seen to have a
//! list that keeps them out, and the control has FFmpeg refuse them before
//! they are initialized.

use std::ffi::{CStr, CString};

use super::*;
use crate::native::untrusted::{AUDIO_DECODERS, VIDEO_DECODERS};

/// What ends the names of decoders that hand the file to hardware, to a
/// driver, or to a service of the operating system.
const WRAPPERS: &[&str] = &[
    "_qsv",
    "_cuvid",
    "_v4l2m2m",
    "_mediacodec",
    "_mmal",
    "_rkmpp",
    "_crystalhd",
    "_amf",
    "_vda",
    "_nvmpi",
    "_at",
    "_mf",
    "_oh",
    "_d3d11va",
    "_vaapi",
    "_videotoolbox",
];

fn is_wrapper(decoder: &str) -> bool {
    WRAPPERS.iter().any(|end| decoder.ends_with(end))
}

#[test]
fn the_lists_hold_no_wrapper() {
    assert!(is_wrapper("vc1_qsv") && is_wrapper("aac_at"), "control");
    for name in VIDEO_DECODERS.iter().chain(AUDIO_DECODERS) {
        assert!(!is_wrapper(name), "{name}");
        // FFmpeg's "av1" decodes with hardware only.
        assert_ne!(name, &"av1");
        // Nothing that separates or excludes names.
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b);
        assert!(name.len() > 1 && name.bytes().all(plain), "{name}");
        assert!(!name.starts_with('-'), "{name}");
    }
}

/// Of the codecs the containers are played for, each has a decoder in the
/// lists, if this FFmpeg has one at all that is not a wrapper.
#[test]
fn each_usual_codec_has_a_decoder() {
    let lib = libmpv_or_skip!();
    let decoders = Player::new(lib, &untrusted()).decoders();
    let mut found = 0;
    for codec in "h264 hevc vp8 vp9 av1 theora mpeg1video mpeg2video mpeg4 msmpeg4v1 msmpeg4v2 \
                  msmpeg4v3 h263 flv1 vp6 vp6f wmv1 wmv2 wmv3 vc1 mjpeg png prores dnxhd dvvideo \
                  cinepak svq1 svq3 rawvideo ffv1 huffyuv aac aac_latm mp3 mp2 mp1 ac3 eac3 dts \
                  truehd opus vorbis flac alac wmav1 wmav2 wmapro wmalossless wavpack speex \
                  amr_nb amr_wb adpcm_ms adpcm_ima_wav adpcm_swf nellymoser pcm_s16le pcm_s16be \
                  pcm_s24le pcm_s32le pcm_f32le pcm_u8 pcm_mulaw pcm_alaw pcm_bluray pcm_dvd"
        .split_whitespace()
    {
        let of_codec: Vec<_> = decoders
            .iter()
            .filter(|d| d.0 == codec)
            .map(|d| d.1.as_str())
            .filter(|d| !is_wrapper(d) && *d != "av1")
            .collect();
        found += usize::from(!of_codec.is_empty());
        let allowed = |d: &&str| VIDEO_DECODERS.contains(d) || AUDIO_DECODERS.contains(d);
        assert!(
            of_codec.is_empty() || of_codec.iter().any(allowed),
            "{codec}: {of_codec:?}"
        );
    }
    assert!(found > 40, "{found}");
}

/// A VC-1 video without the codec's setup data: the software decoder cannot
/// open it, so mpv goes on to whatever other decoder there is.
fn vc1() -> Vec<u8> {
    media::avi_of_codec(*b"WVC1", 64, 48, &vec![vec![0; 100]; 10])
}

/// AAC whose setup data names audio object type 0, which FFmpeg's `aac`
/// cannot open, so mpv goes on to the next AAC decoder there is. Every FFmpeg
/// has a second one of its own, `aac_fixed`: unlike [`vc1`], this shows on
/// any host that a decoder after a failed one is tried, and is seen.
fn bad_aac() -> Vec<u8> {
    media::wav_of_codec(0x00FF, &[0, 0], &[0; 800])
}

/// The decoders mpv tried for the file `name` of `data`, and those it
/// selected, from its log.
fn decoders_tried(
    lib: &'static Libmpv,
    (name, data): (&str, &[u8]),
    set: &[(&CStr, &CStr)],
) -> (Vec<String>, usize) {
    let dir = folder(&[(name, data)]);
    let log = dir.path().join("log");
    let log_option = CString::new(log.to_str().unwrap()).unwrap();
    let player = Player::with(lib, &untrusted(), |core| {
        assert!(core.set_option(c"log-file", &log_option) >= 0);
        for (name, value) in set {
            assert!(core.set_option(name, value) >= 0, "{name:?}");
        }
    });
    // Not given to a core that could reach a device.
    for (list, whitelist) in [("vd", "vd-lavc-o"), ("ad", "ad-lavc-o")] {
        let list = player.get(&format!("options/{list}")).unwrap();
        let whitelist = player.get(&format!("options/{whitelist}")).unwrap();
        assert!(
            list.ends_with(",-") || whitelist.contains("codec_whitelist="),
            "nothing keeps wrappers out: {list:?} {whitelist:?}"
        );
        for wrapper in WRAPPERS {
            assert!(!list.contains(wrapper) && !whitelist.contains(wrapper));
        }
    }
    player.play(&dir.path().join(name));
    player.run();
    // mpv writes the log from a thread of its own, and what it has not written
    // when the core goes is lost. This line comes after those looked for.
    let written = || std::fs::read_to_string(&log).is_ok_and(|l| l.contains("finished playback"));
    assert!(
        player.until(|_| written()),
        "mpv never logged the file's end"
    );
    drop(player);
    let log = std::fs::read_to_string(&log).unwrap();
    let tried = log
        .lines()
        .filter_map(|line| line.split_once("Opening decoder "))
        .map(|(_, name)| name.trim().to_owned())
        .collect();
    // "Selected codec" before 0.41.
    let selected =
        log.matches("Selected codec:").count() + log.matches("Selected decoder:").count();
    (tried, selected)
}

/// The decoders of `codec` this FFmpeg has, sorted.
fn decoders_of(lib: &'static Libmpv, codec: &str) -> Vec<String> {
    let all = Player::new(lib, &untrusted()).decoders();
    let mut of_codec: Vec<_> = all
        .into_iter()
        .filter(|d| d.0 == codec)
        .map(|d| d.1)
        .collect();
    of_codec.sort();
    of_codec
}

#[test]
fn no_other_decoder_is_tried_when_the_software_one_fails() {
    let lib = libmpv_or_skip!();
    let vc1 = ("a.avi", &vc1()[..]);
    let only_vc1 = (vec!["vc1".to_owned()], 0);
    assert_eq!(decoders_tried(lib, vc1, &[]), only_vc1);
    // mpv's list, without FFmpeg's.
    assert_eq!(decoders_tried(lib, vc1, &[(c"vd-lavc-o", c"")]), only_vc1);
    // FFmpeg's, without mpv's: the control, which tries every VC-1 decoder
    // there is, and the half that stops each before it is initialized. An
    // FFmpeg with one VC-1 decoder shows nothing here; the AAC control below
    // shows the same on every FFmpeg.
    let (mut tried, selected) = decoders_tried(lib, vc1, &[(c"vd", c"")]);
    tried.sort();
    assert_eq!(tried, decoders_of(lib, "vc1"));
    assert_eq!(selected, 0);

    // The same of sound, with a codec of which every FFmpeg has two software
    // decoders, and only the first is in the list (#3123).
    let aac = ("a.wav", &bad_aac()[..]);
    let only_aac = (vec!["aac".to_owned()], 0);
    assert_eq!(decoders_tried(lib, aac, &[]), only_aac);
    assert_eq!(decoders_tried(lib, aac, &[(c"ad-lavc-o", c"")]), only_aac);
    let of_codec = decoders_of(lib, "aac");
    assert!(of_codec.contains(&"aac_fixed".to_owned()), "{of_codec:?}");
    let (mut tried, selected) = decoders_tried(lib, aac, &[(c"ad", c"")]);
    assert_eq!(tried.first().map(String::as_str), Some("aac"), "{tried:?}");
    tried.sort();
    assert_eq!(tried, of_codec, "the control");
    assert_eq!(selected, 0);
}

/// `vd-lavc-o` and `ad-lavc-o` reach the decoders: mpv does not fail on a
/// whitelist FFmpeg does not take, so this shows that it takes ours. With
/// software decoders only.
#[test]
fn ffmpegs_whitelists_hold_without_mpvs_lists() {
    let lib = libmpv_or_skip!();
    let files = [
        ("a.avi", media::small_avi()),
        ("a.wav", media::silent_wav()),
    ];
    for (name, data) in &files {
        let dir = folder(&[(name, data)]);
        for (whitelist, opens) in [
            (None, true),
            (Some(c"codec_whitelist=mp2"), false),
            (Some(c"codec_whitelist=[png,pcm_s16le,pcm_u8]"), true),
        ] {
            let player = Player::with(lib, &untrusted(), |core| {
                assert!(core.set_option(c"vd", c"png,-") >= 0);
                assert!(core.set_option(c"ad", c"") >= 0);
                if let Some(whitelist) = whitelist {
                    let bytes = whitelist.to_str().unwrap().replace(['[', ']'], "");
                    let value = bytes.split_once('=').unwrap().1;
                    let quoted = format!("codec_whitelist=%{}%{value}", value.len());
                    let quoted = CString::new(quoted).unwrap();
                    assert!(core.set_option(c"vd-lavc-o", &quoted) >= 0);
                    assert!(core.set_option(c"ad-lavc-o", &quoted) >= 0);
                }
            });
            player.play(&dir.path().join(name));
            let opened = match player.run() {
                PlaybackState::Ended => true,
                PlaybackState::Error(_) => false,
                state => panic!("{state:?}"),
            };
            assert_eq!(opened, opens, "{name} {whitelist:?}");
        }
    }
}
