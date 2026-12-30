//! Native media backend (design record `docs/design/rtc-media.md`, section 3):
//! webrtc-rs negotiates and carries RTP; openh264 (H.264), libvpx (VP8, with
//! the `media-vp8` feature) and Opus encode and decode; rinch-av captures and plays; and received video
//! reaches `MediaView` through rinch-core's named video sink (M6).
//!
//! Threads:
//! - **The thread that opened a track** keeps the local tracks' sources (`LOCALS`), the
//!   capture handles, and the view elements.
//! - **One pump thread per local track** (`rinch-rtc-enc-<key>`): video at
//!   the track's fps (latest frame, RGBA→I420, then one encode per codec the
//!   track's senders negotiated), audio every 20 ms (resampled to 48 kHz,
//!   Opus). It feeds the track's self-views and every sender carrying the
//!   track: one encoder per codec however many peers send it.
//! - **The rinch-rtc worker** (native.rs) owns the peer connections: it
//!   packetizes each sender's encoded frames into RTP, forwards PLIs to the
//!   pumps, and reads each remote track's RTP.
//! - **One decoder thread per remote video track** (`rinch-rtc-dec-<key>`):
//!   H.264 or VP8, whichever the stream carries, I420→RGBA, then the views
//!   and `on_frame`. A decode error or a gap sends a PLI.
//! - **Remote audio** is decoded on the worker (Opus is cheap), buffered per
//!   track (60 ms before it starts; Opus FEC or PLC for a lost packet),
//!   mixed, and played through one rinch-av output stream for the process.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::video_sink::VideoFrameSink;
use rinch_core::worker_loop::Home;

use crate::RtcError;
use crate::media::{
    self, AudioQueue, AudioSourceOptions, AudioSourceWriter, CameraOptions, DeviceInfo, Direction,
    MediaError, MediaKind, MediaTrack, MicrophoneOptions, VideoSlot, VideoSourceOptions,
    VideoSourceWriter,
};
use crate::native_codec::{I420, VideoCodec, VideoEncoder};
use crate::shutdown::is_shut;

mod apm;
mod fake;
mod host;
mod level_tap;
mod mixer;
use level_tap::LevelTap;
mod output;
mod watch;
use mixer::*;
pub(crate) use output::{audio_output, close_output_at_exit, set_audio_output};
pub(crate) use watch::watch_devices;

mod h264;
mod local;
mod pump;
mod remote;
mod screen;
mod screen_fake;
mod transceivers;
mod view;
#[cfg(feature = "media-cisco-openh264")]
pub use h264::load_openh264;
pub(crate) use h264::*;
pub(crate) use local::*;
pub(crate) use pump::*;
pub(crate) use remote::*;
pub(crate) use screen::{open_screen, screen_availability};
pub(crate) use transceivers::*;
pub(crate) use view::*;
#[doc(hidden)]
pub mod testing;
pub(crate) mod worker;

/// One encoded frame for the senders.
#[derive(Clone)]
pub(crate) struct Encoded {
    pub(crate) data: bytes::Bytes,
    pub(crate) duration: Duration,
    /// Video: which codec this frame is in (one encode per codec a sender
    /// negotiated). `None` for audio (always Opus).
    pub(crate) codec: Option<VideoCodec>,
    /// The rate its packets go out at, bits a second (0: at once). A large
    /// frame sent in one burst lost packets on the far side's socket, even
    /// on loopback.
    pub(crate) pace_bps: u32,
}

/// How many encoded frames a sender may have waiting before new ones are
/// dropped (a stalled peer must not grow memory).
const SENDER_QUEUE: usize = 32;

// ============================================================ local tracks

/// A sender carrying a local track: (peer, sender key), its queue, and the
/// video codec it negotiated (0 not yet known, else `codec_id`).
type Subscriber = (
    (u64, u64),
    tokio::sync::mpsc::Sender<Encoded>,
    Arc<std::sync::atomic::AtomicU8>,
);

pub(crate) fn codec_id(c: VideoCodec) -> u8 {
    match c {
        VideoCodec::H264 => 1,
        #[cfg(feature = "media-vp8")]
        VideoCodec::Vp8 => 2,
    }
}

fn codec_of(id: u8) -> Option<VideoCodec> {
    match id {
        1 => Some(VideoCodec::H264),
        #[cfg(feature = "media-vp8")]
        2 => Some(VideoCodec::Vp8),
        _ => None,
    }
}

