//! libmpv-based video player backend with software frame rendering.
//!
//! libmpv is loaded at run time (the `libmpv` module). A background thread
//! (the `events` module) polls mpv events (property changes, end-of-file, etc.)
//! and sends updates to the main thread via a channel. The main thread
//! applies these updates to Signals during the event loop tick.
//!
//! Video frames are extracted via mpv's software render API: mpv decodes
//! (with hardware acceleration when available via `--hwdec=auto`, unless the
//! player is untrusted) and renders each frame into a CPU pixel buffer. The
//! pixels are then uploaded to a wgpu texture for compositing with the Vello
//! UI layer.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use rinch_core::Signal;

use super::events::{self, MpvUpdate};
use super::frame_size::FrameLimits;
use super::libmpv::handle::{Handle, Uninitialized};
use super::libmpv::loader::{Libmpv, loader};
use super::libmpv::render::RenderContext;
use super::local_stream::{LocalStream, open_regular_file};
use super::untrusted;
use crate::error::VideoError;
use crate::options::PlayerOptions;
use crate::player::{PlaybackState, Polling, VideoPlayer, VideoPlayerBackend};

mod refusal;
mod seek;
#[cfg(test)]
mod tests;

use refusal::UntrustedSource;
use seek::Seeks;

/// libmpv-based video player with software frame rendering.
pub struct MpvPlayer {
    /// Renders frames. First, so that it is dropped before this player's hold
    /// on the core.
    render: RefCell<RenderContext>,
    pub(super) core: Arc<Mutex<Handle>>,
    /// Reusable pixel buffer for SW rendering (avoids per-frame allocation).
    pub(super) render_buffer: RefCell<Vec<u8>>,
    /// The video's display size (`dwidth`, `dheight`), zero until known.
    video_size: Cell<(i64, i64)>,
    /// The sizes a frame may have.
    limits: FrameLimits,
    /// An untrusted player's one way to a file. `None` for a trusted player.
    untrusted: Option<UntrustedSource>,
    /// Receive updates from the mpv event polling thread.
    update_rx: mpsc::Receiver<MpvUpdate>,
    /// Signal references for applying updates on the main thread.
    pub(super) signals: PlayerSignals,
    /// Cleared to stop the event thread.
    running: Arc<AtomicBool>,
    /// Set to true on EndFile — short-circuits all mpv interaction in poll_updates.
    /// Cleared when play() restarts playback.
    finished: Cell<bool>,
    /// Optional frame sink for delivering frames to the RenderSurface pipeline.
    frame_sink: RefCell<Option<crate::player::FrameSink>>,
    seeks: Seeks,
}

/// A player's signals, which its backend sets.
#[derive(Clone)]
pub(super) struct PlayerSignals {
    pub(super) playing: Signal<bool>,
    pub(super) position: Signal<f64>,
    pub(super) duration: Signal<f64>,
    pub(super) volume: Signal<f32>,
    pub(super) muted: Signal<bool>,
    pub(super) buffered: Signal<f64>,
    pub(super) state: Signal<PlaybackState>,
    pub(super) has_frame: Signal<bool>,
    pub(super) seeking: Signal<bool>,
}

impl PlayerSignals {
    /// A player's, before its source is loaded.
    pub(super) fn new() -> Self {
        Self {
            playing: Signal::new(false),
            position: Signal::new(0.0),
            duration: Signal::new(0.0),
            volume: Signal::new(1.0),
            muted: Signal::new(false),
            buffered: Signal::new(0.0),
            state: Signal::new(PlaybackState::Loading),
            has_frame: Signal::new(false),
            seeking: Signal::new(false),
        }
    }
}

impl std::fmt::Debug for MpvPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MpvPlayer").finish_non_exhaustive()
    }
}

impl VideoPlayerBackend for MpvPlayer {
    fn poll_updates(&self) {
        // Short-circuit: once playback ended, stop all mpv interaction.
        // This prevents any render API calls that might block after EndFile.
        // A refused source has nothing to update either.
        if self.hold_rejection() || self.finished.get() {
            return;
        }

        // Drain mpv event updates (position, duration, state, video dimensions)
        loop {
            match self.update_rx.try_recv() {
                Ok(update) => self.apply(update),
                Err(mpsc::TryRecvError::Empty) => break,
                // The event thread is gone: the core shut down, or its lock
                // was poisoned. Nothing will report a seek's end any more.
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.forget_seek();
                    break;
                }
            }
        }

        // The source may just have been refused.
        if self.hold_rejection() {
            return;
        }

