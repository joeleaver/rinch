//! Audio and video tracks (the `media` feature). Design record:
//! `docs/design/rtc-media.md` (issue #1916, decided 2026-10-26).
//!
//! The model is the browser's, simplified:
//!
//! - A [`LocalTrack`] is something this app sends: the camera, the
//!   microphone, a screen ([`LocalTrack::screen`]), or a source the app
//!   feeds itself ([`LocalTrack::video_source`], [`LocalTrack::audio_source`]).
//! - [`Peer::add_track`](crate::Peer::add_track) sends one, through a
//!   [`Sender`] (`replace_track` swaps it without renegotiating).
//!   [`Peer::add_transceiver`](crate::Peer::add_transceiver) asks to
//!   receive without sending.
//! - [`Peer::on_track`](crate::Peer::on_track) hands over each
//!   [`RemoteTrack`] that arrives. Remote audio plays by itself; remote
//!   video is shown with [`MediaView`].
//! - Mute is [`LocalTrack::set_enabled`]`(false)`: black frames or silence,
//!   and the far side sees `on_mute`.
//!
//! Threading, callbacks and lifetime are the data-channel rules (the [crate
//! docs](crate#threading)): callbacks run on the thread that made the peer or
//! opened the track, in a batch, and are dropped when the component that
//! registered them unmounts. A track open when its thread ends is closed.

mod devices;
pub(crate) mod level;
mod local;
mod peer;
mod peer_api;
mod remote;
mod sender;
mod view;
pub use devices::*;
pub(crate) use level::Target;
pub use level::{AudioLevel, LEVEL_INTERVAL_MS, SILENCE_DBOV, VadOptions};
pub use local::*;
pub(crate) use peer::*;
pub use remote::*;
pub use sender::*;

#[cfg(all(feature = "media-cisco-openh264", not(target_arch = "wasm32")))]
pub use crate::native_media::load_openh264;
pub use view::{MediaTrack, MediaView};

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::registry::{self, Slot, with_peer};
use crate::shutdown::{is_shut, made_here, or_shut};
use crate::{Peer, RtcError, next_id};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use crate::native_media as backend;
#[cfg(target_arch = "wasm32")]
pub(crate) use crate::wasm_media as backend;

/// End this thread's tracks and listeners that are shut, silently.
pub(crate) fn sweep_shut() {
    local::sweep_shut();
    level::sweep_shut();
    devices::sweep_shut();
}

// ------------------------------------------------------------------ types

/// Audio or video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Audio,
    Video,
}

/// A transceiver's direction (`RTCRtpTransceiverDirection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    SendRecv,
    SendOnly,
    RecvOnly,
    Inactive,
}

/// Why a media call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MediaError {
    /// The user, or the browser's policy, refused the device.
    PermissionDenied,
    /// No such device.
    DeviceNotFound(String),
    /// The device is busy elsewhere.
    DeviceInUse,
    /// Not available here: no camera API, a codec missing, autoplay refused.
    NotSupported(String),
    /// The stack failed underneath.
    Backend(String),
}

impl std::fmt::Display for MediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MediaError::PermissionDenied => write!(f, "permission denied"),
            MediaError::DeviceNotFound(m) => write!(f, "device not found: {m}"),
            MediaError::DeviceInUse => write!(f, "device in use"),
            MediaError::NotSupported(m) => write!(f, "not supported: {m}"),
            MediaError::Backend(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for MediaError {}

/// A device a picker can offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    /// The system's default device of its kind: what `device: None` opens
    /// (desktop), or the browser's first entry of the kind (web). A list
    /// has at most one, and puts it first.
    pub is_default: bool,
}

/// Options for [`LocalTrack::camera`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraOptions {
    /// `None`: the default camera.
    pub device: Option<String>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for CameraOptions {
    fn default() -> Self {
        Self {
            device: None,
            width: 640,
            height: 480,
            fps: 30,
        }
    }
}

/// Options for [`LocalTrack::screen`]: what a screen share sends.
///
/// The defaults are screen-friendly, as a browser's `getDisplayMedia` with
/// `contentHint = 'detail'`: a large picture at a low frame rate, encoded
/// to keep text sharp (frames are skipped under a tight budget, never the
/// picture blurred).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenOptions {
    /// The largest picture sent. A bigger screen or window is scaled down
    /// to fit, keeping its shape; a smaller one is sent as it is.
    pub max_width: u32,
    pub max_height: u32,
    /// Frames a second, at most (a still screen sends fewer).
    pub fps: u32,
    /// Show the pointer in the picture. On the web the browser decides.
    pub cursor: bool,
}

impl Default for ScreenOptions {
    fn default() -> Self {
        Self {
            max_width: 1920,
            max_height: 1080,
            fps: 15,
            cursor: true,
        }
    }
}

/// Options for [`LocalTrack::microphone`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MicrophoneOptions {
    /// `None`: the default microphone.
    pub device: Option<String>,
    /// Echo cancellation, noise suppression and gain control, all on by
    /// default. Change them later with
    /// [`LocalTrack::set_audio_processing`].
    pub processing: AudioProcessing,
}

/// The voice processing on a microphone track (#3204): what a browser
/// calls `echoCancellation`, `noiseSuppression` and `autoGainControl`.
///
/// On desktop rinch runs WebRTC's own audio processing module (AEC3, the
/// noise suppressor and AGC2, through the `sonora` crate) on the
/// microphone, with what the call is playing as the echo canceller's
/// reference. On the web the browser does it, asked through the track's
/// constraints; a browser may decline one, and some only take a change
/// when the track is opened again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioProcessing {
    /// Remove the far side's voice, played by this device's speaker, from
    /// what the microphone sends.
    pub echo_cancellation: bool,
    /// Remove steady background noise: fans, hum, hiss.
    pub noise_suppression: bool,
    /// Bring a quiet or loud voice to a steady level.
    pub auto_gain_control: bool,
}

