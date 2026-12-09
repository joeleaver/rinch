//! Fake devices for rinch-rtc's tests (`testing::fake_devices`): lists a
//! test edits, and outputs that pull from the mixer on a thread paced like
//! a device, so output choice and hot-plug are tested with no real device
//! listed or opened.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::host::{DeviceClass, Fill, Host, Lost, OpenError, Opened, set_host};
use crate::media::DeviceInfo;

struct OpenOutput {
    /// The device it resolved to (the default's id for `None`).
    device: String,
    alive: Arc<AtomicBool>,
    lost: Option<Lost>,
}

#[derive(Default)]
struct State {
    /// Per class, in order; the first output is the default.
    devices: Vec<(DeviceClass, DeviceInfo)>,
    open: Vec<OpenOutput>,
    /// What each output device has played (48 kHz stereo), by id.
    played: HashMap<String, Arc<Mutex<Vec<f32>>>>,
    /// Every open asked for, as "default" or the id.
    opens: Vec<String>,
}

/// Fake devices, installed in place of rinch-av by
/// [`testing::fake_devices`](super::testing::fake_devices) until the next
/// `fake_devices` or [`testing::reset_devices`](super::testing::reset_devices).
#[derive(Clone)]
pub struct FakeDevices {
    state: Arc<Mutex<State>>,
}

struct FakeHost(Arc<Mutex<State>>);

impl FakeDevices {
    pub(super) fn install() -> Self {
        let state: Arc<Mutex<State>> = Arc::default();
        set_host(Some(Arc::new(FakeHost(state.clone()))));
        Self { state }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(&self, class: DeviceClass, id: &str) {
        self.lock().devices.push((
            class,
            DeviceInfo {
                id: id.into(),
                name: format!("Fake {id}"),
            },
        ));
    }

    /// Plug in an output (the first one plugged in is the default).
    pub fn add_audio_output(&self, id: &str) {
        self.add(DeviceClass::AudioOutput, id);
    }

    pub fn add_audio_input(&self, id: &str) {
        self.add(DeviceClass::AudioInput, id);
    }

    pub fn add_camera(&self, id: &str) {
        self.add(DeviceClass::Video, id);
    }

    /// Unplug device `id`: it leaves the lists, and an output open on it
    /// reports its device lost (from this thread, as cpal does from its
    /// own) and plays nothing more.
    pub fn remove(&self, id: &str) {
        let lost: Vec<Lost> = {
            let mut s = self.lock();
            s.devices.retain(|(_, d)| d.id != id);
            s.open
                .iter_mut()
                .filter(|o| o.device == id && o.alive.load(Ordering::Acquire))
                .filter_map(|o| {
                    o.alive.store(false, Ordering::Release);
                    o.lost.take()
                })
                .collect()
        };
        for mut l in lost {
            l();
        }
    }

    /// The samples output `id` has played so far (48 kHz stereo).
    pub fn played(&self, id: &str) -> Vec<f32> {
        let b = self.lock().played.get(id).cloned();
        b.map(|b| b.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .unwrap_or_default()
    }

    /// Every output open asked for so far: "default" or the device id.
    pub fn opens(&self) -> Vec<String> {
        self.lock().opens.clone()
    }

    /// How many outputs are open now.
    pub fn open_outputs(&self) -> usize {
        self.lock()
            .open
            .iter()
            .filter(|o| o.alive.load(Ordering::Acquire))
            .count()
    }
}

/// Keeps a fake output open; dropping it closes it.
struct Keep(Arc<AtomicBool>);

impl Drop for Keep {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Host for FakeHost {
    fn devices(&self, class: DeviceClass) -> Vec<DeviceInfo> {
        let s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.devices
            .iter()
            .filter(|(c, _)| *c == class)
            .map(|(_, d)| d.clone())
            .collect()
    }

    fn open_output(
        &self,
        device: Option<&str>,
        mut fill: Fill,
        lost: Lost,
    ) -> Result<Opened, OpenError> {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.opens.push(device.unwrap_or("default").to_owned());
        let outputs = s
            .devices
            .iter()
            .filter(|(c, _)| *c == DeviceClass::AudioOutput);
        let id = match device {
            Some(d) => outputs
                .map(|(_, x)| x.id.clone())
                .find(|x| x == d)
                .ok_or_else(|| OpenError::NotFound(d.to_owned()))?,
            None => outputs
                .map(|(_, x)| x.id.clone())
                .next()
                .ok_or_else(|| OpenError::NotFound("no default output".into()))?,
        };
        let alive = Arc::new(AtomicBool::new(true));
        let played = s.played.entry(id.clone()).or_default().clone();
        s.open.push(OpenOutput {
            device: id,
            alive: alive.clone(),
            lost: Some(lost),
        });
        let a = alive.clone();
        std::thread::spawn(move || {
            // 20 ms buffers, paced to the clock like a device.
            let mut buf = vec![0f32; 960 * 2];
            let start = Instant::now();
            let mut k = 0u32;
            while a.load(Ordering::Acquire) {
                k += 1;
                let due = start + Duration::from_millis(20) * k;
                if let Some(d) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(d);
                }
                if !a.load(Ordering::Acquire) {
                    return;
                }
                fill(&mut buf);
                played
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend_from_slice(&buf);
            }
        });
        Ok(Opened {
            rate: 48_000,
            channels: 2,
            _keep: Box::new(Keep(alive)),
        })
    }
}