        // Try to query video dimensions synchronously if we don't have them yet.
        let (w, h) = self.video_size.get();
        if (w == 0 || h == 0)
            && let Ok(core) = self.core.try_lock()
        {
            let positive = |name| core.get_int(name).filter(|&n| n > 0);
            self.video_size.set((
                positive("width").unwrap_or(w),
                positive("height").unwrap_or(h),
            ));
        }

        // Render when mpv signals a new frame is available via the update
        // callback, paused or not: mpv shows where a seek lands while paused.
        // Since we use BLOCK=0 and never call report_swap(), rendering is a
        // non-blocking snapshot of the current audio-clock position — safe to call
        // at display refresh rate without causing fast-forward.
        //
        // `try_get`: this runs from the per-frame poll, and the component
        // that owns these signals may have been unmounted since the last
        // one — `poll_active_players` sweeps the registry, but an effect
        // flushed by the property updates above can unmount it mid-poll
        // (issue #141). Nothing to render for a torn-down player.
        let Some(state) = self.signals.state.try_get() else {
            return;
        };
        let should_render = matches!(
            state,
            PlaybackState::Playing | PlaybackState::Loading | PlaybackState::Paused
        );
        if should_render && self.render.borrow().take_update() {
            self.render_sw_frame();
        }
    }

    fn play(&self) {
        self.finished.set(false);
        if let Ok(core) = self.core.lock()
            && let Err(e) = core.set_flag("pause", false)
        {
            tracing::error!("mpv play error: {e}");
        }
    }

    fn pause(&self) {
        if let Ok(core) = self.core.lock()
            && let Err(e) = core.set_flag("pause", true)
        {
            tracing::error!("mpv pause error: {e}");
        }
    }

    fn seek(&self, seconds: f64) {
        self.start_seek(seconds);
    }

    fn set_volume(&self, vol: f32) {
        if let Ok(core) = self.core.lock() {
            let mpv_vol = (vol * 100.0) as i64;
            if let Err(e) = core.set_int("volume", mpv_vol) {
                tracing::error!("mpv set_volume error: {e}");
            }
        }
    }

    fn set_muted(&self, muted: bool) {
        if let Ok(core) = self.core.lock()
            && let Err(e) = core.set_flag("mute", muted)
        {
            tracing::error!("mpv set_muted error: {e}");
        }
    }

    fn set_source(&self, src: &str) {
        self.forget_seek();
        if self.untrusted.is_none() {
            if let Ok(core) = self.core.lock()
                && let Err(e) = core.command(&["loadfile", src])
            {
                tracing::error!("mpv loadfile error: {e}");
            }
            return;
        }
        // An untrusted player's only way to a file, which is checked before
        // mpv hears of it.
        if let Err(e) = open_regular_file(src).and_then(|file| self.load_untrusted(file)) {
            tracing::error!("rinch-video: {e}");
            self.reject(e.to_string());
        }
    }

    fn cleanup(&self) {
        // Signal the event thread to stop
        self.running.store(false, Ordering::Release);
        self.forget_seek();
        if let Ok(core) = self.core.lock() {
            let _ = core.command(&["stop"]);
        }
        if let Some(untrusted) = &self.untrusted {
            untrusted.stream.withdraw();
            untrusted.settled.set(true);
        }
        // The sink owns this player's render surface; dropping it unregisters
        // the surface and the last frame it holds (issue #363).
        self.frame_sink.borrow_mut().take();
        // Note: render context is freed in Drop
    }

    fn polling(&self) -> Polling {
        if self.seeking() {
            // Until the picture the seek lands on is rendered, paused or not.
            return Polling::Needed;
        }
        self.untrusted_polling()
    }

    fn set_frame_sink(&self, sink: crate::player::FrameSink) {
        *self.frame_sink.borrow_mut() = Some(sink);
    }
}

