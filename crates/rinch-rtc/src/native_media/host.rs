//! The seam between the call's media and the system's devices.
//!
//! Playback, the microphone, the camera and the device watcher reach
//! devices only through [`Host`]:
//! rinch-av (cpal, nokhwa) in an app, or a fake in rinch-rtc's tests
//! ([`testing::FakeDevices`](super::testing::FakeDevices)), so a test can
//! plug and unplug devices, and capture a synthetic camera, without any real
//! device being listed or opened.

use std::any::Any;
use std::sync::{Arc, RwLock};

use crate::media::DeviceInfo;

/// Which list a device is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum DeviceClass {
    AudioInput,
    AudioOutput,
    Video,
}

/// Why an output did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OpenError {
    /// No such device (any more).
    NotFound(String),
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::NotFound(m) => write!(f, "device not found: {m}"),
            OpenError::Other(m) => f.write_str(m),
        }
    }
}

/// Fills a buffer of interleaved device samples (audio thread).
pub(crate) type Fill = Box<dyn FnMut(&mut [f32]) + Send>;
/// Takes a block of interleaved input samples (audio thread).
pub(crate) type Data = Box<dyn FnMut(&[f32]) + Send>;
/// Called once if the device goes away under the stream (any thread).
pub(crate) type Lost = Box<dyn FnMut() + Send>;
/// Takes each camera frame, decoded to RGBA (the capture's thread).
pub(crate) type OnFrame = Box<dyn FnMut(rinch_av::camera::VideoFrame) + Send>;

/// An open output or input: its real format, and what keeps it open
/// (dropped to close; a cpal stream, which is `!Send`, so it stays on
/// the thread that opened it).
pub(crate) struct Opened {
    pub(crate) rate: u32,
    pub(crate) channels: u16,
    // A drop guard: held, never read.
    pub(crate) _keep: Box<dyn Any>,
}

pub(crate) trait Host: Send + Sync {
    fn devices(&self, class: DeviceClass) -> Vec<DeviceInfo>;
    /// Open `device` (`None`: the default) at 48 kHz stereo, or the
    /// nearest it runs. `fill` may be called before this returns.
    fn open_output(
        &self,
        device: Option<&str>,
        fill: Fill,
        lost: Lost,
    ) -> Result<Opened, OpenError>;
    /// Open input `device` (`None`: the default) at 48 kHz mono, or the
    /// nearest it runs; `data` gets its samples in the format `Opened`
    /// reports.
    fn open_input(&self, device: Option<&str>, data: Data, lost: Lost)
    -> Result<Opened, OpenError>;
    /// Open camera `device` (`None`: the default) near `config`; frames go
    /// to `on_frame` until the returned guard drops.
    fn open_camera(
        &self,
        device: Option<&str>,
        config: rinch_av::camera::CameraConfig,
        on_frame: OnFrame,
    ) -> Result<Box<dyn Any>, rinch_av::AvError>;
}

fn av_open_error(e: rinch_av::AvError) -> OpenError {
    match e {
        rinch_av::AvError::DeviceNotFound(m) => OpenError::NotFound(m),
        e => OpenError::Other(e.to_string()),
    }
}

/// rinch-av: the real devices.
struct RinchAv;

impl Host for RinchAv {
    fn devices(&self, class: DeviceClass) -> Vec<DeviceInfo> {
        let list = match class {
            DeviceClass::Video => rinch_av::camera::camera_devices(),
            DeviceClass::AudioInput => rinch_av::audio::audio_input_devices(),
            DeviceClass::AudioOutput => rinch_av::audio::audio_output_devices(),
        };
        list.unwrap_or_default()
            .into_iter()
            .map(|d| DeviceInfo {
                id: d.id.0,
                name: d.name,
                is_default: d.is_default,
            })
            .collect()
    }

    fn open_camera(
        &self,
        device: Option<&str>,
        config: rinch_av::camera::CameraConfig,
        on_frame: OnFrame,
    ) -> Result<Box<dyn Any>, rinch_av::AvError> {
        use rinch_av::camera::{open_camera, open_camera_on};
        let capture = match device {
            Some(d) => open_camera_on(&rinch_av::DeviceId(d.to_owned()), config, on_frame),
            None => open_camera(config, on_frame),
        }?;
        Ok(Box::new(capture))
    }

    fn open_output(
        &self,
        device: Option<&str>,
        fill: Fill,
        lost: Lost,
    ) -> Result<Opened, OpenError> {
        use rinch_av::audio::{AudioOutputConfig, open_audio_output, open_audio_output_on};
        let config = AudioOutputConfig::default();
        let stream = match device {
            Some(d) => open_audio_output_on(&rinch_av::DeviceId(d.to_owned()), config, fill),
            None => open_audio_output(config, fill),
        }
        .map_err(av_open_error)?;
        stream.on_device_lost(lost);
        Ok(Opened {
            rate: stream.config().sample_rate,
            channels: stream.config().channels,
            _keep: Box::new(stream),
        })
    }

    fn open_input(
        &self,
        device: Option<&str>,
        data: Data,
        lost: Lost,
    ) -> Result<Opened, OpenError> {
        use rinch_av::audio::{AudioInputConfig, open_audio_input, open_audio_input_on};
        let config = AudioInputConfig {
            sample_rate: 48_000,
            channels: 1,
            buffer_size: 0,
        };
        let stream = match device {
            Some(d) => open_audio_input_on(&rinch_av::DeviceId(d.to_owned()), config, data),
            None => open_audio_input(config, data),
        }
        .map_err(av_open_error)?;
        stream.on_device_lost(lost);
        Ok(Opened {
            rate: stream.config().sample_rate,
            channels: stream.config().channels,
            _keep: Box::new(stream),
        })
    }
}

static HOST: RwLock<Option<Arc<dyn Host>>> = RwLock::new(None);

/// The devices in use: rinch-av unless a test installed a fake.
pub(crate) fn host() -> Arc<dyn Host> {
    let h = HOST.read().unwrap_or_else(|e| e.into_inner());
    match h.as_ref() {
        Some(h) => h.clone(),
        None => Arc::new(RinchAv),
    }
}

/// Bumped by each [`set_host`]: a device list taken from one host is not
/// compared with another's (the watcher takes a new baseline).
static HOST_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Test hook: use `h` (or rinch-av again, with `None`).
pub(crate) fn set_host(h: Option<Arc<dyn Host>>) {
    let mut w = HOST.write().unwrap_or_else(|e| e.into_inner());
    *w = h;
    HOST_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

/// Which host [`host`] returns now (see `HOST_GEN`).
pub(super) fn host_gen() -> u64 {
    HOST_GEN.load(std::sync::atomic::Ordering::Acquire)
}
