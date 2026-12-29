//! Platform-agnostic video player handle.
//!
//! [`VideoPlayer`] wraps a platform-specific backend (libmpv on desktop,
//! HTMLVideoElement on WASM) and exposes reactive [`Signal`]s for UI binding.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use rinch_core::Signal;

/// A thread-safe callback for receiving decoded video frames.
/// Called with (rgba_pixels, width, height).
pub type FrameSink = Arc<dyn Fn(&[u8], u32, u32) + Send + Sync>;

/// Global counter for unique player IDs.
pub(crate) static NEXT_PLAYER_ID: AtomicU32 = AtomicU32::new(0);

/// Playback state of the video player.
#[derive(Debug, Clone, PartialEq)]
pub enum PlaybackState {
    /// No video loaded.
    Idle,
    /// Video is loading/buffering.
    Loading,
    /// Video is actively playing.
    Playing,
    /// Video is paused.
    Paused,
    /// Playback reached the end.
    Ended,
    /// An error occurred.
    Error(String),
}

/// Platform-specific backend trait.
///
/// Implemented by `MpvPlayer` (desktop) and `WebVideoPlayer` (WASM).
pub trait VideoPlayerBackend {
    fn play(&self);
    fn pause(&self);
    fn seek(&self, seconds: f64);
    fn set_volume(&self, vol: f32);
    fn set_muted(&self, muted: bool);
    fn set_source(&self, src: &str);
    /// Release the backend's resources.
    ///
    /// A backend holding a frame sink (see [`set_frame_sink`]) must drop it
    /// here: the sink owns the player's render surface, and the surface — with
    /// the last frame it holds — stays registered until the sink is dropped
    /// (issue #363). Dropping the backend releases it too.
    ///
    /// [`set_frame_sink`]: VideoPlayerBackend::set_frame_sink
    fn cleanup(&self);

    /// Poll for updates from the backend (e.g., mpv event thread).
    ///
    /// Called from the main thread event loop to drain pending updates
    /// and apply them to signals. Default is a no-op.
    fn poll_updates(&self) {}

    /// When [`poll_updates`](Self::poll_updates) is needed. Asked after each
    /// change of the player, and after each poll.
    fn polling(&self) -> Polling {
        Polling::WhilePlaying
    }

    /// Set a frame sink callback that receives decoded RGBA frames.
    ///
    /// The sink is called from the main thread during `poll_updates()` with
    /// each decoded frame. The sink is `Send + Sync` so it can route frames
    /// to a `SurfaceWriter` for compositing.
    #[cfg(not(target_arch = "wasm32"))]
    fn set_frame_sink(&self, _sink: FrameSink) {}
}

/// When a backend is to be polled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polling {
    /// From [`VideoPlayer::play`] to [`VideoPlayer::pause`] or the end.
    WhilePlaying,
    /// Now, paused or not: it is about to learn something to report, such as
    /// that its source is refused.
    Needed,
    /// Not until it is played or given another source.
    Done,
}

/// Handle to a video player instance.
///
/// Wraps a platform-specific backend and exposes reactive signals
/// that can be read by UI components (e.g., `VideoControls`).
///
/// `VideoPlayer` is cheaply cloneable (all data is behind `Rc`).
#[derive(Clone)]
pub struct VideoPlayer {
    /// Unique player ID, used for viewport naming.
    pub(crate) id: u32,
    pub(crate) inner: Rc<RefCell<Box<dyn VideoPlayerBackend>>>,
    /// Whether the video is currently playing.
    pub playing: Signal<bool>,
    /// Current playback position in seconds.
    pub position: Signal<f64>,
    /// Total duration in seconds.
    pub duration: Signal<f64>,
    /// Volume level (0.0 to 1.0).
    pub volume: Signal<f32>,
    /// Whether audio is muted.
    pub muted: Signal<bool>,
    /// Seconds buffered ahead of current position.
    pub buffered: Signal<f64>,
    /// Current playback state.
    pub state: Signal<PlaybackState>,
    /// Whether at least one decoded frame has been handed to the compositor
    /// for the current source.
    ///
    /// The `VideoViewport` gates its compositing hole on this: until a real
    /// frame exists there is nothing to show through the hole, so cutting one
    /// would make the region see-through to the desktop on a transparent
    /// window (issue #186). Monotonic within a source; reset by
    /// [`VideoPlayer::set_source`].
    pub has_frame: Signal<bool>,
    /// Whether a seek is in progress: from [`VideoPlayer::seek`] until the
    /// player has the picture it lands on, or the seek failed. Meanwhile
    /// `position` is where it was asked to go.
    ///
    /// Only the built-in players set it; with a backend of your own
    /// ([`VideoPlayer::new`]) it stays `false`.
    pub seeking: Signal<bool>,
    /// Whether the frame-sink factory has already given this player its sink.
    ///
    /// The sink owns the player's render surface (issue #363), so it is made
    /// once, on the first `play()`, and kept across pause and resume; `cleanup`
    /// clears it, so a player played again after cleanup gets a fresh one.
    pub(crate) frame_sink_installed: Rc<Cell<bool>>,
}

impl VideoPlayer {
    /// Create a new video player with the given backend.
    pub fn new(backend: Box<dyn VideoPlayerBackend>) -> Self {
        let id = NEXT_PLAYER_ID.fetch_add(1, Ordering::Relaxed);
        Self {
            id,
            inner: Rc::new(RefCell::new(backend)),
            playing: Signal::new(false),
            position: Signal::new(0.0),
            duration: Signal::new(0.0),
            volume: Signal::new(1.0),
            muted: Signal::new(false),
            buffered: Signal::new(0.0),
            state: Signal::new(PlaybackState::Idle),
            has_frame: Signal::new(false),
            seeking: Signal::new(false),
            frame_sink_installed: Rc::new(Cell::new(false)),
        }
    }

