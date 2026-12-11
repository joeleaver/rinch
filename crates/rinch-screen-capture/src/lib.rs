//! Cross-platform screen capture for rinch.
//!
//! Captures screen/window content and delivers frames via [`rinch_av::VideoTrack`].
//!
//! # Platform Support
//!
//! | Platform | Backend | Notes |
//! |----------|---------|-------|
//! | Linux (Wayland/X11) | PipeWire + XDG Portal | User selects source via system dialog; libpipewire loaded at run time |
//! | WASM | `getDisplayMedia()` | Browser-native screen sharing |
//!
//! # Example
//!
//! ```ignore
//! use rinch_screen_capture::{ScreenCapture, CaptureConfig};
//!
//! // Start capture — shows platform screen picker dialog
//! let capture = ScreenCapture::start(CaptureConfig::default())?;
//!
//! // Get the VideoTrack (same type as camera — works with WebRTC, RenderSurface, etc.)
//! let track = capture.video_track();
//!
//! // Read frames
//! if let Some(frame) = track.latest_frame() {
//!     println!("{}x{}", frame.width, frame.height);
//! }
//!
//! // Stop when done
//! capture.stop();
//! ```
//!
//! # Whether a share can open
//!
//! On Linux nothing links libpipewire (#3325): a program built with this
//! crate starts on a machine without PipeWire, and there
//! [`ScreenCapture::start`] returns [`CaptureError::Unavailable`] before any
//! picker opens. [`is_available`] asks beforehand, so an app can hide its
//! "Share screen" button.
//!
//! # Frames as they come, and the end of a share
//!
//! [`ScreenCapture::start_with`] also hands each frame to a callback as it
//! is captured (rinch-rtc's `LocalTrack::screen` sends them in a call).
//! When the person stops sharing from the system's own controls (GNOME's
//! "Stop sharing", the browser's bar), or the stream fails, the capture
//! ends by itself: [`ScreenCapture::is_ended`] turns `true` and
//! [`ScreenCapture::on_ended`]'s callback runs once. Neither happens for
//! [`stop`](ScreenCapture::stop) or a drop, as a browser fires no `ended`
//! for `track.stop()`.

#[cfg(target_os = "linux")]
mod pipewire_capture;

#[cfg(target_arch = "wasm32")]
mod web_capture;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub use rinch_av::VideoTrack;
pub use rinch_av::camera::VideoFrame;

/// Thread-safe frame delivery channel shared between capture thread and VideoTrack.
type FrameSink = Arc<Mutex<Option<VideoFrame>>>;

/// Called with each captured frame, on the capture's own thread (the
/// PipeWire thread on Linux, the page's on the web).
pub type FrameCallback = Box<dyn FnMut(&VideoFrame) + Send>;

/// Where the backends deliver a frame: the track's latest-frame slot and
/// the optional [`FrameCallback`].
pub(crate) struct Delivery {
    sink: FrameSink,
    on_frame: Option<FrameCallback>,
}

impl Delivery {
    pub(crate) fn deliver(&mut self, frame: VideoFrame) {
        if let Some(cb) = self.on_frame.as_mut() {
            cb(&frame);
        }
        if let Ok(mut latest) = self.sink.lock() {
            *latest = Some(frame);
        }
    }
}

type EndedCallback = Box<dyn FnOnce() + Send>;

/// Whether a capture ended by itself, and whom to tell (once).
#[derive(Clone, Default)]
pub(crate) struct Ended(Arc<EndedInner>);

#[derive(Default)]
struct EndedInner {
    ended: AtomicBool,
    callback: Mutex<Option<EndedCallback>>,
}

impl Ended {
    /// The capture ended: set the flag and run the callback, the first time
    /// only.
    pub(crate) fn fire(&self) {
        if self.0.ended.swap(true, Ordering::AcqRel) {
            return;
        }
        // Taken under the lock, run outside it.
        let cb = self.0.callback.lock().ok().and_then(|mut c| c.take());
        if let Some(cb) = cb {
            cb();
        }
    }