impl MpvPlayer {
    /// Apply one update from the event thread.
    fn apply(&self, update: MpvUpdate) {
        match update {
            // Perhaps from before the seek in progress.
            MpvUpdate::Position(_) if self.seeking() => {}
            MpvUpdate::Position(pos) => self.signals.position.set(pos),
            MpvUpdate::Duration(dur) => self.signals.duration.set(dur),
            MpvUpdate::Paused(paused) => {
                self.signals.playing.set(!paused);
                if paused {
                    self.signals.state.set(PlaybackState::Paused);
                } else {
                    self.signals.state.set(PlaybackState::Playing);
                }
            }
            MpvUpdate::Volume(vol) => self.signals.volume.set(vol),
            MpvUpdate::Muted(m) => self.signals.muted.set(m),
            // Perhaps from before the seek in progress; at its end mpv is
            // asked whether it is at the end.
            MpvUpdate::EofReached(_) if self.seeking() => {}
            MpvUpdate::EofReached(eof) => {
                if eof {
                    // With keep-open=yes, mpv pauses at the last frame and sets
                    // eof-reached=true instead of sending EndFile.
                    self.end();
                }
            }
            MpvUpdate::CacheDuration(secs) => {
                self.signals.buffered.set(secs);
            }
            MpvUpdate::PausedForCache(stalled) => {
                if stalled {
                    self.signals.state.set(PlaybackState::Loading);
                } else if self.signals.playing.try_get() == Some(true) {
                    // `try_get`, for the same reason as the render gate in
                    // `poll_updates`: a freed signal here would panic the poll
                    // loop rather than skip a torn-down player (issue #141).
                    self.signals.state.set(PlaybackState::Playing);
                }
            }
            MpvUpdate::FileLoaded {
                entry,
                video,
                cover,
            } => {
                if let Some(untrusted) = &self.untrusted {
                    if untrusted.entry.get() != Some(entry) {
                        return; // about a file played before this one
                    }
                    untrusted.loaded.set(true);
                    untrusted.undecoded.set(video.is_some() && !cover);
                }
                self.signals.state.set(if self.is_paused_untrusted() {
                    PlaybackState::Paused
                } else {
                    PlaybackState::Playing
                });
                if let Some((w, h)) = video.filter(|&(w, h)| w > 0 && h > 0)
                    && self.limits.check(w, h).is_none()
                {
                    self.refuse_size(
                        "current-tracks/video/demux-w",
                        "current-tracks/video/demux-h",
                    );
                }
            }
            MpvUpdate::PlaybackRestart { entry } => self.settle(entry),
            MpvUpdate::SeekDone { seek } => self.seek_done(seek),
            MpvUpdate::EndFile => self.end(),
            MpvUpdate::Error { reason, entry } => match &self.untrusted {
                None => {
                    self.forget_seek();
                    self.signals.state.set(PlaybackState::Error(reason));
                }
                // About a file played before this one.
                Some(untrusted) if untrusted.entry.get().is_some_and(|e| e != entry) => {}
                // Kept, where a trusted player's is overwritten by the next
                // change of `pause`.
                Some(_) => self.reject(reason),
            },
            // About the last file. What is missed of this one is asked for in
            // `poll_updates`.
            MpvUpdate::VideoWidth(_) | MpvUpdate::VideoHeight(_)
                if self.untrusted.as_ref().is_some_and(|u| !u.loaded.get()) => {}
            MpvUpdate::VideoWidth(w) => {
                if w > 0 {
                    self.video_size.set((w, self.video_size.get().1));
                }
            }
            MpvUpdate::VideoHeight(h) => {
                if h > 0 {
                    self.video_size.set((self.video_size.get().0, h));
                }
            }
        }
    }

    /// The end of the file was reached.
    fn end(&self) {
        if self
            .untrusted
            .as_ref()
            .is_some_and(|u| u.entry.get().is_some() && !u.loaded.get())
        {
            return; // of the file played before this one
        }
        self.forget_seek();
        self.signals.playing.set(false);
        self.signals.state.set(PlaybackState::Ended);
        self.finished.set(true);
        if let Some(untrusted) = &self.untrusted {
            untrusted.settled.set(true);
            self.refuse_undecoded();
        }
        // Active state derived from ACTIVE_PLAYERS list
    }

    /// Render the current video frame using the SW render API and deliver via the frame sink.
    ///
    /// IMPORTANT: mpv requires `mpv_render_context_render` to be called every time
    /// the update callback fires, otherwise it won't fire again. When video dimensions
    /// aren't known yet, we render into a small scratch buffer to advance mpv's state.
    fn render_sw_frame(&self) {
        // If dimensions aren't known yet, still call render into a scratch buffer
        // so mpv advances its internal state and keeps firing update callbacks.
        let (w, h) = self.video_size.get();
        if w == 0 || h == 0 {
            self.render_scratch();
            return;
        }

        // Checked before allocating: the size is the file's word.
        let Some(size) = self.limits.check(w, h) else {
            self.refuse_size("dwidth", "dheight");
            self.render_scratch();
            return;
        };
        let (w, h) = (size.width, size.height);

        let mut buf = self.render_buffer.borrow_mut();
        let more = size.bytes.saturating_sub(buf.len());
        if buf.try_reserve_exact(more).is_err() {
            drop(buf);
            tracing::error!("rinch-video: no memory for a {w}x{h} frame");
            self.reject(format!("no memory for a {w}x{h} frame"));
            self.render_scratch();
            return;
        }
        buf.resize(size.bytes, 0);

        self.render.borrow_mut().render(&mut buf, w, h);

        // Fix alpha channel: rgb0 format gives A=0, we need A=255 for opaque video
        for pixel in buf.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }

        // Deliver frame through the sink (RenderSurface compositing pipeline).
        let delivered = if let Some(sink) = self.frame_sink.borrow().as_ref() {
            sink(&buf, w, h);
            true
        } else {
            false
        };

        // Release `render_buffer` and `frame_sink` BEFORE announcing the frame.
        // An unbatched signal write flushes effects synchronously, and an
        // effect woken here may legitimately re-enter this player —
        // `play()` -> `register_active_player()` -> `set_frame_sink()` takes
        // `frame_sink.borrow_mut()`, which panics while the borrow above is
        // still live (the same re-entrancy `poll_active_players` already
        // documents).
        drop(buf);

        if delivered {
            // The one and only "a correctly-sized frame reached the
            // compositor" event in this crate — the `VideoViewport` waits on
            // it before letting paint cut a hole (issue #186). Runs on the
            // main thread (poll_updates), and a write to a signal freed by an
            // unmounted scope is a warn-once no-op, so this is safe either way.
            //
            // `set_if_changed`, not `set`: this runs once per decoded frame,
            // and a plain `set` notifies unconditionally — the viewport effect
            // would restyle the node at frame rate for a value that only ever
            // goes false→true.
            self.signals.has_frame.set_if_changed(true);
        }
    }

    /// Render into a small scratch buffer when dimensions aren't known yet.
    /// This ensures mpv's render pipeline advances and keeps firing callbacks.
    fn render_scratch(&self) {
        let (w, h) = (16u32, 16u32);
        let mut scratch = vec![0u8; w as usize * 4 * h as usize];
        self.render.borrow_mut().render(&mut scratch, w, h);
    }

    /// Create a core with `options` and no source. `before_init` is called on
    /// it after its options are set, before it is initialized.
    pub(super) fn new(
        lib: &'static Libmpv,
        options: &PlayerOptions,
        before_init: impl FnOnce(&Uninitialized),
    ) -> Result<Self, VideoError> {
        let core = Uninitialized::new(lib)?;
        if let Some(limits) = &options.untrusted {
            untrusted::lock_down(&core, limits)?;
        }
        before_init(&core);
        let mut core = core.initialize()?;

        // Explicitly set vo=libmpv so mpv routes frames through the render API
        core.set_str("vo", "libmpv")?;
        // Keep video open at end (don't destroy decode state)
        core.set_str("keep-open", "yes")?;
        // Enable video and audio tracks
        core.set_str("vid", "auto")?;
        core.set_str("aid", "auto")?;
        // Start paused if requested (must be set before loadfile)
        if options.paused {
            core.set_flag("pause", true)?;
        }
        // Don't set video-sync — we render on demand via the update callback flag.
        // Setting video-sync modes can cause blocking near end-of-file when mpv
        // tries to sync to a clock we don't control.

        let (limits, untrusted) = match &options.untrusted {
            None => {
                // Enable hardware decoding (VA-API, NVDEC, etc.)
                core.set_str("hwdec", "auto")?;
                (FrameLimits::NONE, None)
            }
            Some(limits) => {
                let stream = Arc::new(LocalStream::default());
                core.add_stream(Arc::clone(&stream))?;
                let source = UntrustedSource {
                    stream,
                    entry: Cell::default(),
                    loaded: Cell::default(),
                    undecoded: Cell::default(),
                    settled: Cell::new(true),
                    rejected: RefCell::default(),
                };
                (FrameLimits::untrusted(limits), Some(source))
            }
        };

        let core = Arc::new(Mutex::new(core));
        let render = RenderContext::new(&core)?;
        {
            let core = core.lock().unwrap_or_else(PoisonError::into_inner);
            // Log actual VO in use
            if let Some(vo) = core.get_str("vo") {
                tracing::info!("rinch-video: vo={vo}");
            }
            events::observe(&core)?;
        }

        let (update_tx, update_rx) = mpsc::channel();
        let running = Arc::new(AtomicBool::new(true));
        {
            let (core, running) = (Arc::clone(&core), Arc::clone(&running));
            std::thread::Builder::new()
                .name("rinch-video-mpv-events".to_string())
                .spawn(move || events::run(core, running, update_tx))
                .map_err(|e| VideoError::Thread(e.to_string()))?;
        }

        Ok(Self {
            render: RefCell::new(render),
            core,
            render_buffer: RefCell::new(Vec::new()),
            video_size: Cell::new((0, 0)),
            limits,
            untrusted,
            update_rx,
            signals: PlayerSignals::new(),
            running,
            finished: Cell::new(false),
            frame_sink: RefCell::new(None),
            seeks: Seeks::default(),
        })
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        // The event thread holds the core too: it lives until the thread sees
        // this. The render context, dropped with the fields, goes first.
        self.running.store(false, Ordering::Release);
    }
}