    /// Get the unique viewport name for this player.
    ///
    /// Used as the `data-viewport` attribute value on the `VideoViewport` div,
    /// allowing multiple viewports to coexist.
    pub fn viewport_id(&self) -> String {
        format!("video-{}", self.id)
    }

    /// Start or resume playback.
    ///
    /// A video that has ended starts again from the beginning. One moved with
    /// [`seek`](Self::seek) after its end plays from there.
    pub fn play(&self) {
        if self.has_ended() {
            self.inner.borrow().seek(0.0);
            self.position.set(0.0);
        }
        self.inner.borrow().play();
        self.playing.set(true);
        self.state.set(PlaybackState::Playing);
        crate::register_active_player(self.clone());
    }

    /// Pause playback.
    ///
    /// A video that has ended is stopped already, and stays
    /// [`PlaybackState::Ended`].
    pub fn pause(&self) {
        if self.has_ended() {
            return;
        }
        self.inner.borrow().pause();
        self.playing.set(false);
        self.state.set(PlaybackState::Paused);
        crate::unregister_active_player(self);
        crate::poll_as_needed(self);
    }

    /// Read untracked: an effect that plays or pauses a video does not depend
    /// on its state by that.
    fn has_ended(&self) -> bool {
        rinch_core::untracked(|| self.state.get()) == PlaybackState::Ended
    }

    /// Toggle between play and pause.
    pub fn toggle(&self) {
        if self.playing.get() {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Seek to a position in seconds. Paused or not, the picture there is
    /// shown; [`seeking`](Self::seeking) is true until it is.
    ///
    /// A video that has ended is [`PlaybackState::Paused`] from then on, and
    /// [`play`](Self::play) plays it from there.
    pub fn seek(&self, seconds: f64) {
        self.inner.borrow().seek(seconds);
        // Said here, not left to the backend: one that answers later (a
        // decoder process) or never (a browser fires no event for it) would
        // leave it `Ended`, from which `play()` starts over. If the seek
        // leaves it at the end, the backend says `Ended` again.
        if self.has_ended() {
            self.state.set(PlaybackState::Paused);
        }
        self.position.set(seconds);
        // A paused player is polled until it has the picture.
        crate::poll_as_needed(self);
    }

    /// Set the volume (0.0 to 1.0).
    pub fn set_volume(&self, vol: f32) {
        let vol = vol.clamp(0.0, 1.0);
        self.inner.borrow().set_volume(vol);
        self.volume.set(vol);
    }

    /// Set whether audio is muted.
    pub fn set_muted(&self, muted: bool) {
        self.inner.borrow().set_muted(muted);
        self.muted.set(muted);
    }

    /// Load a new video source (file path or URL).
    pub fn set_source(&self, src: &str) {
        self.state.set(PlaybackState::Loading);
        self.position.set(0.0);
        self.duration.set(0.0);
        // Any frame we still hold belongs to the previous source.
        // `set_if_changed` for the same reason the write side uses it: a source
        // loaded before the first frame would otherwise flush the viewport
        // effect a second time for a value that did not move.
        self.has_frame.set_if_changed(false);
        self.seeking.set_if_changed(false);
        self.inner.borrow().set_source(src);
        crate::increment_video_loaded();
        crate::poll_as_needed(self);
    }

    /// Poll the backend for updates (position, duration, state, etc.).
    ///
    /// Called automatically by `poll_active_players()` in the event loop.
    pub fn poll(&self) {
        self.inner.borrow().poll_updates();
    }

    /// Clean up resources and unregister this player from the active list.
    ///
    /// `use_video_player` wires this to the creating component's scope, so a
    /// player stops being polled when the component showing it is unmounted
    /// (issue #141). Call it directly only for a player built outside a render.
    pub fn cleanup(&self) {
        // The backend drops its frame sink here, which unregisters the
        // player's render surface (issue #363).
        self.inner.borrow().cleanup();
        self.frame_sink_installed.set(false);
        // The surface that held the last frame is gone with the sink: nothing
        // fills the viewport until the next frame arrives (#186).
        self.has_frame.set_if_changed(false);
        crate::unregister_active_player(self);
        crate::decrement_video_loaded();
    }

    /// Set a frame sink that receives decoded RGBA frames.
    ///
    /// Frames are delivered through this callback and routed to the
    /// RenderSurface compositing pipeline via `SurfaceWriter`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_frame_sink(&self, sink: FrameSink) {
        self.inner.borrow().set_frame_sink(sink);
    }
}

impl std::fmt::Debug for VideoPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoPlayer")
            .field("playing", &self.playing.get())
            .field("position", &self.position.get())
            .field("duration", &self.duration.get())
            .field("state", &self.state.get())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noop_player() -> VideoPlayer {
        VideoPlayer::new(Box::new(crate::viewport::NoopBackend))
    }

    /// A player that has never decoded anything must not claim a frame — the
    /// `VideoViewport` gates its compositing hole on this (issue #186).
    #[test]
    fn a_new_player_has_no_frame() {
        assert!(!noop_player().has_frame.get());
    }

    /// A new source makes any frame we still hold stale, so the hole closes
    /// again until the new source decodes.
    #[test]
    fn loading_a_new_source_forgets_the_previous_frame() {
        let player = noop_player();
        player.has_frame.set(true);
        player.set_source("second.mp4");
        assert!(
            !player.has_frame.get(),
            "set_source resets has_frame — the old frame belongs to the old source"
        );
    }
}
