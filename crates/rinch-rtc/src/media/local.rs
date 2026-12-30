//! Local tracks: what this app sends.

use super::*;

struct LocalEntry {
    kind: MediaKind,
    id: String,
    enabled: bool,
    ended: bool,
    on_ended: Option<Slot<()>>,
    /// An app-fed source's writer: told when the track ends.
    writer_ended: Option<Arc<AtomicBool>>,
}

thread_local! {
    static LOCALS: RefCell<HashMap<u64, LocalEntry>> = RefCell::new(HashMap::new());
}

impl Drop for LocalEntry {
    fn drop(&mut self) {
        // The last handle went, or the thread ended with the track open.
        if let Some(w) = &self.writer_ended {
            w.store(true, Ordering::Release);
        }
    }
}

pub(crate) struct LocalInner {
    key: u64,
}

impl Drop for LocalInner {
    fn drop(&mut self) {
        level::forget(level::Target::Local(self.key));
        backend::stop_local(self.key);
        // `try_with`: see `stop_local` (a track dropped during thread exit).
        let gone = LOCALS
            .try_with(|l| l.borrow_mut().remove(&self.key))
            .ok()
            .flatten();
        drop(gone);
    }
}

fn set_writer_ended(key: u64, flag: &Arc<AtomicBool>) {
    LOCALS.with(|l| {
        if let Some(e) = l.borrow_mut().get_mut(&key) {
            e.writer_ended = Some(flag.clone());
        }
    });
}

/// What a [`LocalTrack`] is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalStatus {
    /// Sending (or ready to, once added to a peer).
    Live,
    /// Web: the browser holds the source until the user interacts with the
    /// page (the autoplay policy). An `audio_source` made outside a click
    /// sends silence until then; the page's next click, tap or key press
    /// resumes it. Make sources from a click handler to never see this.
    WaitingForGesture,
    /// Stopped, or its device went away.
    Ended,
}

/// Something this app sends: a camera, a microphone, a screen, or an
/// app-fed source.
/// Cheap to clone; `!Send`. The device is released by [`stop`](Self::stop)
/// or when the last clone drops.
#[derive(Clone)]
pub struct LocalTrack {
    pub(super) inner: Rc<LocalInner>,
}

impl std::fmt::Debug for LocalTrack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalTrack")
            .field("kind", &self.kind())
            .field("id", &self.id())
            .finish()
    }
}

fn new_local(kind: MediaKind) -> LocalTrack {
    let key = next_id();
    LOCALS.with(|l| {
        l.borrow_mut().insert(
            key,
            LocalEntry {
                kind,
                id: format!(
                    "rinch-{}-{key}",
                    if kind == MediaKind::Audio {
                        "audio"
                    } else {
                        "video"
                    }
                ),
                enabled: true,
                ended: false,
                on_ended: None,
                writer_ended: None,
            },
        )
    });
    made_here(key);
    LocalTrack {
        inner: Rc::new(LocalInner { key }),
    }
}

/// What a device's call answers when a `shutdown()` ended it.
fn shut_error() -> MediaError {
    MediaError::Backend("rinch_rtc::shutdown() ended it".into())
}

/// `track` once its device has opened. Dropped with the track when a `shutdown()`
/// comes first: a device that opens after that is closed again.
async fn opened_unless_shut(
    track: LocalTrack,
    opened: impl Future<Output = Result<(), MediaError>>,
) -> Result<LocalTrack, MediaError> {
    or_shut(track.key(), opened)
        .await
        .unwrap_or_else(|| Err(shut_error()))?;
    Ok(track)
}

impl LocalTrack {
    pub(crate) fn key(&self) -> u64 {
        self.inner.key
    }

    /// The camera. On the web it asks the user's permission
    /// (`getUserMedia`); on desktop it is rinch-av's camera.
    pub fn camera(options: CameraOptions) -> impl Future<Output = Result<LocalTrack, MediaError>> {
        let track = new_local(MediaKind::Video);
        let opened = backend::open_camera(track.key(), options);
        opened_unless_shut(track, opened)
    }