/// Create a new mpv-based video player with SW frame rendering.
///
/// Returns an error if libmpv is not available or initialization fails.
/// Hardware decoding is enabled via `--hwdec=auto`.
pub fn create_mpv_player(src: &str) -> Result<VideoPlayer, Box<dyn std::error::Error>> {
    Ok(create(src, &PlayerOptions::new())?)
}

/// Create a video player that starts paused (no autoplay).
pub fn create_mpv_player_paused(src: &str) -> Result<VideoPlayer, Box<dyn std::error::Error>> {
    Ok(create(src, &PlayerOptions::new().paused(true))?)
}

/// Create a player for `src` with the process's libmpv: in a decoder process
/// of its own if it is untrusted and isolated.
pub(crate) fn create(src: &str, options: &PlayerOptions) -> Result<VideoPlayer, VideoError> {
    if let Some(isolation) = options
        .untrusted
        .as_ref()
        .and_then(|u| u.isolation.as_ref())
    {
        #[cfg(target_os = "linux")]
        return super::isolated::create(src, options, isolation);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = isolation;
            return Err(VideoError::IsolationUnsupported);
        }
    }
    create_with(|| Ok(loader().get()?), src, options, |_| {})
}

/// [`create`], with the libmpv `lib` answers, asked for once the source is
/// known to be usable. `before_init` is as [`MpvPlayer::new`] has it.
pub(super) fn create_with(
    lib: impl FnOnce() -> Result<&'static Libmpv, VideoError>,
    src: &str,
    options: &PlayerOptions,
    before_init: impl FnOnce(&Uninitialized),
) -> Result<VideoPlayer, VideoError> {
    // An unusable source needs no player.
    let file = match &options.untrusted {
        Some(_) if !src.is_empty() => Some(open_regular_file(src)?),
        _ => None,
    };
    let backend = MpvPlayer::new(lib()?, options, before_init)?;

    // Load source if provided
    match file {
        Some(file) => backend.load_untrusted(file)?,
        None if !src.is_empty() => backend.set_source(src),
        None => {}
    }
    let signals = backend.signals.clone();
    Ok(start(Box::new(backend), signals, options.paused))
}

/// An untrusted player of `file`, already opened and checked: the decoder
/// process's.
#[cfg(target_os = "linux")]
pub(super) fn create_from_file(
    lib: &'static Libmpv,
    file: std::fs::File,
    options: &PlayerOptions,
    before_init: impl FnOnce(&Uninitialized),
) -> Result<VideoPlayer, VideoError> {
    let backend = MpvPlayer::new(lib, options, before_init)?;
    backend.load_untrusted(file)?;
    let signals = backend.signals.clone();
    Ok(start(Box::new(backend), signals, options.paused))
}

/// The player of `backend`, whose signals are `signals`, polled as a new
/// player is.
pub(super) fn start(
    backend: Box<dyn VideoPlayerBackend>,
    signals: PlayerSignals,
    paused: bool,
) -> VideoPlayer {
    let id = crate::player::NEXT_PLAYER_ID.fetch_add(1, Ordering::Relaxed);
    let player = VideoPlayer {
        id,
        inner: std::rc::Rc::new(RefCell::new(backend)),
        playing: signals.playing,
        position: signals.position,
        duration: signals.duration,
        volume: signals.volume,
        muted: signals.muted,
        buffered: signals.buffered,
        state: signals.state,
        has_frame: signals.has_frame,
        seeking: signals.seeking,
        frame_sink_installed: Default::default(),
    };

    if paused {
        // Don't register — play() will register when user starts playback.
        player.playing.set(false);
        player.state.set(PlaybackState::Paused);
        // Nor does an untrusted one wait for that to say its file is refused.
        crate::poll_as_needed(&player);
    } else {
        // Register as active so the event loop polls for updates.
        // mpv auto-plays on loadfile, so we need polling right away.
        crate::register_active_player(player.clone());
    }

    player
}
