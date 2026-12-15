//! FFmpeg's decoders that an untrusted player may use, by name.
//!
//! `hwdec=no` is not enough: it turns off hardware acceleration of FFmpeg's
//! own decoders, but FFmpeg also has *wrappers*, decoders of their own that
//! hand the whole file to a driver (`h264_qsv`, `hevc_cuvid`, `vc1_v4l2m2m`,
//! the last by opening every `/dev/video*`). mpv tries every decoder of a
//! codec in turn, and a file chooses which of them fail to open.
//!
//! So these are the only ones: the software decoders of what the containers
//! are usually played for. No wrapper of hardware, a driver or an operating
//! system's service belongs here, and not FFmpeg's `av1`, which decodes with
//! hardware only. A name this FFmpeg does not have is skipped.
//!
//! Image codecs (gif, webp, apng, bmp, tiff, qoi) are left out on purpose: a
//! video of them is rare, and each decoder is more code a stranger's file
//! reaches. Such a track fails safe, refused as one of which no picture could
//! be decoded. The user guide (`docs/src/guide/video.md`) lists what plays:
//! change it with this list.

/// The decoders of pictures. Of two for one codec, the first is tried first.
#[rustfmt::skip]
pub(super) const VIDEO_DECODERS: &[&str] = &[
    // What browsers play.
    "h264", "hevc", "vp8", "vp9", "libdav1d", "libaom-av1", "theora",
    // MPEG and its relatives.
    "mpeg1video", "mpeg2video", "mpegvideo", "mpeg4", "msmpeg4v1", "msmpeg4v2", "msmpeg4",
    "h261", "h263", "h263i", "h263p", "vvc", "cavs", "dirac",
    // Flash, Windows Media, RealVideo.
    "flv", "flashsv", "flashsv2", "vp3", "vp5", "vp6", "vp6a", "vp6f", "vp7",
    "wmv1", "wmv2", "wmv3", "vc1", "mss1", "mss2", "rv10", "rv20", "rv30", "rv40",
    // Cameras and editing.
    "mjpeg", "mjpegb", "jpeg2000", "prores", "dnxhd", "dvvideo", "cfhd", "hap",
    // Older AVI and QuickTime.
    "cinepak", "indeo2", "indeo3", "indeo4", "indeo5", "svq1", "svq3", "rpza", "smc", "qtrle",
    "8bps", "msrle", "msvideo1", "zmbv", "camtasia", "camstudio",
    // Lossless and uncompressed.
    "png", "ffv1", "ffvhuff", "huffyuv", "utvideo", "lagarith", "rawvideo", "v210", "v410",
];

/// The decoders of sound.
#[rustfmt::skip]
pub(super) const AUDIO_DECODERS: &[&str] = &[
    "aac", "aac_latm", "mp3float", "mp3", "mp2float", "mp2", "mp1float", "mp1",
    "opus", "libopus", "vorbis", "libvorbis", "speex", "libspeex",
    "flac", "alac", "wavpack", "tta", "als",
    "ac3", "eac3", "dca", "truehd", "mlp", "s302m", "dvaudio",
    "wmav1", "wmav2", "wmapro", "wmalossless", "wmavoice", "cook",
    "amrnb", "libopencore_amrnb", "amrwb", "libopencore_amrwb",
    "gsm", "libgsm", "gsm_ms", "libgsm_ms", "truespeech",
    "nellymoser", "qdm2", "qdmc", "mace3", "mace6",
    "adpcm_ms", "adpcm_ima_wav", "adpcm_ima_qt", "adpcm_swf", "adpcm_yamaha",
    "g722", "g726", "g726le",
    "pcm_alaw", "pcm_mulaw", "pcm_s8", "pcm_u8",
    "pcm_s16le", "pcm_s16be", "pcm_u16le", "pcm_u16be",
    "pcm_s24le", "pcm_s24be", "pcm_u24le", "pcm_u24be",
    "pcm_s32le", "pcm_s32be", "pcm_u32le", "pcm_u32be",
    "pcm_f32le", "pcm_f32be", "pcm_f64le", "pcm_f64be",
    "pcm_bluray", "pcm_dvd",
];