    fn is_ended(&self) -> bool {
        self.0.ended.load(Ordering::Acquire)
    }

    /// Store `cb`, or run it now if the capture already ended. `fire` sets
    /// the flag before it takes the lock, so a callback stored under the
    /// lock after a false read is always taken by that `fire`.
    fn on_ended(&self, cb: EndedCallback) {
        let now = match self.0.callback.lock() {
            Ok(mut c) if !self.is_ended() => {
                *c = Some(cb);
                None
            }
            _ => Some(cb),
        };
        if let Some(cb) = now {
            cb();
        }
    }
}

/// Configuration for screen capture.
#[derive(Debug, Clone)]
pub struct CaptureConfig {
    /// Maximum frames per second (0 = no limit). Default: 30.
    pub max_fps: u32,
    /// Whether to show the cursor in captured frames. Default: true.
    pub show_cursor: bool,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            max_fps: 30,
            show_cursor: true,
        }
    }
}

/// Error type for screen capture operations.
#[derive(Debug)]
pub enum CaptureError {
    /// The user cancelled the screen picker dialog.
    Cancelled,
    /// Platform-specific error.
    Platform(String),
    /// Screen capture is not supported on this platform.
    Unsupported,
    /// Supported here, but this machine lacks what it needs: on Linux,
    /// libpipewire could not be loaded. The text says why.
    Unavailable(String),
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CaptureError::Cancelled => write!(f, "screen capture cancelled by user"),
            CaptureError::Platform(msg) => write!(f, "screen capture error: {msg}"),
            CaptureError::Unsupported => write!(f, "screen capture not supported on this platform"),
            CaptureError::Unavailable(why) => write!(f, "screen capture unavailable: {why}"),
        }
    }
}

impl std::error::Error for CaptureError {}

/// Whether a screen share can open on this machine, without opening one.
///
/// - **Linux:** libpipewire loads (it is loaded now, the first time, and
///   kept). The desktop's portal is not asked: a share can still fail there
///   if no ScreenCast portal runs.
/// - **Web:** the browser has `navigator.mediaDevices.getDisplayMedia`.
/// - **Elsewhere:** `false`.
pub fn is_available() -> bool {
    availability().is_ok()
}

/// [`is_available`], with the reason when it is not: the
/// [`CaptureError`] that [`ScreenCapture::start`] would return before
/// opening a picker.
pub fn availability() -> Result<(), CaptureError> {
    #[cfg(target_os = "linux")]
    {
        pipewire_capture::loader().get().map(|_| ())
    }
    #[cfg(target_arch = "wasm32")]
    {
        web_capture::availability()
    }
    #[cfg(not(any(target_os = "linux", target_arch = "wasm32")))]
    {
        Err(CaptureError::Unsupported)
    }
}

/// A running screen capture session.
///
/// Frames are delivered to the internal [`VideoTrack`] which can be read
/// via `video_track()`. Drop or call `stop()` to end capture.
pub struct ScreenCapture {
    track: VideoTrack,
    ended: Ended,
    // Kept alive for Drop — stops capture on drop.
    #[cfg(target_os = "linux")]
    _inner: pipewire_capture::PipeWireCapture,
    #[cfg(target_arch = "wasm32")]
    _inner: web_capture::WebCapture,
}

impl ScreenCapture {
    /// Start screen capture.
    ///
    /// Shows a platform-native screen/window picker dialog. Blocks until the
    /// user selects a source (or cancels). Returns a `ScreenCapture` that
    /// delivers frames to an internal `VideoTrack`.
    ///
    /// # Errors
    ///
    /// - `CaptureError::Cancelled` if the user dismisses the picker
    /// - `CaptureError::Unavailable` where the machine lacks what capture
    ///   needs (Linux: libpipewire; web: `getDisplayMedia`), before any
    ///   picker opens
    /// - `CaptureError::Platform` for system-level errors
    /// - `CaptureError::Unsupported` on unsupported platforms
    pub fn start(config: CaptureConfig) -> Result<Self, CaptureError> {
        Self::start_inner(config, None)
    }

