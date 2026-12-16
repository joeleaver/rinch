//! The AV section's store and the camera slot it holds while the camera is open.

use rinch::prelude::*;
use rinch_av::DeviceInfo;
use rinch_av::audio::{audio_input_devices, audio_output_devices};
use rinch_av::camera::{CameraCapture, camera_devices};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The camera while it is open. `generation` moves on at every start and
/// stop, so a capture that finishes opening after a stop (or after a newer
/// start) is dropped, which closes it.
#[derive(Clone, Default)]
pub(super) struct CameraSlot {
    pub(super) held: Arc<Mutex<Option<CameraCapture>>>,
    pub(super) generation: Arc<AtomicU64>,
}

impl CameraSlot {
    pub(super) fn close(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let capture = self.held.lock().unwrap().take();
        drop(capture);
    }
}

/// State for the AV section.
#[derive(Clone)]
pub struct AvSectionState {
    // Toggles
    pub mic_muted: Signal<bool>,

    // Audio level (0.0 - 1.0) — updated from atomic on each frame
    pub audio_level: Signal<f32>,

    // Mic test state
    pub mic_test_recording: Signal<bool>,
    pub mic_test_playing: Signal<bool>,
    pub mic_test_has_clip: Signal<bool>,

    // Settings modals
    pub audio_settings_open: Signal<bool>,
    pub video_settings_open: Signal<bool>,

    // Device lists (populated from real hardware)
    pub mic_devices: Signal<Vec<DeviceInfo>>,
    pub speaker_devices: Signal<Vec<DeviceInfo>>,
    pub camera_devices: Signal<Vec<DeviceInfo>>,

    // Selected device names
    pub selected_mic: Signal<String>,
    pub selected_speaker: Signal<String>,
    pub selected_camera: Signal<String>,

    // Error message for device failures
    pub error_msg: Signal<String>,
}

pub fn init_av_state() {
    // Enumerate real devices. Listing opens nothing.
    init_av_state_with(
        audio_input_devices().unwrap_or_default(),
        audio_output_devices().unwrap_or_default(),
        camera_devices().unwrap_or_default(),
    );
}

/// [`init_av_state`] with the device lists given (tests list none).
pub fn init_av_state_with(
    mics: Vec<DeviceInfo>,
    speakers: Vec<DeviceInfo>,
    cameras: Vec<DeviceInfo>,
) {
    // Deduplicate devices by name (nokhwa/cpal can return the same device multiple times)
    fn dedup_devices(devices: Vec<DeviceInfo>) -> Vec<DeviceInfo> {
        let mut seen = std::collections::HashSet::new();
        devices
            .into_iter()
            .filter(|d| seen.insert(d.name.clone()))
            .collect()
    }

    let mics = dedup_devices(mics);
    let speakers = dedup_devices(speakers);
    let cameras = dedup_devices(cameras);

    // Extract default names before moving vecs into signals
    let default_mic_name = mics
        .iter()
        .find(|d| d.is_default)
        .or(mics.first())
        .map(|d| d.name.clone())
        .unwrap_or_default();
    let default_speaker_name = speakers
        .iter()
        .find(|d| d.is_default)
        .or(speakers.first())
        .map(|d| d.name.clone())
        .unwrap_or_default();
    let default_camera_name = cameras
        .iter()
        .find(|d| d.is_default)
        .or(cameras.first())
        .map(|d| d.name.clone())
        .unwrap_or_default();

    create_store(AvSectionState {
        mic_muted: Signal::new(false),
        audio_level: Signal::new(0.0),
        mic_test_recording: Signal::new(false),
        mic_test_playing: Signal::new(false),
        mic_test_has_clip: Signal::new(false),
        audio_settings_open: Signal::new(false),
        video_settings_open: Signal::new(false),
        mic_devices: Signal::new(mics),
        speaker_devices: Signal::new(speakers),
        camera_devices: Signal::new(cameras),
        selected_mic: Signal::new(default_mic_name),
        selected_speaker: Signal::new(default_speaker_name),
        selected_camera: Signal::new(default_camera_name),
        error_msg: Signal::new(String::new()),
    });
}
