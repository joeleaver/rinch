//! Devices: the pickers' lists, the output remote audio plays on (#3206),
//! and the events for devices coming and going.
//!
//! Remote audio plays on one output for the whole process (desktop: the
//! mixer's one stream; web: every remote `<audio>` element's sink), so the
//! choice and its events are global, not per peer: whichever thread chose the
//! output, every thread's listeners hear that it was lost, each on its own
//! thread (#3903).

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

use rinch_core::worker_loop::Home;

use super::*;

/// Cameras, for a picker (`enumerateDevices` on the web; rinch-av on desktop).
///
/// Every list holds what a browser's `enumerateDevices` gives a page: each
/// device an app can open, the system's default first with
/// [`DeviceInfo::is_default`] set. On Linux that means every V4L2 node
/// that captures video (a UVC camera's metadata node is left out) and,
/// where PulseAudio or PipeWire runs, every sink and source of the sound
/// server, without the monitors of the sinks.
pub fn video_inputs() -> impl Future<Output = Vec<DeviceInfo>> {
    let list = backend::devices(MediaKind::Video);
    async move { default_first(list.await) }
}

/// Microphones, for a picker (see [`video_inputs`] for what is listed).
pub fn audio_inputs() -> impl Future<Output = Vec<DeviceInfo>> {
    let list = backend::devices(MediaKind::Audio);
    async move { default_first(list.await) }
}

/// Speakers and headphones, for a picker of where remote audio plays (see
/// [`video_inputs`] for what is listed).
///
/// On the web this is `enumerateDevices`' `audiooutput` entries; Firefox
/// lists none until the page has had microphone permission (and some
/// versions never list them).
pub fn audio_outputs() -> impl Future<Output = Vec<DeviceInfo>> {
    let list = backend::audio_output_devices();
    async move { default_first(list.await) }
}

/// The default device first (the order a browser lists them in), the rest
/// in the backend's order; only the first device flagged default stays
/// flagged.
pub(crate) fn default_first(mut list: Vec<DeviceInfo>) -> Vec<DeviceInfo> {
    if let Some(i) = list.iter().position(|d| d.is_default) {
        let d = list.remove(i);
        list.insert(0, d);
    }
    for d in list.iter_mut().skip(1) {
        d.is_default = false;
    }
    list
}

/// Play remote audio on `device` (an id from [`audio_outputs`]), or on the
/// system default with `None`.
///
/// It applies to every remote track, playing or not, and to tracks that
/// arrive later. Moving it during a call drops no track: the tracks' buffers
/// stay, and playback carries on from the new device (desktop opens the new
/// stream before closing the old; the web sets `setSinkId` on each remote
/// `<audio>`). An id that is not an output now fails with
/// [`MediaError::DeviceNotFound`] and changes nothing. Nothing changes
/// until the future is awaited (on every platform).
///
/// If the chosen device goes away later, playback falls back to the default
/// and [`on_audio_output_lost`] fires.
pub fn set_audio_output(device: Option<&str>) -> impl Future<Output = Result<(), MediaError>> {
    let device = device.map(str::to_owned);
    async move {
        backend::set_audio_output(device).await?;
        // Noticing a chosen device go away needs the watcher on (one that is
        // chosen but not open yet reports nothing itself).
        watch_if_needed();
        Ok(())
    }
}

/// The output chosen with [`set_audio_output`]; `None` is the default.
pub fn audio_output() -> Option<String> {
    backend::audio_output()
}

/// The threads that listen for one of the events, each as the place its
/// callbacks run. The callbacks themselves stay on their threads.
type Homes = Mutex<Vec<(ThreadId, Home)>>;

static CHANGED_HOMES: Homes = Mutex::new(Vec::new());
static LOST_HOMES: Homes = Mutex::new(Vec::new());

