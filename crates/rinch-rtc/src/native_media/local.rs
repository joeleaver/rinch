//! Local tracks on the thread that opened them: the devices they hold open, opening
//! cameras, microphones and app-fed sources, and stopping them.

use super::*;

/// A device a local track holds open (on that thread only: a cpal stream is
/// not `Send` everywhere).
pub(super) enum Capture {
    /// The open camera (a drop guard, from `host::Host::open_camera`).
    Camera(#[allow(dead_code)] Box<dyn std::any::Any>),
    /// The open input (a drop guard, from `host::Host::open_input`).
    Microphone(#[allow(dead_code)] Box<dyn std::any::Any>),
    /// A screen share's capture (a drop guard, from `screen::ScreenHost`).
    Screen(#[allow(dead_code)] Box<dyn std::any::Any + Send>),
}

/// The thread's open tracks. Dropped at its end, with the tracks still open
/// there (a handle leaked, or dropped after this table): their pumps end too.
#[derive(Default)]
struct Sources(HashMap<u64, Arc<LocalSource>>);

impl Drop for Sources {
    fn drop(&mut self) {
        for s in self.0.values() {
            s.end();
        }
    }
}

thread_local! {
    static LOCALS: RefCell<Sources> = RefCell::default();
    pub(super) static CAPTURES: RefCell<HashMap<u64, Capture>> = RefCell::new(HashMap::new());
}

/// `None` too for a track that is shut.
pub(crate) fn local_source(key: u64) -> Option<Arc<LocalSource>> {
    if is_shut(key) {
        return None;
    }
    // `try_with`: reached from a `LocalTrack` dropped during thread exit
    // (`level::forget`), when the table may be gone.
    LOCALS
        .try_with(|l| l.borrow().0.get(&key).cloned())
        .ok()
        .flatten()
}

pub(super) fn start_local(key: u64, source: Arc<LocalSource>) -> Result<(), MediaError> {
    let s = source.clone();
    std::thread::Builder::new()
        .name(format!("rinch-rtc-enc-{key}"))
        .spawn(move || match s.kind {
            MediaKind::Video => video_pump(s),
            MediaKind::Audio => audio_pump(s),
        })
        .map_err(|e| MediaError::Backend(format!("encoder thread: {e}")))?;
    LOCALS.with(|l| l.borrow_mut().0.insert(key, source));
    Ok(())
}

fn av_error(e: rinch_av::AvError) -> MediaError {
    match e {
        rinch_av::AvError::DeviceNotFound(m) => MediaError::DeviceNotFound(m),
        rinch_av::AvError::PermissionDenied => MediaError::PermissionDenied,
        rinch_av::AvError::DeviceInUse => MediaError::DeviceInUse,
        rinch_av::AvError::FormatUnsupported(m) => MediaError::NotSupported(m),
        other => MediaError::Backend(other.to_string()),
    }
}

pub(crate) fn open_camera(
    key: u64,
    o: CameraOptions,
) -> impl std::future::Future<Output = Result<(), MediaError>> + 'static {
    let opened = (|| {
        let writer = VideoSourceWriter::new();
        let slot = writer.slot.clone();
        let config = rinch_av::camera::CameraConfig {
            width: o.width,
            height: o.height,
            fps: o.fps,
            ..Default::default()
        };
        let on_frame = move |f: rinch_av::camera::VideoFrame| {
            writer.push_rgba(&f.data, f.width, f.height);
        };
        let capture = host::host()
            .open_camera(o.device.as_deref(), config, Box::new(on_frame))
            .map_err(av_error)?;
        start_local(
            key,
            LocalSource::new(MediaKind::Video, key, Some(slot), o.fps, None),
        )?;
        CAPTURES.with(|c| c.borrow_mut().insert(key, Capture::Camera(capture)));
        Ok(())
    })();
    std::future::ready(opened)
}

pub(crate) fn open_microphone(
    key: u64,
    o: MicrophoneOptions,
) -> impl std::future::Future<Output = Result<(), MediaError>> + 'static {
    let opened = (|| {
        // The queue takes the device's real format, which is known only
        // once it is open: fill a provisional one, then swap.
        let queue: Arc<Mutex<Option<Arc<AudioQueue>>>> = Arc::default();
        let q2 = queue.clone();
        let on_data = Box::new(move |samples: &[f32]| {
            if let Ok(q) = q2.lock()
                && let Some(q) = q.as_ref()
            {
                push_queue(q, samples);
            }
        });
        // Unplugged mid-call: the track ends, as a browser's does.
        let home = Home::current();
        let lost = Box::new(move || {
            home.run(move || {
                stop_local(key);
                media::local_ended(key);
            })
        });
        let stream = host::host()
            .open_input(o.device.as_deref(), on_data, lost)
            .map_err(|e| match e {
                host::OpenError::NotFound(m) => MediaError::DeviceNotFound(m),
                host::OpenError::Other(m) => MediaError::Backend(m),
            })?;
        let w = AudioSourceWriter::new(AudioSourceOptions {
            sample_rate: stream.rate,
            channels: stream.channels,
        });
        if let Ok(mut q) = queue.lock() {
            *q = Some(w.queue.clone());
        }
        let source = LocalSource::new(MediaKind::Audio, key, None, 50, Some(w.queue.clone()));
        let _ = source.processing.set(apm::Switch::new(o.processing));
        start_local(key, source)?;
        CAPTURES.with(|c| {
            c.borrow_mut()
                .insert(key, Capture::Microphone(stream._keep))
        });
        Ok(())
    })();
    std::future::ready(opened)
}

/// A microphone's processing switches (#3204); `NotSupported` for any
/// other track.
pub(crate) fn set_audio_processing(
    key: u64,
    p: media::AudioProcessing,
) -> impl std::future::Future<Output = Result<(), MediaError>> + 'static {
    std::future::ready(
        match local_source(key).as_ref().and_then(|s| s.processing.get()) {
            Some(switch) => {
                switch.set(p);
                Ok(())
            }
            None => Err(MediaError::NotSupported(
                "audio processing is for microphone tracks".into(),
            )),
        },
    )
}

