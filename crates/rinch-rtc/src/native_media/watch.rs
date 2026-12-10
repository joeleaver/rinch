//! The device watcher (#3206): lists microphones, cameras and outputs
//! every `POLL_MS` on its own thread while anything needs it, and tells the
//! main thread when a list changed: a device came or went, or the system's
//! default moved (a browser fires `devicechange` for both).
//!
//! cpal and nokhwa have no hot-plug notification that covers every system
//! (cpal reports only a stream's own device going away), so this polls.
//! Listing opens no device.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use super::host::{DeviceClass, host, host_gen};
use crate::media::DeviceInfo;

/// How often the lists are read (a test shortens it).
pub(super) static POLL_MS: AtomicU64 = AtomicU64::new(2000);
/// Something wants the watcher.
static WANTED: AtomicBool = AtomicBool::new(false);
/// The thread is running.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Every list, as ids (names may change with no device coming or going),
/// and each kind's default.
#[derive(Clone, PartialEq, Eq, Default)]
struct Snapshot {
    inputs: Vec<String>,
    video: Vec<String>,
    outputs: Vec<DeviceInfo>,
    /// The default's id per kind (inputs, video, outputs).
    defaults: [Option<String>; 3],
}

fn snapshot() -> Snapshot {
    let h = host();
    let default = |list: &[DeviceInfo]| list.iter().find(|d| d.is_default).map(|d| d.id.clone());
    let ids = |list: Vec<DeviceInfo>| {
        let mut v: Vec<String> = list.into_iter().map(|d| d.id).collect();
        v.sort();
        v
    };
    let inputs = h.devices(DeviceClass::AudioInput);
    let video = h.devices(DeviceClass::Video);
    let mut outputs = h.devices(DeviceClass::AudioOutput);
    outputs.sort_by(|a, b| a.id.cmp(&b.id));
    Snapshot {
        defaults: [default(&inputs), default(&video), default(&outputs)],
        inputs: ids(inputs),
        video: ids(video),
        outputs,
    }
}

impl Snapshot {
    fn same_devices(&self, other: &Snapshot) -> bool {
        self.inputs == other.inputs
            && self.video == other.video
            && self.defaults == other.defaults
            && self
                .outputs
                .iter()
                .map(|d| &d.id)
                .eq(other.outputs.iter().map(|d| &d.id))
    }
}

/// `media`'s `watch_devices`: start the watcher, or let it stop at its
/// next look.
pub(crate) fn watch_devices(on: bool) {
    WANTED.store(on, Ordering::Release);
    if on && !RUNNING.swap(true, Ordering::AcqRel) {
        let spawned = std::thread::Builder::new()
            .name("rinch-rtc-devices".into())
            .spawn(run);
        if let Err(e) = spawned {
            RUNNING.store(false, Ordering::Release);
            tracing::warn!("rinch-rtc: no device watcher ({e}); device changes go unseen");
        }
    }
}

fn run() {
    let mut last_gen = host_gen();
    let mut last = snapshot();
    baseline(&last, last_gen);
    loop {
        std::thread::sleep(Duration::from_millis(POLL_MS.load(Ordering::Relaxed)));
        if !WANTED.load(Ordering::Acquire) {
            BASELINE.store(NONE, Ordering::Release);
            RUNNING.store(false, Ordering::Release);
            // Wanted again between the look and the store: carry on, unless
            // that call already started another thread.
            if WANTED.load(Ordering::Acquire) && !RUNNING.swap(true, Ordering::AcqRel) {
                continue;
            }
            return;
        }
        let g = host_gen();
        let now = snapshot();
        if g != last_gen {
            // Another host (a test's fakes): its lists are the new
            // baseline, not a change.
            (last, last_gen) = (now, g);
            baseline(&last, g);
            continue;
        }
        if !now.same_devices(&last) {
            let outputs = now.outputs.clone();
            last = now;
            rinch_core::dispatch_main_callback(Box::new(move || changed(outputs)));
        }
    }
}

/// On the main thread: the output first (a lost chosen device fires its
/// event before the app re-lists), then the app's callbacks.
fn changed(outputs: Vec<DeviceInfo>) {
    super::output::outputs_changed(&outputs);
    crate::media::devices_changed();
}

/// Test hook: whether the watcher thread is running.
const NONE: u64 = u64::MAX;
/// The host generation the running thread has a baseline for (`NONE`:
/// none yet).
static BASELINE: AtomicU64 = AtomicU64::new(NONE);

/// A first look (or a new host's): nothing to compare it with, but a
/// chosen output missing from it went away before the watcher could see
/// it go, so the output side checks it.
fn baseline(s: &Snapshot, g: u64) {
    let outputs = s.outputs.clone();
    rinch_core::dispatch_main_callback(Box::new(move || super::output::outputs_changed(&outputs)));
    BASELINE.store(g, Ordering::Release);
}

/// Running, with a baseline for the current host: a device change from now
/// on is reported.
pub(super) fn ready() -> bool {
    running() && BASELINE.load(Ordering::Acquire) == host_gen()
}

pub(super) fn running() -> bool {
    RUNNING.load(Ordering::Acquire)
}
