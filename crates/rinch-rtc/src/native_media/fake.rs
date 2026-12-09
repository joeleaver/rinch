//! Fake devices for rinch-rtc's tests (`testing::fake_devices`): lists a
//! test edits, outputs that pull from the mixer on a thread paced like a
//! device, and inputs that capture a test's signal and, optionally, the
//! echo of an output (a speaker the microphone hears). Output choice,
//! hot-plug and the microphone's voice processing are tested with no real
//! device listed or opened.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::host::{Data, DeviceClass, Fill, Host, Lost, OpenError, Opened, set_host};
use crate::media::DeviceInfo;

/// What a fake input captures each 10 ms (48 kHz mono): a test's signal,
/// plus an output's echo.
type Signal = Box<dyn FnMut(&mut [f32]) + Send>;

#[derive(Default)]
struct Feed {
    signal: Option<Signal>,
    /// (output id, delay in frames, gain), and a count of changes, so an
    /// open input starts the echo afresh.
    echo: Option<(String, usize, f32)>,
    echo_gen: u64,
}

/// An open output or input.
struct OpenStream {
    /// The device it resolved to (the default's id for `None`).
    device: String,
    alive: Arc<AtomicBool>,
    lost: Option<Lost>,
}

#[derive(Default)]
struct State {
    /// Per class, in order; the first output is the default.
    devices: Vec<(DeviceClass, DeviceInfo)>,
    open: Vec<OpenStream>,
    inputs: Vec<OpenStream>,
    /// Per input id: what it captures.
    feeds: HashMap<String, Arc<Mutex<Feed>>>,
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
            let State { open, inputs, .. } = &mut *s;
            open.iter_mut()
                .chain(inputs.iter_mut())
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

    fn feed(&self, id: &str) -> Arc<Mutex<Feed>> {
        self.lock().feeds.entry(id.to_owned()).or_default().clone()
    }

    /// What input `id` captures from now on: `signal` fills each 10 ms of
    /// 48 kHz mono (silence until one is set).
    pub fn set_input_signal(&self, id: &str, signal: impl FnMut(&mut [f32]) + Send + 'static) {
        self.feed(id)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .signal = Some(Box::new(signal));
    }

    /// Input `id` also hears output `output`: what it plays from now on,
    /// `delay` later, scaled by `gain` (a speaker in the room). `None`
    /// stops it.
    pub fn set_echo(&self, id: &str, echo: Option<(&str, Duration, f32)>) {
        let feed = self.feed(id);
        let mut f = feed.lock().unwrap_or_else(|e| e.into_inner());
        f.echo = echo.map(|(o, d, g)| (o.to_owned(), (d.as_secs_f64() * 48_000.0) as usize, g));
        f.echo_gen += 1;
    }

    /// How many inputs are open now.
    pub fn open_inputs(&self) -> usize {
        self.lock()
            .inputs
            .iter()
            .filter(|o| o.alive.load(Ordering::Acquire))
            .count()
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
        s.open.push(OpenStream {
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

    fn open_input(
        &self,
        device: Option<&str>,
        mut data: Data,
        lost: Lost,
    ) -> Result<Opened, OpenError> {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut inputs = s
            .devices
            .iter()
            .filter(|(c, _)| *c == DeviceClass::AudioInput)
            .map(|(_, x)| x.id.clone());
        let id = match device {
            Some(d) => inputs
                .find(|x| x == d)
                .ok_or_else(|| OpenError::NotFound(d.to_owned()))?,
            None => inputs
                .next()
                .ok_or_else(|| OpenError::NotFound("no default input".into()))?,
        };
        let alive = Arc::new(AtomicBool::new(true));
        let feed = s.feeds.entry(id.clone()).or_default().clone();
        s.inputs.push(OpenStream {
            device: id,
            alive: alive.clone(),
            lost: Some(lost),
        });
        let state = self.0.clone();
        let a = alive.clone();
        std::thread::spawn(move || {
            let mut buf = vec![0f32; 480];
            // The echo: where in the output's samples it has read to, and
            // the delay line.
            let mut seen = u64::MAX;
            let mut cursor: Option<usize> = None;
            let mut line: VecDeque<f32> = VecDeque::new();
            let start = Instant::now();
            let mut k = 0u32;
            while a.load(Ordering::Acquire) {
                k += 1;
                let due = start + Duration::from_millis(10) * k;
                if let Some(d) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(d);
                }
                buf.fill(0.0);
                let echo = {
                    let mut f = feed.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(sig) = &mut f.signal {
                        sig(&mut buf);
                    }
                    if f.echo_gen != seen {
                        seen = f.echo_gen;
                        cursor = None;
                        line.clear();
                        if let Some((_, delay, _)) = &f.echo {
                            line.resize(*delay, 0.0);
                        }
                    }
                    f.echo.clone()
                };
                if let Some((output, _, gain)) = echo {
                    let played = state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .played
                        .entry(output)
                        .or_default()
                        .clone();
                    let p = played.lock().unwrap_or_else(|e| e.into_inner());
                    let from = *cursor.get_or_insert(p.len());
                    line.extend(
                        p[from..]
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|[l, r]| (l + r) * 0.5),
                    );
                    cursor = Some(from + (p.len() - from) / 2 * 2);
                    drop(p);
                    for x in buf.iter_mut() {
                        *x += line.pop_front().unwrap_or(0.0) * gain;
                    }
                }
                if !a.load(Ordering::Acquire) {
                    return;
                }
                data(&buf);
            }
        });
        Ok(Opened {
            rate: 48_000,
            channels: 1,
            _keep: Box::new(Keep(alive)),
        })
    }
}