fn lock(homes: &'static Homes) -> MutexGuard<'static, Vec<(ThreadId, Home)>> {
    homes.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One thread's callbacks for one of the events, each with where it runs: a
/// `rinch::worker`'s handler and a `RinchContext` on its thread are two places.
struct Listeners<T> {
    slots: Vec<(Home, Slot<T>)>,
    homes: &'static Homes,
    thread: ThreadId,
}

impl<T> Listeners<T> {
    fn new(homes: &'static Homes) -> Self {
        Self {
            slots: Vec::new(),
            homes,
            thread: std::thread::current().id(),
        }
    }

    fn add(&mut self, slot: Slot<T>) {
        made_here(slot.made());
        let home = Home::current();
        let here = (self.thread, home.clone());
        let mut homes = lock(self.homes);
        if !homes.contains(&here) {
            homes.push(here);
        }
        drop(homes);
        self.slots.push((home, slot));
    }

    /// Nothing at `home` listens any more: it is told no more.
    fn forget_if_idle(&self, home: &Home) {
        if !self.slots.iter().any(|(h, _)| h == home) {
            lock(self.homes).retain(|(t, h)| !(*t == self.thread && h == home));
        }
    }
}

/// The thread ends: its callbacks go unrun.
impl<T> Drop for Listeners<T> {
    fn drop(&mut self) {
        lock(self.homes).retain(|(t, _)| *t != self.thread);
        watch_if_needed();
    }
}

thread_local! {
    static CHANGED: RefCell<Listeners<()>> = RefCell::new(Listeners::new(&CHANGED_HOMES));
    static OUTPUT_LOST: RefCell<Listeners<String>> = RefCell::new(Listeners::new(&LOST_HOMES));
}

/// Call `cb` when the chosen output (see [`set_audio_output`]) goes away,
/// whichever thread chose it. It gets the lost device's id; by then
/// [`audio_output`] is `None`, and remote audio that was playing has moved to
/// the default output (if the default opens). A device chosen but not playing
/// yet just stops being chosen: the next remote audio plays on the default.
///
/// `cb` runs on the thread that registered it. Callbacks are kept until the
/// component that registered them unmounts (one registered outside a
/// component, for the life of its thread).
pub fn on_audio_output_lost(cb: impl FnMut(String) + 'static) {
    let slot = Slot::new(Box::new(cb));
    OUTPUT_LOST.with(|l| l.borrow_mut().add(slot));
}

/// Call `cb` when a microphone, camera or audio output is plugged in or
/// removed: the moment to list them again. The browser's `devicechange`.
///
/// Desktop has no device notification that covers every system, so rinch
/// lists the devices every 2 seconds while anything listens (or an output
/// is chosen). Listing opens no device. `cb` runs on the thread that
/// registered it, and is kept until the component that registered it unmounts
/// or its thread ends.
pub fn on_devices_changed(mut cb: impl FnMut() + 'static) {
    let slot = Slot::new(Box::new(move |()| cb()));
    CHANGED.with(|l| l.borrow_mut().add(slot));
    backend::watch_devices(true);
}

/// Run this thread's callbacks in `list` that belong to `home` with `arg`,
/// dropping those whose owner is gone. Callbacks registered while they run are
/// kept.
fn run_all<T: Clone + 'static>(
    list: &'static std::thread::LocalKey<RefCell<Listeners<T>>>,
    home: &Home,
    arg: T,
) {
    let taken: Vec<_> = list.with(|l| {
        let slots = &mut l.borrow_mut().slots;
        slots.extract_if(.., |(h, _)| h == home).collect()
    });
    let kept: Vec<_> = taken
        .into_iter()
        .filter_map(|(h, s)| Some((h, registry::run_slot(s, arg.clone())?)))
        .collect();
    list.with(|l| {
        let mut l = l.borrow_mut();
        l.slots.splice(0..0, kept);
        l.forget_if_idle(home);
    });
    // Both ways: a handler that cleared the output may have stopped the
    // watcher, and this may have been the last listener.
    watch_if_needed();
}

/// Drop this thread's callbacks that are shut.
pub(super) fn sweep_shut() {
    fn sweep<T>(list: &'static std::thread::LocalKey<RefCell<Listeners<T>>>) -> usize {
        let gone: Vec<_> = list
            .try_with(|l| {
                let mut l = l.borrow_mut();
                let gone: Vec<_> = l.slots.extract_if(.., |(_, s)| s.is_shut()).collect();
                for (home, _) in &gone {
                    l.forget_if_idle(home);
                }
                gone
            })
            .unwrap_or_default();
        gone.len()
    }
    if sweep(&CHANGED) + sweep(&OUTPUT_LOST) > 0 {
        watch_if_needed();
    }
}

/// Send `f` to every place in `homes`: on the web, the one thread there is, it
/// runs now.
fn tell(homes: &'static Homes, f: impl Fn(&Home) + Clone + Send + 'static) {
    let homes: Vec<Home> = lock(homes).iter().map(|(_, h)| h.clone()).collect();
    for home in homes {
        #[cfg(target_arch = "wasm32")]
        f(&home);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (f, here) = (f.clone(), home.clone());
            home.run(move || f(&here));
        }
    }
}

/// The backend saw the device lists change (any thread).
pub(crate) fn tell_devices_changed() {
    tell(&CHANGED_HOMES, |home| run_all(&CHANGED, home, ()));
}

/// Run the watcher while something needs it: a listener on any thread, or a
/// chosen output. (A listener whose owner unmounted is found at the next
/// change.)
fn watch_if_needed() {
    // Held until the watcher is told, so two threads' answers cannot cross.
    let homes = lock(&CHANGED_HOMES);
    backend::watch_devices(!homes.is_empty() || backend::audio_output().is_some());
}

/// The chosen output `id` went away and playback moved to the default (any
/// thread).
pub(crate) fn tell_output_lost(id: String) {
    tracing::info!("audio output {id:?} went away; remote audio plays on the default");
    tell(&LOST_HOMES, move |home| {
        run_all(&OUTPUT_LOST, home, id.clone())
    });
    watch_if_needed();
}

/// Test hook: no thread listens (an earlier test's thread may not have ended
/// yet).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn forget_listeners() {
    lock(&CHANGED_HOMES).clear();
    lock(&LOST_HOMES).clear();
}