    /// [`start`](Self::start), and also hand each frame to `on_frame` as it
    /// is captured (on the capture's thread), before it becomes the
    /// track's latest frame. Frames come at most `max_fps` a second.
    pub fn start_with(
        config: CaptureConfig,
        on_frame: FrameCallback,
    ) -> Result<Self, CaptureError> {
        Self::start_inner(config, Some(on_frame))
    }

    fn start_inner(
        config: CaptureConfig,
        on_frame: Option<FrameCallback>,
    ) -> Result<Self, CaptureError> {
        let track = VideoTrack::new("screen-capture");
        let ended = Ended::default();
        // The capture thread writes frames, VideoTrack reads them.
        let delivery = Delivery {
            sink: track.frame_sink(),
            on_frame,
        };

        #[cfg(target_os = "linux")]
        {
            let inner = pipewire_capture::PipeWireCapture::start(delivery, &config, ended.clone())?;
            Ok(Self {
                track,
                ended,
                _inner: inner,
            })
        }

        #[cfg(target_arch = "wasm32")]
        {
            let inner = web_capture::WebCapture::start(delivery, &config, ended.clone())?;
            Ok(Self {
                track,
                ended,
                _inner: inner,
            })
        }

        #[cfg(not(any(target_os = "linux", target_arch = "wasm32")))]
        {
            let _ = (config, track, ended, delivery);
            Err(CaptureError::Unsupported)
        }
    }

    /// Whether the capture ended by itself: the person stopped sharing from
    /// the system's controls, or the stream failed. Not set by
    /// [`stop`](Self::stop).
    pub fn is_ended(&self) -> bool {
        self.ended.is_ended()
    }

    /// Run `cb` once when the capture ends by itself (see
    /// [`is_ended`](Self::is_ended)); at once if it already has. It runs on
    /// the capture's thread. Replaces an earlier callback.
    pub fn on_ended(&self, cb: impl FnOnce() + Send + 'static) {
        self.ended.on_ended(Box::new(cb));
    }

    /// Get the `VideoTrack` receiving captured frames.
    ///
    /// This is the same `VideoTrack` type used by cameras — it works with
    /// `RenderSurface`, WebRTC `PeerConnection`, or any other consumer.
    pub fn video_track(&self) -> &VideoTrack {
        &self.track
    }

    /// Stop the capture.
    pub fn stop(self) {
        drop(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn ended_runs_its_callback_once_whenever_it_is_registered() {
        let runs = Arc::new(AtomicU32::new(0));
        // Registered before the end.
        let e = Ended::default();
        let r = runs.clone();
        e.on_ended(Box::new(move || {
            r.fetch_add(1, Ordering::SeqCst);
        }));
        assert!(!e.is_ended());
        e.fire();
        e.fire();
        assert!(e.is_ended());
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        // Registered after: runs at once.
        let r = runs.clone();
        e.on_ended(Box::new(move || {
            r.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_frame_reaches_the_callback_and_the_track() {
        let track = VideoTrack::new("t");
        let seen = Arc::new(AtomicU32::new(0));
        let s = seen.clone();
        let mut d = Delivery {
            sink: track.frame_sink(),
            on_frame: Some(Box::new(move |f: &VideoFrame| {
                s.store(f.width, Ordering::SeqCst);
            })),
        };
        d.deliver(VideoFrame {
            data: vec![0; 3 * 2 * 4],
            width: 3,
            height: 2,
            timestamp_us: 0,
        });
        assert_eq!(seen.load(Ordering::SeqCst), 3);
        assert_eq!(track.latest_frame().map(|f| f.height), Some(2));
    }
}
