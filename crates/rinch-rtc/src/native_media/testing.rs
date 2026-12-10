//! Hooks for rinch-rtc's own tests (not API).
use std::sync::{Arc, Mutex};

pub use super::fake::FakeDevices;
pub use super::screen_fake::FakeScreen;

/// Replace the device lists and outputs with fakes, empty to begin
/// with, until the next call or [`reset_devices`]. No real device is
/// listed or opened meanwhile.
pub fn fake_devices() -> FakeDevices {
    FakeDevices::install()
}

/// Replace the screen picker with a fresh fake (a synthetic 1280×720
/// screen that the person shares when asked) until the next call. The
/// real portal is never opened meanwhile. [`reset_devices`] installs one
/// too, so no test reaches the real picker.
pub fn fake_screen() -> FakeScreen {
    let fake = FakeScreen::default();
    super::screen::set_screen_host(Some(Arc::new(fake.clone())));
    fake
}

/// Whether a local audio track's level meter runs.
pub fn level_metering(track: &crate::media::LocalTrack) -> bool {
    super::local_source(track.key()).is_some_and(|s| s.level.is_on())
}

/// A microphone's echo return loss enhancement (dB), as its echo
/// canceller measures it (near 0 until it has adapted); `None` with
/// echo cancellation off, or before the first 20 ms is processed.
pub fn echo_return_loss_enhancement(track: &crate::media::LocalTrack) -> Option<f64> {
    super::local_source(track.key())?.processing.get()?.erle()
}