/// A local track's source, shared with its pump thread and the senders.
pub(crate) struct LocalSource {
    kind: MediaKind,
    id: String,
    enabled: AtomicBool,
    /// Set by [`stop`](Self::stop), before it waits for `pump_turn`.
    stopped: AtomicBool,
    /// Held by the pump across each tick's take, encode and send
    /// ([`tick`](Self::tick)), and taken by `stop` after setting `stopped`:
    /// once `stop` returns, the pump takes, encodes and sends nothing more
    /// (#3288).
    pump_turn: Mutex<()>,
    /// Video: the latest RGBA frame (a writer's, or the camera's).
    video: Option<Arc<VideoSlot>>,
    fps: u32,
    /// Audio: queued interleaved samples at the queue's rate and channels.
    audio: Option<Arc<AudioQueue>>,
    /// Every sender carrying this track: (peer, sender key) and its queue.
    subscribers: Mutex<Vec<Subscriber>>,
    /// The next video frame is a keyframe (a new sender, a decoder's PLI).
    keyframe: AtomicBool,
    /// `set_max_bitrate` per (peer, sender); the encoder runs at the lowest.
    caps: Mutex<HashMap<(u64, u64), u32>>,
    /// Self-views.
    views: Views,
    /// Encoded bytes published, all codecs (test hook: the real bitrate).
    encoded_bytes: std::sync::atomic::AtomicU64,
    /// Keyframe requests (PLI, FIR) from the far side of any sender.
    far_requests: AtomicU32,
    /// The bitrate the pump last gave its encoders (a test's view of a cap
    /// reaching a running encoder).
    applied_bitrate: AtomicU32,
    /// The largest frame published since a test last asked (bytes).
    largest: std::sync::atomic::AtomicU64,
    /// Audio: the level meter, fed by the pump (what the track sends).
    level: Arc<LevelTap>,
    /// A microphone's voice processing switches (#3204); unset for every
    /// other track, which is sent as it is.
    processing: std::sync::OnceLock<Arc<apm::Switch>>,
    /// What the picture shows, for the encoders; unset is a camera's
    /// motion. A screen share sets `Detail` (#3207).
    hint: std::sync::OnceLock<crate::native_codec::ContentHint>,
}