pub(crate) fn audio_processing(key: u64) -> Option<media::AudioProcessing> {
    local_source(key)?.processing.get().map(|s| s.get())
}

fn push_queue(q: &AudioQueue, samples: &[f32]) {
    let cap = q.sample_rate as usize * q.channels as usize;
    if let Ok(mut d) = q.samples.lock() {
        d.extend(samples.iter().copied());
        while d.len() > cap {
            d.pop_front();
        }
    }
}

pub(crate) fn open_video_source(
    key: u64,
    o: VideoSourceOptions,
    w: VideoSourceWriter,
) -> Result<(), MediaError> {
    start_local(
        key,
        LocalSource::new(MediaKind::Video, key, Some(w.slot.clone()), o.fps, None),
    )
}

pub(crate) fn open_audio_source(
    key: u64,
    _o: AudioSourceOptions,
    w: AudioSourceWriter,
) -> Result<(), MediaError> {
    start_local(
        key,
        LocalSource::new(MediaKind::Audio, key, None, 50, Some(w.queue.clone())),
    )
}

pub(crate) fn waiting_for_gesture(_key: u64) -> bool {
    false
}

pub(crate) fn set_local_enabled(key: u64, enabled: bool) {
    if let Some(s) = local_source(key) {
        s.enabled.store(enabled, Ordering::Release);
        s.request_keyframe();
    }
}

pub(crate) fn stop_local(key: u64) {
    // `try_with`: a track dropped while the thread's locals are torn down
    // (held in a signal at exit) finds these tables gone, and has nothing
    // left to stop. `with` panicked there, which aborts the process.
    let gone = LOCALS
        .try_with(|l| l.borrow_mut().0.remove(&key))
        .ok()
        .flatten();
    if let Some(s) = gone {
        // Synchronous with the pump: it takes and sends nothing after this.
        s.stop();
    }
    let capture = CAPTURES
        .try_with(|c| c.borrow_mut().remove(&key))
        .ok()
        .flatten();
    drop(capture);
}