/// How often the device watcher lists devices (default 2000 ms).
pub fn device_poll_ms(ms: u64) {
    super::watch::POLL_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the device watcher's thread is running.
pub fn device_watcher_running() -> bool {
    super::watch::running()
}

/// The device watcher is running and has its first look at the current
/// devices: a change from now on is reported.
pub fn device_watcher_ready() -> bool {
    super::watch::ready()
}

/// The output remote audio is playing on: `None` if none is open,
/// `Some(None)` for the default, `Some(Some(id))` for a chosen device.
pub fn playing_on() -> Option<Option<String>> {
    super::output::playing_on()
}

/// Put the device hooks back for the next test: fake devices with one
/// output (so a test that plays remote audio and captures none still
/// opens no real speaker), the default poll, no watcher, and remote
/// audio not yet opened anywhere.
pub fn reset_devices() {
    super::watch::watch_devices(false);
    device_poll_ms(2000);
    fake_devices().add_audio_output("default");
    super::output::retire_streams();
    super::with_mixer(|m| m.output = super::Output::None);
    fake_screen();
}

/// Collect the mixed remote audio (48 kHz stereo) instead of opening an
/// output device. Call before any remote audio arrives.
pub fn capture_audio_output() -> Arc<Mutex<Vec<f32>>> {
    let buf: Arc<Mutex<Vec<f32>>> = Arc::default();
    super::with_mixer(|m| m.output = super::Output::Capture);
    let b = buf.clone();
    std::thread::spawn(move || {
        let mut chunk = Vec::new();
        // Paced to the clock (a device's pace), not 20 ms of sleep
        // plus the work.
        let start = std::time::Instant::now();
        let mut k = 0u32;
        loop {
            k += 1;
            let due = start + std::time::Duration::from_millis(20) * k;
            if let Some(d) = due.checked_duration_since(std::time::Instant::now()) {
                std::thread::sleep(d);
            }
            super::mix(960, &mut chunk);
            match b.lock() {
                Ok(mut v) => v.extend_from_slice(&chunk),
                Err(_) => return,
            }
            if Arc::strong_count(&b) == 1 {
                return;
            }
        }
    });
    buf
}

pub use crate::native_codec::inject::CodecFailure;

/// Make a video codec step fail on purpose, for every encoder or decoder
/// made from now on, until set back to `CodecFailure::None` (#3280).
pub fn fail_video_codecs(failure: CodecFailure) {
    crate::native_codec::inject::set(failure);
}

/// Drop every incoming video packet while `on` (loss injection).
pub fn drop_incoming_video(on: bool) {
    super::DROP_VIDEO.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Drop every `n`th incoming audio packet (0: none).
pub fn drop_incoming_audio_every(n: u32) {
    super::DROP_AUDIO_EVERY.store(n, std::sync::atomic::Ordering::Relaxed);
}

/// The deepest remote-audio buffer in the mixer, in ms.
pub fn mixer_depth_ms() -> f32 {
    super::with_mixer(|m| m.tracks.values().map(|t| t.buf.len()).max().unwrap_or(0)) as f32 / 96.0
}

/// The video codecs a local track is encoding in: one per codec its
/// senders negotiated ("VP8", "H264").
pub fn sending_codecs(track: &crate::media::LocalTrack) -> Vec<&'static str> {
    super::local_source(track.key())
        .map(|s| {
            s.wanted_codecs()
                .into_iter()
                .map(|c| match c {
                    #[cfg(feature = "media-vp8")]
                    crate::native_codec::VideoCodec::Vp8 => "VP8",
                    crate::native_codec::VideoCodec::H264 => "H264",
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The bitrate a local video track's running encoder was last given.
pub fn applied_bitrate(track: &crate::media::LocalTrack) -> u32 {
    super::local_source(track.key())
        .map(|s| s.applied_bitrate.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(0)
}

/// Ask a local track for a keyframe as a receiver's PLI would.
pub fn request_keyframe(track: &crate::media::LocalTrack) {
    if let Some(s) = super::local_source(track.key()) {
        s.request_keyframe();
    }
}

/// Keyframe requests (PLI, FIR) that reached a local track's encoder
/// from the far side.
pub fn keyframe_requests(track: &crate::media::LocalTrack) -> u32 {
    super::local_source(track.key())
        .map(|s| s.far_requests.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(0)
}

/// The largest frame a local track published since the last call
/// (bytes), and start again.
pub fn take_largest_frame(track: &crate::media::LocalTrack) -> u64 {
    super::local_source(track.key())
        .map(|s| s.largest.swap(0, std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(0)
}

/// Encoded bytes a local track has published (all codecs).
pub fn encoded_bytes(track: &crate::media::LocalTrack) -> u64 {
    super::local_source(track.key())
        .map(|s| s.encoded_bytes.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(0)
}

/// Offer H.264 before VP8 (tests of the H.264 path; a `media-vp8`
/// build prefers VP8, and a build without it offers H.264 alone, so
/// this changes nothing there). Read when a peer's connection is built, on the worker
/// shortly after `Peer::new`: keep it on until the peer's first offer
/// or answer.
pub fn prefer_h264(on: bool) {
    super::PREFER_H264.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Offer and accept H.264 only, no VP8 (`media_echo --h264-only`:
/// H.264 interop with a browser, which offers VP8 first). A build
/// without `media-vp8` is H.264-only already. Read as `prefer_h264` is.
pub fn h264_only(on: bool) {
    super::H264_ONLY.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The bitrate a local video track's encoder targets at `w`×`h`: the
/// lowest `set_max_bitrate` of its senders, or the default.
pub fn encoder_target_bitrate(track: &crate::media::LocalTrack, w: u32, h: u32) -> u32 {
    super::local_source(track.key())
        .map(|s| s.bitrate(w, h))
        .unwrap_or(0)
}

/// (arrival, RTP timestamp) of the last frames a remote video track
/// received (up to 512), oldest first.
pub fn frame_rtp_times(track: &crate::media::RemoteTrack) -> Vec<(std::time::Instant, u32)> {
    super::remote(track.peer, track.key)
        .and_then(|s| {
            s.frame_times
                .lock()
                .ok()
                .map(|t| t.iter().copied().collect())
        })
        .unwrap_or_default()
}

/// Frames a video source took into its track (painted or encoded).
pub fn video_frames_taken(writer: &crate::media::VideoSourceWriter) -> u64 {
    writer.slot.taken.load(std::sync::atomic::Ordering::Relaxed)
}

/// Samples an audio source took off its queue.
pub fn audio_samples_taken(writer: &crate::media::AudioSourceWriter) -> u64 {
    writer
        .queue
        .taken
        .load(std::sync::atomic::Ordering::Relaxed)
}

/// Add a self-view sink to a local video track, as a `MediaView` of it
/// does (tests of what the self-view shows, without a DOM).
pub fn add_self_view(
    track: &crate::media::LocalTrack,
    sink: rinch_core::video_sink::VideoFrameSink,
) {
    if let Some(s) = super::local_source(track.key())
        && let Ok(mut v) = s.views.lock()
    {
        v.push(("testing".to_owned(), sink));
    }
}

/// Register a frame sink for `viewport` the way a shell would (tests of
/// `MediaView` without a window).
pub fn install_video_sink_factory(
    f: impl Fn(&str) -> rinch_core::video_sink::VideoFrameSink + Send + Sync + 'static,
) {
    rinch_core::video_sink::set_video_sink_factory(f);
}