impl LocalSource {
    fn new(
        kind: MediaKind,
        key: u64,
        video: Option<Arc<VideoSlot>>,
        fps: u32,
        audio: Option<Arc<AudioQueue>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            kind,
            id: media::local_id(key),
            enabled: AtomicBool::new(true),
            stopped: AtomicBool::new(false),
            pump_turn: Mutex::new(()),
            video,
            fps: fps.clamp(1, 60),
            audio,
            subscribers: Mutex::new(Vec::new()),
            keyframe: AtomicBool::new(true),
            caps: Mutex::new(HashMap::new()),
            views: Views::default(),
            encoded_bytes: std::sync::atomic::AtomicU64::new(0),
            far_requests: AtomicU32::new(0),
            largest: std::sync::atomic::AtomicU64::new(0),
            applied_bitrate: AtomicU32::new(0),
            level: Arc::default(),
            processing: std::sync::OnceLock::new(),
            hint: std::sync::OnceLock::new(),
        })
    }

    /// The pump's turn for one tick: held while it takes a frame (or
    /// samples) from the source, encodes them and hands them to the senders
    /// and views. `None` once the source is stopped: the pump ends.
    fn tick(&self) -> Option<std::sync::MutexGuard<'_, ()>> {
        // A pump that panicked mid-tick poisons the lock; `stop` must
        // still get through.
        let turn = self
            .pump_turn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Read under the lock. `stop` sets the flag before it waits for
        // the lock, so a pump that wins the lock back (a std mutex is not
        // fair, and an overloaded pump does not sleep between ticks) still
        // sees the stop and ends: `stop` waits for one tick at most.
        (!self.stopped.load(Ordering::Acquire)).then_some(turn)
    }

    /// Have the pump end by itself, at its next tick.
    fn end(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    /// End the source. Waits for a tick the pump is in the middle of (one
    /// encode, or making an encoder), then closes the senders' queues and
    /// drops the self-views: after this returns, no frame or sample is
    /// taken from the source, encoded, sent or shown (#3288).
    fn stop(&self) {
        self.end();
        let _turn = self
            .pump_turn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // The senders' queues close: they send nothing more.
        if let Ok(mut subs) = self.subscribers.lock() {
            subs.clear();
        }
        self.views.clear();
    }

    pub(crate) fn kind(&self) -> MediaKind {
        self.kind
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    /// A sender starts carrying this track; it gets a keyframe first.
    pub(crate) fn subscribe(
        &self,
        who: (u64, u64),
        codec: Arc<std::sync::atomic::AtomicU8>,
    ) -> tokio::sync::mpsc::Receiver<Encoded> {
        let (tx, rx) = tokio::sync::mpsc::channel(SENDER_QUEUE);
        if let Ok(mut s) = self.subscribers.lock() {
            s.retain(|(w, _, _)| *w != who);
            s.push((who, tx, codec));
        }
        self.keyframe.store(true, Ordering::Release);
        rx
    }

    pub(crate) fn unsubscribe(&self, who: (u64, u64)) {
        if let Ok(mut s) = self.subscribers.lock() {
            s.retain(|(w, _, _)| *w != who);
        }
        if let Ok(mut c) = self.caps.lock() {
            c.remove(&who);
        }
    }

    pub(crate) fn request_keyframe(&self) {
        self.keyframe.store(true, Ordering::Release);
    }

    /// A receiver asked for a keyframe (its PLI or FIR, through
    /// `KeyframeRequests`).
    pub(crate) fn far_keyframe_request(&self) {
        self.far_requests.fetch_add(1, Ordering::Relaxed);
        self.request_keyframe();
    }

    fn has_subscribers(&self) -> bool {
        self.subscribers
            .lock()
            .map(|s| !s.is_empty())
            .unwrap_or(false)
    }

    /// The video codecs some sender has negotiated.
    fn wanted_codecs(&self) -> Vec<VideoCodec> {
        let mut out = Vec::new();
        if let Ok(s) = self.subscribers.lock() {
            for (_, _, c) in s.iter() {
                if let Some(c) = codec_of(c.load(Ordering::Acquire))
                    && !out.contains(&c)
                {
                    out.push(c);
                }
            }
        }
        out
    }

    /// To every sender of `frame`'s codec (audio: every sender).
    fn publish(&self, frame: Encoded) {
        self.encoded_bytes
            .fetch_add(frame.data.len() as u64, Ordering::Relaxed);
        self.largest
            .fetch_max(frame.data.len() as u64, Ordering::Relaxed);
        if let Ok(mut s) = self.subscribers.lock() {
            // A closed queue is a sender that went away.
            s.retain(|(_, tx, c)| {
                let theirs = codec_of(c.load(Ordering::Acquire));
                if frame.codec.is_some() && theirs != frame.codec {
                    return !tx.is_closed();
                }
                !matches!(
                    tx.try_send(frame.clone()),
                    Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
                )
            });
        }
    }

    /// A video codec of this track failed (#3280): `on_error` of each peer
    /// with a sender of `codec` hears `RtcError::Media` naming the track,
    /// once per failure (`told` holds the peers already told; the pump
    /// clears it when the codec works again). The track itself stays live,
    /// as a browser's does: its self-views keep showing the source.
    fn report_codec_failure(&self, codec: VideoCodec, what: &str, told: &mut HashSet<u64>) {
        let mut peers = Vec::new();
        if let Ok(s) = self.subscribers.lock() {
            for ((peer, _), _, c) in s.iter() {
                if codec_of(c.load(Ordering::Acquire)) == Some(codec) && told.insert(*peer) {
                    peers.push(*peer);
                }
            }
        }
        for peer in peers {
            let msg = format!(
                "local video track {}: the {codec:?} {what}; it sends no video in {codec:?} until that recovers",
                self.id
            );
            crate::native::emit(peer, crate::registry::Event::Error(RtcError::Media(msg)));
        }
    }

    /// Set what the picture shows, once, before the pump starts.
    pub(crate) fn set_hint(&self, hint: crate::native_codec::ContentHint) {
        let _ = self.hint.set(hint);
    }

    /// What the picture shows (a camera's motion unless set).
    pub(crate) fn hint(&self) -> crate::native_codec::ContentHint {
        self.hint.get().copied().unwrap_or_default()
    }

    /// The encoder's target bitrate: the lowest cap, or a default by size
    /// (a screen's higher: sharp text costs more bits than a face).
    fn bitrate(&self, width: u32, height: u32) -> u32 {
        let default = match self.hint() {
            crate::native_codec::ContentHint::Detail => screen::screen_bitrate(width, height),
            crate::native_codec::ContentHint::Motion if width * height > 640 * 480 => 1_500_000,
            crate::native_codec::ContentHint::Motion => 800_000,
        };
        self.caps
            .lock()
            .ok()
            .and_then(|c| c.values().copied().min())
            .map(|cap| cap.min(default))
            .unwrap_or(default)
    }

    /// The pump's frame to the self-views; the first readies them (#3271:
    /// a local track's views were fed but never readied, so stayed black).
    fn show(&self, rgba: &[u8], w: u32, h: u32) {
        self.views.deliver(rgba, w, h);
    }
}

// ============================================================ remote tracks

/// A remote track's outputs, shared by the worker, its decoder and the
/// app's threads.
pub(crate) struct RemoteSink {
    peer: u64,
    frame_cb: Mutex<Option<media::FrameCallback>>,
    views: Views,
    /// f32 bits.
    volume: AtomicU32,
    playing: AtomicBool,
    /// The app's `on_track` has run for this track (set on the peer's thread
    /// right after it). Until then the mixer plays it silent: decoding
    /// starts on the reader thread a hop to that thread before the app can
    /// pause the track, and audio arriving in that hop must not be heard
    /// (#2649).
    announced: AtomicBool,
    pub(crate) ended: AtomicBool,
    /// Audio: the level meter, after decode (48 kHz stereo).
    level: Arc<LevelTap>,
    /// Video: (arrival, RTP timestamp) of the last packets that ended a
    /// frame (test hook: timestamps against time).
    pub(crate) frame_times: Mutex<VecDeque<(Instant, u32)>>,
}

impl RemoteSink {
    pub(crate) fn new(peer: u64) -> Arc<Self> {
        Arc::new(Self {
            peer,
            frame_cb: Mutex::new(None),
            views: Views::default(),
            volume: AtomicU32::new(1.0f32.to_bits()),
            playing: AtomicBool::new(true),
            announced: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            level: Arc::default(),
            frame_times: Mutex::new(VecDeque::new()),
        })
    }

    pub(crate) fn deliver(&self, rgba: &[u8], w: u32, h: u32) {
        if is_shut(self.peer) {
            return;
        }
        self.views.deliver(rgba, w, h);
        if let Ok(mut cb) = self.frame_cb.lock()
            && let Some(cb) = cb.as_mut()
        {
            cb(rgba, w, h);
        }
    }

    pub(crate) fn volume(&self) -> f32 {
        if self.announced.load(Ordering::Acquire) && self.playing.load(Ordering::Acquire) {
            f32::from_bits(self.volume.load(Ordering::Acquire))
        } else {
            0.0
        }
    }
}

// ============================================================ test hooks

/// Loss injection for rinch-rtc's tests (`testing::drop_incoming_*`).
static DROP_VIDEO: AtomicBool = AtomicBool::new(false);
static DROP_AUDIO_EVERY: AtomicU32 = AtomicU32::new(0);
static AUDIO_SEEN: AtomicU32 = AtomicU32::new(0);
/// Offer H.264 first (`testing::prefer_h264`), or only (`h264_only`).
pub(crate) static PREFER_H264: AtomicBool = AtomicBool::new(false);
pub(crate) static H264_ONLY: AtomicBool = AtomicBool::new(false);

pub(crate) fn drop_video_packet() -> bool {
    DROP_VIDEO.load(Ordering::Relaxed)
}

pub(crate) fn drop_audio_packet() -> bool {
    let every = DROP_AUDIO_EVERY.load(Ordering::Relaxed);
    let n = AUDIO_SEEN.fetch_add(1, Ordering::Relaxed);
    every != 0 && n % every == every - 1
}

pub(crate) async fn devices(kind: MediaKind) -> Vec<DeviceInfo> {
    host::host().devices(match kind {
        MediaKind::Video => host::DeviceClass::Video,
        MediaKind::Audio => host::DeviceClass::AudioInput,
    })
}

pub(crate) async fn audio_output_devices() -> Vec<DeviceInfo> {
    host::host().devices(host::DeviceClass::AudioOutput)
}

// ======================================================== worker commands

/// Media commands for a peer's task on the worker (native.rs).
pub(crate) enum MediaCmd {
    AddTrack {
        sender: u64,
        tx: u64,
        source: Arc<LocalSource>,
    },
    AddTransceiver {
        kind: MediaKind,
        direction: Direction,
        sender: u64,
        tx: u64,
    },
    ReplaceTrack {
        req: u64,
        sender: u64,
        source: Option<Arc<LocalSource>>,
    },
    SetDirection {
        tx: u64,
        direction: Direction,
    },
    StopTransceiver {
        tx: u64,
    },
}