    /// Share a screen or a window: the system's picker opens, and the track
    /// sends what the person picks, with [`ScreenOptions`]' screen-friendly
    /// settings (content hint 'detail').
    ///
    /// - **Desktop (Linux):** the XDG desktop portal's ScreenCast picker,
    ///   then PipeWire. Needs the `media-screen` feature; without it, and
    ///   on macOS and Windows for now, the result is `NotSupported`.
    ///   libpipewire is loaded when the first share opens, not linked: on a
    ///   machine without it the program still starts, and this is
    ///   `NotSupported` before any picker shows.
    /// - **Web:** `getDisplayMedia`, which a browser allows only from a
    ///   click or key press.
    ///
    /// The person dismissing the picker is `PermissionDenied`. When they
    /// stop sharing from the system's own controls (the desktop's "Stop
    /// sharing", the browser's bar), the track ends: `on_ended` fires and
    /// its senders send nothing more. The far side's track does not end by
    /// itself, as in a browser: stop the transceiver in `on_ended` and
    /// renegotiate (see the guide's "Screen share").
    ///
    /// [`can_share_screen`](Self::can_share_screen) says beforehand whether
    /// a picker can open, so an app can leave its "Share screen" button out.
    pub fn screen(options: ScreenOptions) -> impl Future<Output = Result<LocalTrack, MediaError>> {
        let track = new_local(MediaKind::Video);
        let opened = backend::open_screen(track.key(), options);
        opened_unless_shut(track, opened)
    }

    /// Whether [`screen`](Self::screen) can open a picker here, asked
    /// without opening one: `Ok`, or the `NotSupported` that `screen` would
    /// return first. Cheap after the first call.
    ///
    /// - **Desktop (Linux):** `media-screen` is on and libpipewire loads
    ///   (the first call loads it, and it is kept). Whether the desktop runs
    ///   a ScreenCast portal is not asked: a share can still fail there.
    /// - **Web:** the browser has `getDisplayMedia` (a secure context; most
    ///   phones' browsers have none).
    /// - **macOS and Windows:** not yet.
    pub fn can_share_screen() -> Result<(), MediaError> {
        backend::screen_availability()
    }

    /// The microphone. On the web it asks the user's permission; on desktop
    /// it is rinch-av's microphone.
    pub fn microphone(
        options: MicrophoneOptions,
    ) -> impl Future<Output = Result<LocalTrack, MediaError>> {
        let track = new_local(MediaKind::Audio);
        let opened = backend::open_microphone(track.key(), options);
        opened_unless_shut(track, opened)
    }

    /// A video track the app feeds: a game view, a test pattern, a
    /// processed camera. Push RGBA8 frames through the writer, from any
    /// thread.
    pub fn video_source(
        options: VideoSourceOptions,
    ) -> Result<(LocalTrack, VideoSourceWriter), MediaError> {
        let track = new_local(MediaKind::Video);
        let writer = VideoSourceWriter::new();
        set_writer_ended(track.key(), &writer.slot.ended);
        backend::open_video_source(track.key(), options, writer.clone())?;
        Ok((track, writer))
    }

    /// An audio track the app feeds: interleaved `f32` at the given rate
    /// and channel count.
    pub fn audio_source(
        options: AudioSourceOptions,
    ) -> Result<(LocalTrack, AudioSourceWriter), MediaError> {
        let track = new_local(MediaKind::Audio);
        let writer = AudioSourceWriter::new(options);
        set_writer_ended(track.key(), &writer.queue.ended);
        backend::open_audio_source(track.key(), options, writer.clone())?;
        Ok((track, writer))
    }

    pub fn kind(&self) -> MediaKind {
        LOCALS
            .with(|l| l.borrow().get(&self.key()).map(|e| e.kind))
            .unwrap_or(MediaKind::Video)
    }

    /// A stable id for this track (the sender's track id on the wire).
    pub fn id(&self) -> String {
        LOCALS
            .with(|l| l.borrow().get(&self.key()).map(|e| e.id.clone()))
            .unwrap_or_default()
    }

    /// `false`: video sends black frames and audio silence, and the far
    /// side sees `on_mute`. The device stays open. The browser's
    /// `track.enabled`.
    pub fn set_enabled(&self, enabled: bool) {
        let changed = LOCALS.with(|l| {
            l.borrow_mut()
                .get_mut(&self.key())
                .is_some_and(|e| !e.ended && std::mem::replace(&mut e.enabled, enabled) != enabled)
        });
        if changed {
            backend::set_local_enabled(self.key(), enabled);
        }
    }

    pub fn enabled(&self) -> bool {
        LOCALS
            .with(|l| l.borrow().get(&self.key()).map(|e| e.enabled))
            .unwrap_or(false)
    }

    /// Live, held by the browser until a gesture, or ended.
    pub fn status(&self) -> LocalStatus {
        if self.ended() {
            LocalStatus::Ended
        } else if backend::waiting_for_gesture(self.key()) {
            LocalStatus::WaitingForGesture
        } else {
            LocalStatus::Live
        }
    }