impl AudioProcessing {
    /// Everything on: the default, as a browser's `getUserMedia` does.
    pub const ON: Self = Self {
        echo_cancellation: true,
        noise_suppression: true,
        auto_gain_control: true,
    };
    /// Everything off: the microphone as it is (music, a studio mic).
    pub const OFF: Self = Self {
        echo_cancellation: false,
        noise_suppression: false,
        auto_gain_control: false,
    };

    /// Anything on.
    pub fn any(&self) -> bool {
        self.echo_cancellation || self.noise_suppression || self.auto_gain_control
    }
}

impl Default for AudioProcessing {
    fn default() -> Self {
        Self::ON
    }
}

/// Options for [`LocalTrack::video_source`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSourceOptions {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for VideoSourceOptions {
    fn default() -> Self {
        Self {
            width: 640,
            height: 480,
            fps: 30,
        }
    }
}

/// Options for [`LocalTrack::audio_source`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioSourceOptions {
    pub sample_rate: u32,
    pub channels: u16,
}

impl Default for AudioSourceOptions {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            channels: 1,
        }
    }
}

/// A remote video track's frame callback (`RemoteTrack::on_frame`).
pub(crate) type FrameCallback = Box<dyn FnMut(&[u8], u32, u32) + Send>;

// --------------------------------------------------------- source writers

/// The latest frame an app-fed video source holds.
pub(crate) struct VideoSlot {
    pub(crate) latest: Mutex<Option<(Vec<u8>, u32, u32)>>,
    /// Bumped by every push, so a reader can tell a new frame.
    pub(crate) seq: AtomicU64,
    /// Set when the track ends (stopped or dropped).
    pub(crate) ended: Arc<AtomicBool>,
    /// Its id, for `shutdown()`.
    made: u64,
    /// Frames the backend took into the track (test hook).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) taken: AtomicU64,
}

/// Feeds a [`LocalTrack::video_source`]. `Send + Sync`: push from any thread.
/// Only the latest frame is kept.
#[derive(Clone)]
pub struct VideoSourceWriter {
    pub(crate) slot: Arc<VideoSlot>,
}

impl VideoSourceWriter {
    pub(crate) fn new() -> Self {
        Self {
            slot: Arc::new(VideoSlot {
                latest: Mutex::new(None),
                seq: AtomicU64::new(0),
                ended: Arc::new(AtomicBool::new(false)),
                made: next_id(),
                taken: AtomicU64::new(0),
            }),
        }
    }

    /// Hand over a frame: RGBA8, `width * height * 4` bytes, rows tightly
    /// packed. A frame of the wrong length is ignored.
    pub fn push_rgba(&self, rgba: &[u8], width: u32, height: u32) {
        if rgba.len() != (width as usize) * (height as usize) * 4 || width == 0 || height == 0 {
            tracing::warn!("rinch-rtc: video_source frame of the wrong size ignored");
            return;
        }
        if let Ok(mut l) = self.slot.latest.lock() {
            match l.as_mut() {
                Some((buf, w, h)) if buf.len() == rgba.len() => {
                    buf.copy_from_slice(rgba);
                    (*w, *h) = (width, height);
                }
                _ => *l = Some((rgba.to_vec(), width, height)),
            }
        }
        self.slot.seq.fetch_add(1, Ordering::Release);
    }

    /// The track ended (stopped, dropped, or its peer's sender let go of
    /// nothing: the *track* is what counts). Stop producing frames.
    pub fn is_ended(&self) -> bool {
        self.slot.ended.load(Ordering::Acquire) || is_shut(self.slot.made)
    }
}

/// Samples queued by an app-fed audio source; at most one second is kept
/// (the oldest go first).
pub(crate) struct AudioQueue {
    pub(crate) samples: Mutex<VecDeque<f32>>,
    pub(crate) sample_rate: u32,
    pub(crate) channels: u16,
    /// Set when the track ends (stopped or dropped).
    pub(crate) ended: Arc<AtomicBool>,
    /// Its id, for `shutdown()`.
    made: u64,
    /// Samples the backend took off the queue (test hook).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) taken: AtomicU64,
}

/// Feeds a [`LocalTrack::audio_source`]. `Send + Sync`.
#[derive(Clone)]
pub struct AudioSourceWriter {
    pub(crate) queue: Arc<AudioQueue>,
}

impl AudioSourceWriter {
    pub(crate) fn new(options: AudioSourceOptions) -> Self {
        Self {
            queue: Arc::new(AudioQueue {
                samples: Mutex::new(VecDeque::new()),
                sample_rate: options.sample_rate.max(1),
                channels: options.channels.max(1),
                ended: Arc::new(AtomicBool::new(false)),
                made: next_id(),
                taken: AtomicU64::new(0),
            }),
        }
    }

    /// Queue interleaved `f32` samples in [-1, 1], at the source's rate and
    /// channel count.
    pub fn push(&self, interleaved: &[f32]) {
        let cap = self.queue.sample_rate as usize * self.queue.channels as usize;
        if let Ok(mut q) = self.queue.samples.lock() {
            q.extend(interleaved.iter().copied());
            while q.len() > cap {
                q.pop_front();
            }
        }
    }

    /// The track ended: stop producing samples.
    pub fn is_ended(&self) -> bool {
        self.queue.ended.load(Ordering::Acquire) || is_shut(self.queue.made)
    }
}