    /// Whether the track has ended (stopped, or its device went away).
    pub fn ended(&self) -> bool {
        !local_live(self.key())
    }

    /// End the track: the device is released, and every sender carrying it
    /// sends nothing more. `on_ended` fires. Once this returns, no frame or
    /// sample is taken from the track's source any more, nor encoded or
    /// sent; an app-fed source's writer already reports `is_ended()`.
    pub fn stop(&self) {
        backend::stop_local(self.key());
        local_ended(self.key());
    }

    /// Audio: `cb` gets the track's level about 20 times a second
    /// ([`LEVEL_INTERVAL_MS`]), measured from the samples the track sends,
    /// with voice activity ([`set_vad`](Self::set_vad)). Kept until the
    /// component that registered it unmounts or the track ends; measuring
    /// runs only while a callback is kept.
    pub fn on_level(&self, cb: impl FnMut(AudioLevel) + 'static) -> &Self {
        level::listen(level::Target::Local(self.key()), Box::new(cb));
        self
    }

    /// A microphone's echo cancellation, noise suppression and gain control
    /// (see [`AudioProcessing`]), changed mid-call. `NotSupported` for any
    /// other track: an [`audio_source`](Self::audio_source) is sent as the
    /// app gives it. On the web the browser may refuse a change
    /// (`applyConstraints`), which is the error.
    pub fn set_audio_processing(
        &self,
        processing: AudioProcessing,
    ) -> impl Future<Output = Result<(), MediaError>> + 'static {
        let set = or_shut(
            next_id(),
            backend::set_audio_processing(self.key(), processing),
        );
        async move { set.await.unwrap_or_else(|| Err(shut_error())) }
    }

    /// A microphone's processing as last asked for; `None` for any other
    /// track.
    pub fn audio_processing(&self) -> Option<AudioProcessing> {
        backend::audio_processing(self.key())
    }

    /// Audio: the voice-activity detector for [`on_level`](Self::on_level)
    /// (default [`VadOptions::default`]).
    pub fn set_vad(&self, vad: VadOptions) -> &Self {
        level::set_vad(level::Target::Local(self.key()), vad);
        self
    }

    /// The track ended: [`stop`](Self::stop), the device went away, or (a
    /// screen) the person stopped sharing.
    pub fn on_ended(&self, cb: impl FnMut() + 'static) -> &Self {
        let mut cb = cb;
        let slot = Slot::new(Box::new(move |()| cb()));
        let _old = LOCALS.with(|l| {
            l.borrow_mut()
                .get_mut(&self.key())
                .map(|e| e.on_ended.replace(slot))
        });
        self
    }
}

/// Local track `key`'s id (the sender's track id on the wire).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn local_id(key: u64) -> String {
    LOCALS
        .with(|l| l.borrow().get(&key).map(|e| e.id.clone()))
        .unwrap_or_else(|| format!("rinch-{key}"))
}

/// Whether local track `key` has a handle, has not ended and is not shut (a
/// device that opens for one that is not live is closed again).
pub(crate) fn local_live(key: u64) -> bool {
    !is_shut(key)
        && LOCALS
            .try_with(|l| l.borrow().get(&key).is_some_and(|e| !e.ended))
            .unwrap_or(false)
}

/// End this thread's tracks that are shut: their devices close.
pub(super) fn sweep_shut() {
    let keys: Vec<u64> = LOCALS
        .try_with(|l| {
            let l = l.borrow();
            let open = l.iter().filter(|(key, e)| !e.ended && is_shut(**key));
            open.map(|(key, _)| *key).collect()
        })
        .unwrap_or_default();
    for key in keys {
        backend::stop_local(key);
        local_ended(key);
    }
}

/// Mark a local track ended and fire its `on_ended`, once; not that of one that
/// is shut.
pub(crate) fn local_ended(key: u64) {
    level::forget(level::Target::Local(key));
    let slot = LOCALS.with(|l| {
        l.borrow_mut().get_mut(&key).and_then(|e| {
            if e.ended {
                None
            } else {
                e.ended = true;
                if let Some(w) = &e.writer_ended {
                    w.store(true, Ordering::Release);
                }
                e.on_ended.take()
            }
        })
    });
    if let Some(slot) = slot
        && !is_shut(key)
    {
        let back = registry::run_slot(slot, ());
        drop(back);
    }
}
